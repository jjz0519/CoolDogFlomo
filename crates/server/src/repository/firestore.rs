use std::collections::{HashMap, HashSet};
use std::time::Duration;

use async_trait::async_trait;
use core_rs::time::{
    normalize_utc_iso, now_utc_iso, validate_safe_id, validate_safe_setting_key, BUCKET_TIMEZONE,
};
use core_rs::{
    tag_doc_id, PushItemResult, PushItemStatus, PushMutation, RemoteAttachment, RemoteMemo,
    RemoteSetting, RemoteTag, SyncCursor, WebhookMemoRequest, WebhookMemoResponse,
};
use reqwest::{Client, StatusCode};
use serde_json::{json, Map, Value};

use crate::error::{ServerError, ServerResult};
use crate::gcp_auth::GcpAccessTokenProvider;
use crate::repository::firestore_value::{
    fs_bytes, fs_document_to_json, fs_opt_bytes, fs_opt_timestamp, fs_timestamp, json_to_fs_value,
    normalize_fs_timestamp, object_to_fs_fields,
};
use crate::repository::{
    build_webhook_memo, compute_memo_transition, is_newer_ts, memo_year_month, CloudAttachment,
    CloudMemo, CloudRepository, DriveMonthState, EntityPushOutcome, InlineEmbeddingCandidate,
    MemoPushOutcome, PullPage, SystemState,
};

const FIRESTORE_API_BASE: &str = "https://firestore.googleapis.com/v1";

const MEMO_TIMESTAMP_FIELDS: &[&str] = &[
    "created_at",
    "updated_at",
    "server_updated_at",
    "deleted_at",
    "purged_at",
    "last_reviewed_at",
    "prev_reviewed_at",
];

const ATTACHMENT_TIMESTAMP_FIELDS: &[&str] = &[
    "updated_at",
    "server_updated_at",
    "deleted_at",
    "drive_deleted_at",
];

/// Explicit field mask for pulling memos (includes 256-byte `embedding_i8`, excludes legacy `embedding`).
const MEMO_PULL_FIELDS: &[&str] = &[
    "id",
    "content",
    "content_hash",
    "tags",
    "referenced_ids",
    "annotation_of",
    "attachment_ids",
    "is_pinned",
    "is_starred",
    "review_excluded",
    "flag_updated_at",
    "last_reviewed_at",
    "prev_reviewed_at",
    "created_at",
    "updated_at",
    "server_updated_at",
    "deleted_at",
    "purged_at",
    "source",
    "embedding_i8",
    "embedding_content_hash",
];

/// Field mask for reading a full `CloudMemo` document without transferring legacy `embedding`.
const MEMO_DOC_READ_FIELDS: &[&str] = &[
    "id",
    "content",
    "content_hash",
    "tags",
    "referenced_ids",
    "annotation_of",
    "attachment_ids",
    "is_pinned",
    "is_starred",
    "review_excluded",
    "flag_updated_at",
    "last_reviewed_at",
    "prev_reviewed_at",
    "created_at",
    "updated_at",
    "server_updated_at",
    "deleted_at",
    "purged_at",
    "source",
    "embedding_i8",
    "embedding_content_hash",
    "is_active",
    "embedding_pending",
    "embedding_attempts",
];

const MEMO_WRITE_MASK_FIELDS: &[&str] = &[
    "id",
    "content",
    "content_hash",
    "tags",
    "referenced_ids",
    "annotation_of",
    "attachment_ids",
    "is_pinned",
    "is_starred",
    "review_excluded",
    "flag_updated_at",
    "last_reviewed_at",
    "prev_reviewed_at",
    "created_at",
    "updated_at",
    "deleted_at",
    "purged_at",
    "source",
    "embedding_i8",
    "embedding_content_hash",
    "is_active",
    "embedding_pending",
    "embedding_attempts",
];

#[derive(Clone)]
pub struct FirestoreRepository {
    http: Client,
    token_provider: GcpAccessTokenProvider,
    db_path: String,
}

impl FirestoreRepository {
    pub fn new(
        project_id: &str,
        database: &str,
        token_provider: GcpAccessTokenProvider,
    ) -> ServerResult<Self> {
        if project_id.trim().is_empty() {
            return Err(ServerError::Internal(
                "GCP_PROJECT_ID must be set when using Firestore backend".into(),
            ));
        }
        let db = if database.trim().is_empty() {
            "(default)"
        } else {
            database.trim()
        };
        let db_path = format!("projects/{}/databases/{}", project_id.trim(), db);
        let http = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| ServerError::Internal(format!("failed to build HTTP client: {e}")))?;
        Ok(Self {
            http,
            token_provider,
            db_path,
        })
    }

    pub fn doc_name(&self, collection: &str, doc_id: &str) -> String {
        format!("{}/documents/{}/{}", self.db_path, collection, doc_id)
    }

    fn doc_url(&self, collection: &str, doc_id: &str) -> String {
        format!(
            "{}/{}/documents/{}/{}",
            FIRESTORE_API_BASE,
            self.db_path,
            collection,
            url_encode_component(doc_id)
        )
    }

    async fn send_firestore_request<F>(&self, build: F, op_name: &str) -> ServerResult<reqwest::Response>
    where
        F: Fn(&Client, &str) -> reqwest::RequestBuilder,
    {
        let mut refreshed_on_401 = false;
        for attempt in 0..3u32 {
            let token = self.token_provider.get_token().await?;
            let resp = match build(&self.http, &token).send().await {
                Ok(r) => r,
                Err(_e) if attempt < 2 => {
                    tokio::time::sleep(Duration::from_millis(80 * (attempt + 1) as u64)).await;
                    continue;
                }
                Err(e) => {
                    return Err(ServerError::Upstream(format!(
                        "Firestore {op_name} failed: {e}"
                    )));
                }
            };
            if resp.status() == StatusCode::UNAUTHORIZED && !refreshed_on_401 {
                refreshed_on_401 = true;
                self.token_provider.invalidate_token().await;
                continue;
            }
            if matches!(
                resp.status(),
                StatusCode::TOO_MANY_REQUESTS
                    | StatusCode::SERVICE_UNAVAILABLE
                    | StatusCode::BAD_GATEWAY
                    | StatusCode::GATEWAY_TIMEOUT
            ) && attempt < 2
            {
                tokio::time::sleep(Duration::from_millis(100 * (attempt + 1) as u64)).await;
                continue;
            }
            return Ok(resp);
        }
        Err(ServerError::Upstream(format!(
            "Firestore {op_name} exhausted retries"
        )))
    }

    async fn begin_transaction(&self) -> ServerResult<String> {
        let url = format!("{}/{}/documents:beginTransaction", FIRESTORE_API_BASE, self.db_path);
        let body = json!({ "options": { "readWrite": {} } });
        let resp = self
            .send_firestore_request(
                |http, token| http.post(&url).bearer_auth(token).json(&body),
                "beginTransaction",
            )
            .await?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            return Err(ServerError::Upstream(format!(
                "Firestore beginTransaction HTTP {status}: {body}"
            )));
        }
        let v: Value = resp.json().await.map_err(|e| {
            ServerError::Upstream(format!("invalid beginTransaction response: {e}"))
        })?;
        v.get("transaction")
            .and_then(|t| t.as_str())
            .map(String::from)
            .ok_or_else(|| ServerError::Upstream("beginTransaction missing transaction token".into()))
    }

    async fn rollback_transaction(&self, tx: &str) {
        if let Ok(token) = self.token_provider.get_token().await {
            let url = format!("{}/{}/documents:rollback", FIRESTORE_API_BASE, self.db_path);
            let _ = self
                .http
                .post(&url)
                .bearer_auth(&token)
                .json(&json!({ "transaction": tx }))
                .send()
                .await;
        }
    }

    async fn get_document(
        &self,
        collection: &str,
        doc_id: &str,
        tx: Option<&str>,
    ) -> ServerResult<Option<(String, Map<String, Value>)>> {
        self.get_document_masked(collection, doc_id, tx, None).await
    }

    async fn get_document_masked(
        &self,
        collection: &str,
        doc_id: &str,
        tx: Option<&str>,
        mask_fields: Option<&[&str]>,
    ) -> ServerResult<Option<(String, Map<String, Value>)>> {
        let mut url = self.doc_url(collection, doc_id);
        let mut sep = '?';
        if let Some(tx_id) = tx {
            url.push(sep);
            url.push_str("transaction=");
            url.push_str(&url_encode_component(tx_id));
            sep = '&';
        }
        if let Some(fields) = mask_fields {
            for f in fields {
                url.push(sep);
                url.push_str("mask.fieldPaths=");
                url.push_str(&url_encode_component(f));
                sep = '&';
            }
        }

        let resp = self
            .send_firestore_request(
                |http, token| http.get(&url).bearer_auth(token),
                "get_document",
            )
            .await?;

        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            return Err(ServerError::Upstream(format!(
                "Firestore get_document HTTP {status}: {body}"
            )));
        }

        let doc: Value = resp
            .json()
            .await
            .map_err(|e| ServerError::Upstream(format!("invalid Firestore doc JSON: {e}")))?;
        Ok(Some(fs_document_to_json(&doc)?))
    }

    async fn batch_get_documents(
        &self,
        collection: &str,
        ids: &[String],
        mask_fields: Option<&[&str]>,
    ) -> ServerResult<Vec<(String, Map<String, Value>)>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let url = format!("{}/{}/documents:batchGet", FIRESTORE_API_BASE, self.db_path);
        let mut out = Vec::new();
        for chunk in ids.chunks(100) {
            let docs: Vec<String> = chunk
                .iter()
                .map(|id| self.doc_name(collection, id))
                .collect();
            let mut body = json!({ "documents": docs });
            if let Some(fields) = mask_fields {
                body["mask"] = json!({ "fieldPaths": fields });
            }
            let resp = self
                .send_firestore_request(
                    |http, token| http.post(&url).bearer_auth(token).json(&body),
                    "batchGet",
                )
                .await?;
            if !resp.status().is_success() {
                let status = resp.status().as_u16();
                let text = resp.text().await.unwrap_or_default();
                return Err(ServerError::Upstream(format!(
                    "Firestore batchGet HTTP {status}: {text}"
                )));
            }
            let rows: Vec<Value> = resp
                .json()
                .await
                .map_err(|e| ServerError::Upstream(format!("invalid batchGet response: {e}")))?;
            for row in rows {
                if let Some(doc) = row.get("found") {
                    out.push(fs_document_to_json(doc)?);
                }
            }
        }
        Ok(out)
    }

    /// Commit a list of Firestore `Write` objects (optionally inside a read-write transaction)
    /// and return the full-precision Firestore `commitTime`.
    async fn commit_writes(&self, writes: Vec<Value>, tx: Option<&str>) -> ServerResult<String> {
        let url = format!("{}/{}/documents:commit", FIRESTORE_API_BASE, self.db_path);
        let mut body = json!({ "writes": writes });
        if let Some(tx_id) = tx {
            body["transaction"] = json!(tx_id);
        }

        let resp = self
            .send_firestore_request(
                |http, token| http.post(&url).bearer_auth(token).json(&body),
                "commit",
            )
            .await?;

        if resp.status() == StatusCode::CONFLICT || resp.status() == StatusCode::PRECONDITION_FAILED
        {
            let body_text = resp.text().await.unwrap_or_default();
            return Err(ServerError::Conflict(format!(
                "Firestore transaction conflict: {body_text}"
            )));
        }
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body_text = resp.text().await.unwrap_or_default();
            return Err(ServerError::Upstream(format!(
                "Firestore commit HTTP {status}: {body_text}"
            )));
        }

        let parsed: Value = resp
            .json()
            .await
            .map_err(|e| ServerError::Upstream(format!("invalid Firestore commit response: {e}")))?;
        let commit_time = parsed
            .get("commitTime")
            .and_then(|v| v.as_str())
            .map(normalize_fs_timestamp)
            .unwrap_or_else(now_utc_iso);
        Ok(commit_time)
    }

    async fn run_query(&self, structured_query: Value) -> ServerResult<Vec<(String, Map<String, Value>)>> {
        let url = format!("{}/{}/documents:runQuery", FIRESTORE_API_BASE, self.db_path);
        let body = json!({ "structuredQuery": structured_query });
        let resp = self
            .send_firestore_request(
                |http, token| http.post(&url).bearer_auth(token).json(&body),
                "runQuery",
            )
            .await?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            return Err(ServerError::Upstream(format!(
                "Firestore runQuery HTTP {status}: {body}"
            )));
        }

        let rows: Vec<Value> = resp
            .json()
            .await
            .map_err(|e| ServerError::Upstream(format!("invalid runQuery response: {e}")))?;

        let mut out = Vec::new();
        for row in rows {
            if let Some(doc) = row.get("document") {
                out.push(fs_document_to_json(doc)?);
            }
        }
        Ok(out)
    }

    /// Build a Firestore `Write` for a `CloudMemo` with atomic `REQUEST_TIME` on `server_updated_at`.
    pub fn build_memo_write(&self, memo: &CloudMemo, clear_embedding: bool) -> ServerResult<Value> {
        let mut obj = serde_json::to_value(memo)
            .map_err(|e| ServerError::Internal(format!("memo serialization failed: {e}")))?
            .as_object()
            .cloned()
            .ok_or_else(|| ServerError::Internal("memo serialization must be object".into()))?;
        obj.remove("server_updated_at");
        let mut fields = object_to_fs_fields(&obj, MEMO_TIMESTAMP_FIELDS);
        let should_clear_vec = clear_embedding
            || memo.remote.purged_at.is_some()
            || memo.remote.content.trim().is_empty();
        if should_clear_vec {
            fields.insert("embedding_i8".into(), json!({ "nullValue": Value::Null }));
            fields.insert(
                "embedding_content_hash".into(),
                json!({ "nullValue": Value::Null }),
            );
            fields.insert("embedding_pending".into(), json!({ "booleanValue": false }));
            fields.insert("embedding_attempts".into(), json!({ "integerValue": "0" }));
        } else {
            // Store 256-byte quantized vector natively as Firestore `bytesValue`.
            fields.insert(
                "embedding_i8".into(),
                fs_opt_bytes(memo.remote.embedding_i8.as_deref()),
            );
        }
        let mut mask_paths: Vec<&str> = MEMO_WRITE_MASK_FIELDS.to_vec();
        if clear_embedding {
            // Also clear legacy `embedding` field if present from earlier deployments.
            fields.insert("embedding".into(), json!({ "nullValue": Value::Null }));
            mask_paths.push("embedding");
        }

        Ok(json!({
            "update": {
                "name": self.doc_name("memos", &memo.remote.id),
                "fields": fields,
            },
            "updateMask": {
                "fieldPaths": mask_paths,
            },
            "updateTransforms": [
                {
                    "fieldPath": "server_updated_at",
                    "setToServerValue": "REQUEST_TIME"
                }
            ]
        }))
    }

    /// Mark a month dirty using server-authoritative `REQUEST_TIME` on `dirty_since`
    /// so clock skew across multiple Cloud Run instances can never lose dirty updates.
    fn build_dirty_month_write(&self, month: &str) -> Value {
        json!({
            "update": {
                "name": self.doc_name("drive_months", month),
                "fields": {
                    "month": { "stringValue": month },
                    "dirty": { "booleanValue": true },
                }
            },
            "updateMask": {
                "fieldPaths": ["month", "dirty"]
            },
            "updateTransforms": [
                {
                    "fieldPath": "dirty_since",
                    "setToServerValue": "REQUEST_TIME"
                }
            ]
        })
    }

    fn build_attachment_write(&self, att: &CloudAttachment) -> ServerResult<Value> {
        let mut obj = serde_json::to_value(att)
            .map_err(|e| ServerError::Internal(format!("attachment serialization failed: {e}")))?
            .as_object()
            .cloned()
            .ok_or_else(|| ServerError::Internal("attachment serialization error".into()))?;
        obj.remove("server_updated_at");
        let fields = object_to_fs_fields(&obj, ATTACHMENT_TIMESTAMP_FIELDS);
        Ok(json!({
            "update": {
                "name": self.doc_name("attachments", &att.remote.id),
                "fields": fields,
            },
            "updateTransforms": [
                { "fieldPath": "server_updated_at", "setToServerValue": "REQUEST_TIME" }
            ]
        }))
    }

    fn build_tag_write(&self, tag: &RemoteTag) -> Value {
        let doc_id = tag_doc_id(&tag.path);
        json!({
            "update": {
                "name": self.doc_name("tags", &doc_id),
                "fields": {
                    "path": { "stringValue": tag.path },
                    "is_pinned": { "booleanValue": tag.is_pinned },
                    "updated_at": fs_timestamp(&tag.updated_at),
                    "deleted_at": fs_opt_timestamp(tag.deleted_at.as_deref()),
                }
            },
            "updateTransforms": [
                { "fieldPath": "server_updated_at", "setToServerValue": "REQUEST_TIME" }
            ]
        })
    }

    fn build_setting_write(&self, setting: &RemoteSetting) -> ServerResult<Value> {
        validate_safe_setting_key(&setting.key)?;
        Ok(json!({
            "update": {
                "name": self.doc_name("settings", &setting.key),
                "fields": {
                    "key": { "stringValue": setting.key },
                    "value": json_to_fs_value(&setting.value),
                    "updated_at": fs_timestamp(&setting.updated_at),
                }
            },
            "updateTransforms": [
                { "fieldPath": "server_updated_at", "setToServerValue": "REQUEST_TIME" }
            ]
        }))
    }

    fn build_pull_query(
        &self,
        collection: &str,
        cursor: &SyncCursor,
        limit: u32,
        select_fields: Option<&[&str]>,
    ) -> Value {
        let mut q = json!({
            "from": [{ "collectionId": collection }],
            "orderBy": [
                { "field": { "fieldPath": "server_updated_at" }, "direction": "ASCENDING" },
                { "field": { "fieldPath": "__name__" }, "direction": "ASCENDING" }
            ],
            "limit": (limit as i64) + 1
        });

        if let Some(fields) = select_fields {
            let proj: Vec<Value> = fields
                .iter()
                .map(|f| json!({ "fieldPath": f }))
                .collect();
            q["select"] = json!({ "fields": proj });
        }

        if let Some(ref ts) = cursor.server_updated_at {
            if let Some(ref last_id) = cursor.last_id {
                q["startAt"] = json!({
                    "values": [
                        fs_timestamp(ts),
                        { "referenceValue": self.doc_name(collection, last_id) }
                    ],
                    "before": false
                });
            } else {
                // Rewound timestamp with cleared last_id: include all docs with server_updated_at >= ts
                q["startAt"] = json!({
                    "values": [fs_timestamp(ts)],
                    "before": true
                });
            }
        }

        q
    }

    /// Trash entries older than `cutoff_iso` that are not yet tombstones. Filtering `purged_at` in the
    /// query (not after `limit`) matters: tombstones keep `deleted_at` forever and would otherwise fill
    /// every page. Needs the composite index `(purged_at, deleted_at)`.
    fn expired_trash_query(cutoff_iso: &str, limit: u32) -> Value {
        json!({
            "from": [{ "collectionId": "memos" }],
            "select": { "fields": [{ "fieldPath": "purged_at" }, { "fieldPath": "deleted_at" }] },
            "where": {
                "compositeFilter": {
                    "op": "AND",
                    "filters": [
                        { "unaryFilter": { "op": "IS_NULL", "field": { "fieldPath": "purged_at" } } },
                        {
                            "fieldFilter": {
                                "field": { "fieldPath": "deleted_at" },
                                "op": "LESS_THAN_OR_EQUAL",
                                "value": fs_timestamp(cutoff_iso)
                            }
                        }
                    ]
                }
            },
            "orderBy": [{ "field": { "fieldPath": "deleted_at" }, "direction": "ASCENDING" }],
            "limit": limit as i64
        })
    }

    /// Deleted attachments whose Drive files have not been removed yet. Already-processed ones are
    /// excluded in the query so they can never crowd out new work. Needs the composite index
    /// `(drive_deleted_at, deleted_at)`.
    fn pending_drive_deletions_query(limit: u32) -> Value {
        json!({
            "from": [{ "collectionId": "attachments" }],
            "where": {
                "compositeFilter": {
                    "op": "AND",
                    "filters": [
                        { "unaryFilter": { "op": "IS_NULL", "field": { "fieldPath": "drive_deleted_at" } } },
                        {
                            "fieldFilter": {
                                "field": { "fieldPath": "deleted_at" },
                                "op": "GREATER_THAN",
                                "value": fs_timestamp("1970-01-01T00:00:00.000Z")
                            }
                        }
                    ]
                }
            },
            "orderBy": [{ "field": { "fieldPath": "deleted_at" }, "direction": "ASCENDING" }],
            "limit": limit as i64
        })
    }

    /// Smoke-test write/read/delete against Firestore REST v1 (used by `verify-gcp` CLI).
    pub async fn smoke_test_connection(&self) -> ServerResult<String> {
        let test_id = format!("smoke_{}", core_rs::time::next_ulid());
        let write = json!({
            "update": {
                "name": self.doc_name("_cooldog_smoke", &test_id),
                "fields": {
                    "ok": { "booleanValue": true },
                    "note": { "stringValue": "CoolDogFlomo Phase 2 Firestore REST smoke test" }
                }
            },
            "updateTransforms": [
                { "fieldPath": "server_updated_at", "setToServerValue": "REQUEST_TIME" }
            ]
        });
        let commit_time = self.commit_writes(vec![write], None).await?;
        let fetched = self.get_document("_cooldog_smoke", &test_id, None).await?;
        if fetched.is_none() {
            return Err(ServerError::Upstream(
                "Firestore smoke test wrote document but failed to read it back".into(),
            ));
        }
        let del = json!({ "delete": self.doc_name("_cooldog_smoke", &test_id) });
        let _ = self.commit_writes(vec![del], None).await;
        Ok(commit_time)
    }

    async fn collect_all_memo_months(&self) -> ServerResult<HashSet<String>> {
        let mut months = HashSet::new();

        // Include every month currently tracked in drive_months
        let dm_rows = self
            .run_query(json!({
                "from": [{ "collectionId": "drive_months" }],
                "select": { "fields": [{ "fieldPath": "month" }] }
            }))
            .await?;
        for (doc_id, map) in dm_rows {
            let m = map
                .get("month")
                .and_then(|v| v.as_str())
                .unwrap_or(&doc_id)
                .to_string();
            if !m.is_empty() {
                months.insert(m);
            }
        }

        // Paginate memos projected strictly to `created_at`
        let mut last_name: Option<String> = None;
        for _ in 0..500 {
            let mut q = json!({
                "from": [{ "collectionId": "memos" }],
                "select": { "fields": [{ "fieldPath": "created_at" }] },
                "orderBy": [{ "field": { "fieldPath": "__name__" }, "direction": "ASCENDING" }],
                "limit": 1000
            });
            if let Some(ref ln) = last_name {
                q["startAt"] = json!({
                    "values": [{ "referenceValue": self.doc_name("memos", ln) }],
                    "before": false
                });
            }
            let rows = self.run_query(q).await?;
            if rows.is_empty() {
                break;
            }
            let count = rows.len();
            for (doc_id, map) in rows {
                if let Some(created_at) = map.get("created_at").and_then(|v| v.as_str()) {
                    if let Some(m) = memo_year_month(created_at, BUCKET_TIMEZONE) {
                        months.insert(m);
                    }
                }
                last_name = Some(doc_id);
            }
            if count < 1000 {
                break;
            }
        }

        Ok(months)
    }
}

#[async_trait]
impl CloudRepository for FirestoreRepository {
    async fn apply_memo_mutation(
        &self,
        device_name: &str,
        mutation: &PushMutation,
    ) -> ServerResult<MemoPushOutcome> {
        validate_safe_id(&mutation.entity_id, "memo entity_id")?;
        let tz = BUCKET_TIMEZONE;

        // Retry up to 3 times on Firestore transaction contention
        for attempt in 0..3 {
            let tx = self.begin_transaction().await?;
            let existing = match self
                .get_document_masked("memos", &mutation.entity_id, Some(&tx), Some(MEMO_DOC_READ_FIELDS))
                .await
            {
                Ok(Some((doc_id, mut map))) => {
                    map.entry("id".to_string()).or_insert(Value::String(doc_id));
                    match map_to_cloud_memo(map) {
                        Ok(m) => Some(m),
                        Err(e) => {
                            self.rollback_transaction(&tx).await;
                            return Err(e);
                        }
                    }
                }
                Ok(None) => None,
                Err(e) => {
                    self.rollback_transaction(&tx).await;
                    return Err(e);
                }
            };

            let now_iso = now_utc_iso();
            let transition = match compute_memo_transition(
                existing.as_ref(),
                device_name,
                mutation,
                &now_iso,
                tz,
            ) {
                Ok(t) => t,
                Err(e) => {
                    self.rollback_transaction(&tx).await;
                    return Err(e);
                }
            };

            let mut writes: Vec<Value> = Vec::new();
            let mut dirty_months: HashSet<String> = HashSet::new();

            if let Some(ref updated) = transition.updated_memo {
                let clear_emb = updated.remote.purged_at.is_some();
                match self.build_memo_write(updated, clear_emb) {
                    Ok(w) => writes.push(w),
                    Err(e) => {
                        self.rollback_transaction(&tx).await;
                        return Err(e);
                    }
                }
                if transition.mark_primary_month_dirty {
                    if let Some(ym) = memo_year_month(&updated.remote.created_at, tz) {
                        dirty_months.insert(ym);
                    }
                }
            }

            if let Some(ref copy) = transition.conflict_copy {
                match self.build_memo_write(copy, false) {
                    Ok(w) => writes.push(w),
                    Err(e) => {
                        self.rollback_transaction(&tx).await;
                        return Err(e);
                    }
                }
                if let Some(ym) = memo_year_month(&copy.remote.created_at, tz) {
                    dirty_months.insert(ym);
                }
            }

            // Keep transaction writes well under Firestore's 500-write commit limit; overflow
            // attachment soft-deletes (if any memo ever had >450 attachments) are committed in chunks after.
            let mut overflow_att_deletes: Vec<String> = Vec::new();
            for (idx, att_id) in transition.attachments_to_soft_delete.iter().enumerate() {
                if idx >= 450 {
                    overflow_att_deletes.push(att_id.clone());
                    continue;
                }
                let att_doc = match self
                    .get_document_masked("attachments", att_id, Some(&tx), Some(&["memo_id"]))
                    .await
                {
                    Ok(d) => d,
                    Err(e) => {
                        self.rollback_transaction(&tx).await;
                        return Err(e);
                    }
                };
                if let Some((_id, map)) = att_doc {
                    let owner = map.get("memo_id").and_then(|v| v.as_str()).unwrap_or("");
                    if owner == mutation.entity_id {
                        writes.push(json!({
                            "update": {
                                "name": self.doc_name("attachments", att_id),
                                "fields": {
                                    "deleted_at": fs_timestamp(&now_iso),
                                    "updated_at": fs_timestamp(&now_iso),
                                }
                            },
                            "updateMask": { "fieldPaths": ["deleted_at", "updated_at"] },
                            "updateTransforms": [
                                { "fieldPath": "server_updated_at", "setToServerValue": "REQUEST_TIME" }
                            ]
                        }));
                    }
                }
            }

            for ym in dirty_months {
                writes.push(self.build_dirty_month_write(&ym));
            }

            let server_memo = if transition.updated_memo.is_none() {
                existing.as_ref().map(|m| m.remote.clone())
            } else {
                None
            };

            if writes.is_empty() {
                self.rollback_transaction(&tx).await;
                return Ok(MemoPushOutcome {
                    result: PushItemResult {
                        local_seq: mutation.local_seq,
                        entity_type: "memos".into(),
                        entity_id: mutation.entity_id.clone(),
                        status: transition.status,
                        server_updated_at: existing.map(|m| m.remote.server_updated_at),
                        conflict_copy_id: None,
                    },
                    conflict_copy: None,
                    server_memo,
                    embedding_candidates: Vec::new(),
                });
            }

            match self.commit_writes(writes, Some(&tx)).await {
                Ok(commit_time) => {
                    // Best-effort chunked cleanup for any overflow attachments (>450)
                    for chunk in overflow_att_deletes.chunks(400) {
                        let extra: Vec<Value> = chunk
                            .iter()
                            .map(|att_id| {
                                json!({
                                    "update": {
                                        "name": self.doc_name("attachments", att_id),
                                        "fields": {
                                            "deleted_at": fs_timestamp(&now_iso),
                                            "updated_at": fs_timestamp(&now_iso),
                                        }
                                    },
                                    "updateMask": { "fieldPaths": ["deleted_at", "updated_at"] },
                                    "updateTransforms": [
                                        { "fieldPath": "server_updated_at", "setToServerValue": "REQUEST_TIME" }
                                    ]
                                })
                            })
                            .collect();
                        if !extra.is_empty() {
                            let _ = self.commit_writes(extra, None).await;
                        }
                    }

                    let mut embedding_candidates = Vec::new();
                    if let Some(ref updated) = transition.updated_memo {
                        if updated.is_active
                            && updated.embedding_pending
                            && !updated.remote.content.trim().is_empty()
                        {
                            embedding_candidates.push(InlineEmbeddingCandidate {
                                memo_id: updated.remote.id.clone(),
                                content_hash: updated.remote.content_hash.clone(),
                                content: updated.remote.content.clone(),
                            });
                        }
                    }
                    let conflict_copy = transition.conflict_copy.map(|mut c| {
                        c.remote.server_updated_at = commit_time.clone();
                        if c.is_active && c.embedding_pending && !c.remote.content.trim().is_empty()
                        {
                            embedding_candidates.push(InlineEmbeddingCandidate {
                                memo_id: c.remote.id.clone(),
                                content_hash: c.remote.content_hash.clone(),
                                content: c.remote.content.clone(),
                            });
                        }
                        c.remote
                    });
                    let conflict_copy_id = conflict_copy.as_ref().map(|c| c.id.clone());
                    return Ok(MemoPushOutcome {
                        result: PushItemResult {
                            local_seq: mutation.local_seq,
                            entity_type: "memos".into(),
                            entity_id: mutation.entity_id.clone(),
                            status: transition.status,
                            server_updated_at: Some(commit_time),
                            conflict_copy_id,
                        },
                        conflict_copy,
                        server_memo,
                        embedding_candidates,
                    });
                }
                Err(ServerError::Conflict(_)) if attempt < 2 => {
                    tokio::time::sleep(Duration::from_millis(40 * (attempt + 1) as u64)).await;
                    continue;
                }
                Err(e) => return Err(e),
            }
        }

        Err(ServerError::Conflict(
            "Firestore memo mutation aborted after retries".into(),
        ))
    }

    async fn upsert_tag(
        &self,
        mutation: &PushMutation,
    ) -> ServerResult<EntityPushOutcome<RemoteTag>> {
        let path = mutation
            .payload
            .get("path")
            .and_then(|v| v.as_str())
            .unwrap_or(&mutation.entity_id)
            .to_string();
        let doc_id = tag_doc_id(&path);
        let incoming_updated = match mutation.payload.get("updated_at").and_then(|v| v.as_str()) {
            Some(ts) => normalize_utc_iso(ts)?,
            None => "1970-01-01T00:00:00.000Z".to_string(),
        };
        let has_deleted_at_field = mutation.payload.get("deleted_at").is_some();
        let incoming_deleted_at = match mutation.payload.get("deleted_at").and_then(|v| v.as_str()) {
            Some(ts) => Some(normalize_utc_iso(ts)?),
            None => None,
        };

        for attempt in 0..3 {
            let tx = self.begin_transaction().await?;
            let existing = match self.get_document("tags", &doc_id, Some(&tx)).await {
                Ok(Some((_id, map))) => match map_to_remote_tag(map) {
                    Ok(t) => Some(t),
                    Err(e) => {
                        self.rollback_transaction(&tx).await;
                        return Err(e);
                    }
                },
                Ok(None) => None,
                Err(e) => {
                    self.rollback_transaction(&tx).await;
                    return Err(e);
                }
            };

            if let Some(ref ext) = existing {
                if !is_newer_ts(Some(&incoming_updated), Some(&ext.updated_at)) {
                    self.rollback_transaction(&tx).await;
                    return Ok(EntityPushOutcome {
                        result: PushItemResult {
                            local_seq: mutation.local_seq,
                            entity_type: "tags".into(),
                            entity_id: path,
                            status: PushItemStatus::SkippedStale,
                            server_updated_at: Some(ext.server_updated_at.clone()),
                            conflict_copy_id: None,
                        },
                        server_record: Some(ext.clone()),
                    });
                }
            }

            let is_pinned = mutation
                .payload
                .get("is_pinned")
                .and_then(|v| v.as_bool())
                .unwrap_or_else(|| existing.as_ref().map(|t| t.is_pinned).unwrap_or(false));
            let deleted_at = if has_deleted_at_field {
                incoming_deleted_at.clone()
            } else {
                existing.as_ref().and_then(|t| t.deleted_at.clone())
            };

            let write = json!({
                "update": {
                    "name": self.doc_name("tags", &doc_id),
                    "fields": {
                        "path": { "stringValue": path },
                        "is_pinned": { "booleanValue": is_pinned },
                        "updated_at": fs_timestamp(&incoming_updated),
                        "deleted_at": fs_opt_timestamp(deleted_at.as_deref()),
                    }
                },
                "updateTransforms": [
                    { "fieldPath": "server_updated_at", "setToServerValue": "REQUEST_TIME" }
                ]
            });

            match self.commit_writes(vec![write], Some(&tx)).await {
                Ok(commit_time) => {
                    return Ok(EntityPushOutcome {
                        result: PushItemResult {
                            local_seq: mutation.local_seq,
                            entity_type: "tags".into(),
                            entity_id: path,
                            status: PushItemStatus::Applied,
                            server_updated_at: Some(commit_time),
                            conflict_copy_id: None,
                        },
                        server_record: None,
                    });
                }
                Err(ServerError::Conflict(_)) if attempt < 2 => {
                    tokio::time::sleep(Duration::from_millis(40 * (attempt + 1) as u64)).await;
                    continue;
                }
                Err(e) => return Err(e),
            }
        }

        Err(ServerError::Conflict(
            "Firestore tag upsert aborted after retries".into(),
        ))
    }

    async fn upsert_setting(
        &self,
        mutation: &PushMutation,
    ) -> ServerResult<EntityPushOutcome<RemoteSetting>> {
        let key = mutation
            .payload
            .get("key")
            .and_then(|v| v.as_str())
            .unwrap_or(&mutation.entity_id)
            .to_string();
        validate_safe_setting_key(&key)?;
        let value = mutation
            .payload
            .get("value")
            .cloned()
            .unwrap_or(Value::Null);
        let incoming_updated = match mutation.payload.get("updated_at").and_then(|v| v.as_str()) {
            Some(ts) => normalize_utc_iso(ts)?,
            None => "1970-01-01T00:00:00.000Z".to_string(),
        };

        for attempt in 0..3 {
            let tx = self.begin_transaction().await?;
            let existing = match self.get_document("settings", &key, Some(&tx)).await {
                Ok(Some((doc_id, mut map))) => {
                    map.entry("key".to_string()).or_insert(Value::String(doc_id));
                    match map_to_remote_setting(map) {
                        Ok(s) => Some(s),
                        Err(e) => {
                            self.rollback_transaction(&tx).await;
                            return Err(e);
                        }
                    }
                }
                Ok(None) => None,
                Err(e) => {
                    self.rollback_transaction(&tx).await;
                    return Err(e);
                }
            };

            if let Some(ref ext) = existing {
                if !is_newer_ts(Some(&incoming_updated), Some(&ext.updated_at)) {
                    self.rollback_transaction(&tx).await;
                    return Ok(EntityPushOutcome {
                        result: PushItemResult {
                            local_seq: mutation.local_seq,
                            entity_type: "settings".into(),
                            entity_id: key,
                            status: PushItemStatus::SkippedStale,
                            server_updated_at: Some(ext.server_updated_at.clone()),
                            conflict_copy_id: None,
                        },
                        server_record: Some(ext.clone()),
                    });
                }
            }

            let write = json!({
                "update": {
                    "name": self.doc_name("settings", &key),
                    "fields": {
                        "key": { "stringValue": key },
                        "value": json_to_fs_value(&value),
                        "updated_at": fs_timestamp(&incoming_updated),
                    }
                },
                "updateTransforms": [
                    { "fieldPath": "server_updated_at", "setToServerValue": "REQUEST_TIME" }
                ]
            });

            match self.commit_writes(vec![write], Some(&tx)).await {
                Ok(commit_time) => {
                    return Ok(EntityPushOutcome {
                        result: PushItemResult {
                            local_seq: mutation.local_seq,
                            entity_type: "settings".into(),
                            entity_id: key,
                            status: PushItemStatus::Applied,
                            server_updated_at: Some(commit_time),
                            conflict_copy_id: None,
                        },
                        server_record: None,
                    });
                }
                Err(ServerError::Conflict(_)) if attempt < 2 => {
                    tokio::time::sleep(Duration::from_millis(40 * (attempt + 1) as u64)).await;
                    continue;
                }
                Err(e) => return Err(e),
            }
        }

        Err(ServerError::Conflict(
            "Firestore setting upsert aborted after retries".into(),
        ))
    }

    async fn get_memo(&self, id: &str) -> ServerResult<Option<CloudMemo>> {
        validate_safe_id(id, "memo id")?;
        match self
            .get_document_masked("memos", id, None, Some(MEMO_DOC_READ_FIELDS))
            .await?
        {
            Some((doc_id, mut map)) => {
                map.entry("id".to_string()).or_insert(Value::String(doc_id));
                Ok(Some(map_to_cloud_memo(map)?))
            }
            None => Ok(None),
        }
    }

    async fn pull_memos(
        &self,
        cursor: &SyncCursor,
        limit: u32,
    ) -> ServerResult<PullPage<RemoteMemo>> {
        let q = self.build_pull_query("memos", cursor, limit, Some(MEMO_PULL_FIELDS));
        let mut rows = self.run_query(q).await?;
        let has_more = rows.len() > limit as usize;
        if has_more {
            rows.truncate(limit as usize);
        }
        let mut items = Vec::with_capacity(rows.len());
        let mut next_cursor = cursor.clone();
        for (doc_id, mut map) in rows {
            if !map.contains_key("id") {
                map.insert("id".into(), Value::String(doc_id.clone()));
            }
            let memo = map_to_remote_memo(map)?;
            next_cursor = SyncCursor {
                server_updated_at: Some(memo.server_updated_at.clone()),
                last_id: Some(doc_id),
            };
            items.push(memo);
        }
        Ok(PullPage {
            items,
            next_cursor,
            has_more,
        })
    }

    async fn pull_attachments(
        &self,
        cursor: &SyncCursor,
        limit: u32,
    ) -> ServerResult<PullPage<RemoteAttachment>> {
        let q = self.build_pull_query("attachments", cursor, limit, None);
        let mut rows = self.run_query(q).await?;
        let has_more = rows.len() > limit as usize;
        if has_more {
            rows.truncate(limit as usize);
        }
        let mut items = Vec::with_capacity(rows.len());
        let mut next_cursor = cursor.clone();
        for (doc_id, mut map) in rows {
            if !map.contains_key("id") {
                map.insert("id".into(), Value::String(doc_id.clone()));
            }
            let att = map_to_remote_attachment(map)?;
            next_cursor = SyncCursor {
                server_updated_at: Some(att.server_updated_at.clone()),
                last_id: Some(doc_id),
            };
            items.push(att);
        }
        Ok(PullPage {
            items,
            next_cursor,
            has_more,
        })
    }

    async fn pull_tags(&self, cursor: &SyncCursor, limit: u32) -> ServerResult<PullPage<RemoteTag>> {
        let q = self.build_pull_query("tags", cursor, limit, None);
        let mut rows = self.run_query(q).await?;
        let has_more = rows.len() > limit as usize;
        if has_more {
            rows.truncate(limit as usize);
        }
        let mut items = Vec::with_capacity(rows.len());
        let mut next_cursor = cursor.clone();
        for (doc_id, map) in rows {
            let tag = map_to_remote_tag(map)?;
            next_cursor = SyncCursor {
                server_updated_at: Some(tag.server_updated_at.clone()),
                last_id: Some(doc_id),
            };
            items.push(tag);
        }
        Ok(PullPage {
            items,
            next_cursor,
            has_more,
        })
    }

    async fn pull_settings(
        &self,
        cursor: &SyncCursor,
        limit: u32,
    ) -> ServerResult<PullPage<RemoteSetting>> {
        let q = self.build_pull_query("settings", cursor, limit, None);
        let mut rows = self.run_query(q).await?;
        let has_more = rows.len() > limit as usize;
        if has_more {
            rows.truncate(limit as usize);
        }
        let mut items = Vec::with_capacity(rows.len());
        let mut next_cursor = cursor.clone();
        for (doc_id, mut map) in rows {
            if !map.contains_key("key") {
                map.insert("key".into(), Value::String(doc_id.clone()));
            }
            let setting = map_to_remote_setting(map)?;
            next_cursor = SyncCursor {
                server_updated_at: Some(setting.server_updated_at.clone()),
                last_id: Some(doc_id),
            };
            items.push(setting);
        }
        Ok(PullPage {
            items,
            next_cursor,
            has_more,
        })
    }

    async fn get_attachment(&self, id: &str) -> ServerResult<Option<CloudAttachment>> {
        validate_safe_id(id, "attachment id")?;
        match self.get_document("attachments", id, None).await? {
            Some((doc_id, mut map)) => {
                map.entry("id".to_string()).or_insert(Value::String(doc_id));
                Ok(Some(map_to_cloud_attachment(map)?))
            }
            None => Ok(None),
        }
    }

    async fn save_attachment(
        &self,
        att: CloudAttachment,
        mark_memo_month_dirty: bool,
    ) -> ServerResult<CloudAttachment> {
        validate_safe_id(&att.remote.id, "attachment id")?;
        if !att.remote.memo_id.is_empty() {
            validate_safe_id(&att.remote.memo_id, "attachment memo_id")?;
        }

        // Transactional check when saving a live uploaded attachment: if the parent memo was purged
        // or removed this attachment while Drive upload was in flight, record it as deleted with
        // `drive_deleted_at: None` so `/internal/flush` cleans up the newly uploaded Drive files.
        if mark_memo_month_dirty && att.remote.deleted_at.is_none() && !att.remote.memo_id.is_empty()
        {
            for attempt in 0..3 {
                let mut candidate = att.clone();
                let tx = self.begin_transaction().await?;
                let memo_doc = match self
                    .get_document_masked(
                        "memos",
                        &candidate.remote.memo_id,
                        Some(&tx),
                        Some(&["created_at", "purged_at", "attachment_ids"]),
                    )
                    .await
                {
                    Ok(d) => d,
                    Err(e) => {
                        self.rollback_transaction(&tx).await;
                        return Err(e);
                    }
                };

                let mut dirty_month: Option<String> = None;
                let still_attached = match memo_doc {
                    Some((_mid, ref map)) => {
                        let purged = map.get("purged_at").and_then(|v| v.as_str()).is_some();
                        let listed = map
                            .get("attachment_ids")
                            .and_then(|v| v.as_array())
                            .is_some_and(|arr| {
                                arr.iter()
                                    .any(|v| v.as_str() == Some(candidate.remote.id.as_str()))
                            });
                        if !purged && listed {
                            if let Some(created_at) = map.get("created_at").and_then(|v| v.as_str()) {
                                dirty_month = memo_year_month(created_at, BUCKET_TIMEZONE);
                            }
                            true
                        } else {
                            false
                        }
                    }
                    None => false,
                };

                if !still_attached {
                    let now = now_utc_iso();
                    candidate.remote.deleted_at = Some(now.clone());
                    candidate.remote.updated_at = now;
                    candidate.drive_deleted_at = None;
                }

                let att_write = match self.build_attachment_write(&candidate) {
                    Ok(w) => w,
                    Err(e) => {
                        self.rollback_transaction(&tx).await;
                        return Err(e);
                    }
                };
                let mut writes = vec![att_write];
                if let Some(ym) = dirty_month {
                    writes.push(self.build_dirty_month_write(&ym));
                }

                match self.commit_writes(writes, Some(&tx)).await {
                    Ok(commit_time) => {
                        candidate.remote.server_updated_at = commit_time;
                        return Ok(candidate);
                    }
                    Err(ServerError::Conflict(_)) if attempt < 2 => {
                        tokio::time::sleep(Duration::from_millis(40 * (attempt + 1) as u64)).await;
                        continue;
                    }
                    Err(e) => return Err(e),
                }
            }
            return Err(ServerError::Conflict(
                "Firestore save_attachment aborted after retries".into(),
            ));
        }

        let mut candidate = att;
        let write = self.build_attachment_write(&candidate)?;
        let commit_time = self.commit_writes(vec![write], None).await?;
        candidate.remote.server_updated_at = commit_time;
        Ok(candidate)
    }

    async fn create_webhook_memo(
        &self,
        idempotency_key: Option<&str>,
        req: &WebhookMemoRequest,
    ) -> ServerResult<WebhookMemoResponse> {
        let tz = BUCKET_TIMEZONE;

        if let Some(key) = idempotency_key.filter(|k| !k.trim().is_empty()) {
            let key_trimmed = key.trim();
            let key_doc_id = core_rs::sha256_hex(key_trimmed.as_bytes());
            if let Some((_id, map)) = self.get_document("idempotency_keys", &key_doc_id, None).await?
            {
                if let Some(memo_id) = map.get("memo_id").and_then(|v| v.as_str()) {
                    if let Some((mid, mut mmap)) = self
                        .get_document_masked("memos", memo_id, None, Some(MEMO_DOC_READ_FIELDS))
                        .await?
                    {
                        mmap.entry("id".to_string()).or_insert(Value::String(mid));
                        return Ok(WebhookMemoResponse {
                            memo: map_to_remote_memo(mmap)?,
                            idempotent_replay: true,
                        });
                    }
                }
            }

            let mut memo = build_webhook_memo(req)?;
            let now_iso = now_utc_iso();
            for attempt in 0..3 {
                let tx = self.begin_transaction().await?;
                // Re-check inside transaction for race-free idempotency
                let existing_key = match self
                    .get_document("idempotency_keys", &key_doc_id, Some(&tx))
                    .await
                {
                    Ok(doc) => doc,
                    Err(e) => {
                        self.rollback_transaction(&tx).await;
                        return Err(e);
                    }
                };
                if let Some((_id, map)) = existing_key {
                    let existing_memo_id = map
                        .get("memo_id")
                        .and_then(|v| v.as_str())
                        .map(String::from);
                    if let Some(memo_id) = existing_memo_id {
                        match self
                            .get_document_masked(
                                "memos",
                                &memo_id,
                                Some(&tx),
                                Some(MEMO_DOC_READ_FIELDS),
                            )
                            .await
                        {
                            Ok(Some((mid, mut mmap))) => {
                                self.rollback_transaction(&tx).await;
                                mmap.entry("id".to_string()).or_insert(Value::String(mid));
                                return Ok(WebhookMemoResponse {
                                    memo: map_to_remote_memo(mmap)?,
                                    idempotent_replay: true,
                                });
                            }
                            Ok(None) => {
                                // Referenced memo missing: keep tx open and recreate cleanly below.
                            }
                            Err(e) => {
                                self.rollback_transaction(&tx).await;
                                return Err(e);
                            }
                        }
                    }
                }

                let memo_write = match self.build_memo_write(&memo, false) {
                    Ok(w) => w,
                    Err(e) => {
                        self.rollback_transaction(&tx).await;
                        return Err(e);
                    }
                };
                let mut writes = vec![
                    memo_write,
                    json!({
                        "update": {
                            "name": self.doc_name("idempotency_keys", &key_doc_id),
                            "fields": {
                                "key": { "stringValue": key_trimmed },
                                "memo_id": { "stringValue": memo.remote.id },
                                "created_at": fs_timestamp(&now_iso),
                            }
                        }
                    }),
                ];
                if let Some(ym) = memo_year_month(&memo.remote.created_at, tz) {
                    writes.push(self.build_dirty_month_write(&ym));
                }

                match self.commit_writes(writes, Some(&tx)).await {
                    Ok(commit_time) => {
                        memo.remote.server_updated_at = commit_time;
                        return Ok(WebhookMemoResponse {
                            memo: memo.remote,
                            idempotent_replay: false,
                        });
                    }
                    Err(ServerError::Conflict(_)) if attempt < 2 => {
                        tokio::time::sleep(Duration::from_millis(40 * (attempt + 1) as u64)).await;
                        continue;
                    }
                    Err(e) => return Err(e),
                }
            }
            return Err(ServerError::Conflict(
                "webhook idempotent creation aborted after retries".into(),
            ));
        }

        let mut memo = build_webhook_memo(req)?;
        let mut writes = vec![self.build_memo_write(&memo, false)?];
        if let Some(ym) = memo_year_month(&memo.remote.created_at, tz) {
            writes.push(self.build_dirty_month_write(&ym));
        }
        let commit_time = self.commit_writes(writes, None).await?;
        memo.remote.server_updated_at = commit_time;
        Ok(WebhookMemoResponse {
            memo: memo.remote,
            idempotent_replay: false,
        })
    }

    async fn list_expired_trash(&self, cutoff_iso: &str, limit: u32) -> ServerResult<Vec<String>> {
        let rows = self
            .run_query(Self::expired_trash_query(cutoff_iso, limit))
            .await?;
        let mut out = Vec::new();
        for (doc_id, map) in rows {
            let is_purged = map
                .get("purged_at")
                .and_then(|v| v.as_str())
                .is_some();
            if !is_purged {
                out.push(doc_id);
                if out.len() >= limit as usize {
                    break;
                }
            }
        }
        Ok(out)
    }

    async fn purge_memo_server(&self, memo_id: &str, now_iso: &str) -> ServerResult<()> {
        let mutation = PushMutation {
            local_seq: 0,
            entity_type: "memos".into(),
            entity_id: memo_id.to_string(),
            op_type: "purge".into(),
            payload: json!({ "purged_at": now_iso }),
            base_content_hash: None,
        };
        let _ = self.apply_memo_mutation("server-flush", &mutation).await?;
        Ok(())
    }

    async fn list_pending_drive_attachment_deletions(
        &self,
        limit: u32,
    ) -> ServerResult<Vec<CloudAttachment>> {
        let rows = self
            .run_query(Self::pending_drive_deletions_query(limit))
            .await?;
        let mut out = Vec::new();
        for (doc_id, mut map) in rows {
            map.entry("id".to_string()).or_insert(Value::String(doc_id));
            let att = map_to_cloud_attachment(map)?;
            if att.remote.deleted_at.is_some() && att.drive_deleted_at.is_none() {
                out.push(att);
                if out.len() >= limit as usize {
                    break;
                }
            }
        }
        Ok(out)
    }

    async fn mark_attachment_drive_deleted(&self, id: &str, now_iso: &str) -> ServerResult<()> {
        validate_safe_id(id, "attachment id")?;
        let write = json!({
            "update": {
                "name": self.doc_name("attachments", id),
                "fields": {
                    "drive_deleted_at": fs_timestamp(now_iso)
                }
            },
            "updateMask": { "fieldPaths": ["drive_deleted_at"] }
        });
        self.commit_writes(vec![write], None).await?;
        Ok(())
    }

    async fn list_dirty_months(&self) -> ServerResult<Vec<DriveMonthState>> {
        let q = json!({
            "from": [{ "collectionId": "drive_months" }],
            "where": {
                "fieldFilter": {
                    "field": { "fieldPath": "dirty" },
                    "op": "EQUAL",
                    "value": { "booleanValue": true }
                }
            }
        });
        let rows = self.run_query(q).await?;
        let mut out = Vec::new();
        for (doc_id, map) in rows {
            let month = map
                .get("month")
                .and_then(|v| v.as_str())
                .unwrap_or(&doc_id)
                .to_string();
            out.push(DriveMonthState {
                month,
                drive_file_id: map
                    .get("drive_file_id")
                    .and_then(|v| v.as_str())
                    .map(String::from),
                dirty: map.get("dirty").and_then(|v| v.as_bool()).unwrap_or(false),
                dirty_since: map
                    .get("dirty_since")
                    .and_then(|v| v.as_str())
                    .map(String::from),
            });
        }
        out.sort_by(|a, b| a.month.cmp(&b.month));
        Ok(out)
    }

    async fn mark_month_dirty(&self, year_month: &str, _now_iso: &str) -> ServerResult<()> {
        let write = self.build_dirty_month_write(year_month);
        self.commit_writes(vec![write], None).await?;
        Ok(())
    }

    async fn mark_all_months_dirty(&self, _now_iso: &str) -> ServerResult<usize> {
        let months = self.collect_all_memo_months().await?;
        let count = months.len();
        for chunk in months.into_iter().collect::<Vec<_>>().chunks(200) {
            let writes: Vec<Value> = chunk
                .iter()
                .map(|m| self.build_dirty_month_write(m))
                .collect();
            if !writes.is_empty() {
                self.commit_writes(writes, None).await?;
            }
        }
        Ok(count)
    }

    async fn clear_month_dirty(
        &self,
        year_month: &str,
        expected_dirty_since: Option<&str>,
        drive_file_id: &str,
    ) -> ServerResult<()> {
        for attempt in 0..3 {
            let tx = self.begin_transaction().await?;
            let current = match self.get_document("drive_months", year_month, Some(&tx)).await {
                Ok(doc) => doc,
                Err(e) => {
                    self.rollback_transaction(&tx).await;
                    return Err(e);
                }
            };
            let current_dirty_since = current
                .as_ref()
                .and_then(|(_, m)| m.get("dirty_since").and_then(|v| v.as_str()));

            // Only clear `dirty` if `dirty_since` (server REQUEST_TIME) hasn't changed while uploading.
            let keep_dirty = match (expected_dirty_since, current_dirty_since) {
                (Some(exp), Some(cur)) => cur != exp,
                (None, Some(_)) => true,
                _ => false,
            };

            let write = json!({
                "update": {
                    "name": self.doc_name("drive_months", year_month),
                    "fields": {
                        "month": { "stringValue": year_month },
                        "drive_file_id": { "stringValue": drive_file_id },
                        "dirty": { "booleanValue": keep_dirty },
                    }
                },
                "updateMask": { "fieldPaths": ["month", "drive_file_id", "dirty"] }
            });
            match self.commit_writes(vec![write], Some(&tx)).await {
                Ok(_) => return Ok(()),
                Err(ServerError::Conflict(_)) if attempt < 2 => {
                    tokio::time::sleep(Duration::from_millis(40 * (attempt + 1) as u64)).await;
                    continue;
                }
                Err(e) => return Err(e),
            }
        }
        Err(ServerError::Conflict(
            "Firestore clear_month_dirty aborted after retries".into(),
        ))
    }

    async fn list_active_memos_in_range(
        &self,
        start_utc: &str,
        end_utc: &str,
    ) -> ServerResult<Vec<RemoteMemo>> {
        let mut out = Vec::new();
        let mut last_cursor: Option<(String, String)> = None;
        const PAGE_SIZE: i64 = 500;

        for _ in 0..100 {
            let mut q = json!({
                "from": [{ "collectionId": "memos" }],
                "select": {
                    "fields": MEMO_PULL_FIELDS.iter().map(|f| json!({ "fieldPath": f })).collect::<Vec<_>>()
                },
                "where": {
                    "compositeFilter": {
                        "op": "AND",
                        "filters": [
                            {
                                "fieldFilter": {
                                    "field": { "fieldPath": "is_active" },
                                    "op": "EQUAL",
                                    "value": { "booleanValue": true }
                                }
                            },
                            {
                                "fieldFilter": {
                                    "field": { "fieldPath": "created_at" },
                                    "op": "GREATER_THAN_OR_EQUAL",
                                    "value": fs_timestamp(start_utc)
                                }
                            },
                            {
                                "fieldFilter": {
                                    "field": { "fieldPath": "created_at" },
                                    "op": "LESS_THAN",
                                    "value": fs_timestamp(end_utc)
                                }
                            }
                        ]
                    }
                },
                "orderBy": [
                    { "field": { "fieldPath": "created_at" }, "direction": "DESCENDING" },
                    { "field": { "fieldPath": "__name__" }, "direction": "DESCENDING" }
                ],
                "limit": PAGE_SIZE
            });
            if let Some((ref last_ts, ref last_id)) = last_cursor {
                q["startAt"] = json!({
                    "values": [
                        fs_timestamp(last_ts),
                        { "referenceValue": self.doc_name("memos", last_id) }
                    ],
                    "before": false
                });
            }
            let rows = self.run_query(q).await?;
            let count = rows.len();
            for (doc_id, mut map) in rows {
                if !map.contains_key("id") {
                    map.insert("id".into(), Value::String(doc_id.clone()));
                }
                let memo = map_to_remote_memo(map)?;
                last_cursor = Some((memo.created_at.clone(), doc_id));
                out.push(memo);
            }
            if (count as i64) < PAGE_SIZE {
                break;
            }
        }
        Ok(out)
    }

    async fn get_attachments_by_ids(
        &self,
        ids: &[String],
    ) -> ServerResult<HashMap<String, RemoteAttachment>> {
        let safe_ids: Vec<String> = ids
            .iter()
            .filter(|id| core_rs::is_safe_id(id))
            .cloned()
            .collect();
        let docs = self.batch_get_documents("attachments", &safe_ids, None).await?;
        let mut out = HashMap::with_capacity(docs.len());
        for (doc_id, mut map) in docs {
            map.entry("id".to_string())
                .or_insert_with(|| Value::String(doc_id.clone()));
            let att = map_to_remote_attachment(map)?;
            out.insert(doc_id, att);
        }
        Ok(out)
    }

    async fn get_memo_previews_by_ids(
        &self,
        ids: &[String],
    ) -> ServerResult<HashMap<String, String>> {
        let safe_ids: Vec<String> = ids
            .iter()
            .filter(|id| core_rs::is_safe_id(id))
            .cloned()
            .collect();
        let docs = self
            .batch_get_documents("memos", &safe_ids, Some(&["content", "deleted_at", "purged_at"]))
            .await?;
        let mut out = HashMap::with_capacity(docs.len());
        for (doc_id, map) in docs {
            let is_deleted = map.get("deleted_at").and_then(|v| v.as_str()).is_some()
                || map.get("purged_at").and_then(|v| v.as_str()).is_some();
            if !is_deleted {
                if let Some(content) = map.get("content").and_then(|v| v.as_str()) {
                    out.insert(doc_id, content.to_string());
                }
            }
        }
        Ok(out)
    }

    async fn get_drive_folder_id(&self, path: &str) -> ServerResult<Option<String>> {
        let doc_id = core_rs::sha256_hex(path.as_bytes());
        Ok(self
            .get_document("drive_folders", &doc_id, None)
            .await?
            .and_then(|(_, map)| {
                map.get("drive_file_id")
                    .and_then(|v| v.as_str())
                    .map(String::from)
            }))
    }

    async fn set_drive_folder_id(&self, path: &str, drive_file_id: &str) -> ServerResult<()> {
        let doc_id = core_rs::sha256_hex(path.as_bytes());
        let write = json!({
            "update": {
                "name": self.doc_name("drive_folders", &doc_id),
                "fields": {
                    "path": { "stringValue": path },
                    "drive_file_id": { "stringValue": drive_file_id },
                }
            }
        });
        self.commit_writes(vec![write], None).await?;
        Ok(())
    }

    async fn get_system_state(&self) -> ServerResult<SystemState> {
        match self.get_document("system_state", "global", None).await? {
            Some((_id, map)) => {
                let val = Value::Object(map);
                Ok(serde_json::from_value(val).unwrap_or_default())
            }
            None => Ok(SystemState::default()),
        }
    }

    async fn set_last_backup_at(&self, now_iso: &str) -> ServerResult<()> {
        let write = json!({
            "update": {
                "name": self.doc_name("system_state", "global"),
                "fields": {
                    "last_backup_at": fs_timestamp(now_iso)
                }
            },
            "updateMask": { "fieldPaths": ["last_backup_at"] }
        });
        self.commit_writes(vec![write], None).await?;
        Ok(())
    }

    async fn restore_memo(&self, memo: RemoteMemo) -> ServerResult<()> {
        let clear_emb = memo.purged_at.is_some();
        let is_active = memo.deleted_at.is_none() && memo.purged_at.is_none();
        let embedding_pending = is_active && !memo.content.trim().is_empty();
        let cloud = CloudMemo {
            remote: memo,
            is_active,
            embedding_pending,
            embedding_attempts: 0,
        };
        let write = self.build_memo_write(&cloud, clear_emb)?;
        self.commit_writes(vec![write], None).await?;
        Ok(())
    }

    async fn restore_attachment(&self, att: RemoteAttachment) -> ServerResult<()> {
        let drive_deleted_at = att.deleted_at.clone();
        let cloud = CloudAttachment {
            remote: att,
            drive_deleted_at,
        };
        let write = self.build_attachment_write(&cloud)?;
        self.commit_writes(vec![write], None).await?;
        Ok(())
    }

    async fn restore_tag(&self, tag: RemoteTag) -> ServerResult<()> {
        let write = self.build_tag_write(&tag);
        self.commit_writes(vec![write], None).await?;
        Ok(())
    }

    async fn restore_setting(&self, setting: RemoteSetting) -> ServerResult<()> {
        let write = self.build_setting_write(&setting)?;
        self.commit_writes(vec![write], None).await?;
        Ok(())
    }

    async fn restore_batch(
        &self,
        memos: Vec<RemoteMemo>,
        attachments: Vec<RemoteAttachment>,
        tags: Vec<RemoteTag>,
        settings: Vec<RemoteSetting>,
    ) -> ServerResult<()> {
        let mut writes =
            Vec::with_capacity(memos.len() + attachments.len() + tags.len() + settings.len());
        for s in settings {
            writes.push(self.build_setting_write(&s)?);
        }
        for t in tags {
            writes.push(self.build_tag_write(&t));
        }
        for a in attachments {
            let drive_deleted_at = a.deleted_at.clone();
            let cloud = CloudAttachment {
                remote: a,
                drive_deleted_at,
            };
            writes.push(self.build_attachment_write(&cloud)?);
        }
        for m in memos {
            let clear_emb = m.purged_at.is_some();
            let is_active = m.deleted_at.is_none() && m.purged_at.is_none();
            let embedding_pending = is_active && !m.content.trim().is_empty();
            let cloud = CloudMemo {
                remote: m,
                is_active,
                embedding_pending,
                embedding_attempts: 0,
            };
            writes.push(self.build_memo_write(&cloud, clear_emb)?);
        }
        for chunk in writes.chunks(400) {
            if !chunk.is_empty() {
                self.commit_writes(chunk.to_vec(), None).await?;
            }
        }
        Ok(())
    }

    async fn cleanup_expired_idempotency_keys(&self, cutoff_iso: &str) -> ServerResult<u32> {
        let q = json!({
            "from": [{ "collectionId": "idempotency_keys" }],
            "select": { "fields": [{ "fieldPath": "created_at" }] },
            "where": {
                "fieldFilter": {
                    "field": { "fieldPath": "created_at" },
                    "op": "LESS_THAN_OR_EQUAL",
                    "value": fs_timestamp(cutoff_iso)
                }
            },
            "limit": 200
        });
        let rows = self.run_query(q).await?;
        if rows.is_empty() {
            return Ok(0);
        }
        let count = rows.len() as u32;
        let writes: Vec<Value> = rows
            .into_iter()
            .map(|(doc_id, _)| json!({ "delete": self.doc_name("idempotency_keys", &doc_id) }))
            .collect();
        self.commit_writes(writes, None).await?;
        Ok(count)
    }

    async fn list_embedding_pending_memos(&self, limit: u32) -> ServerResult<Vec<CloudMemo>> {
        let proj: Vec<Value> = MEMO_DOC_READ_FIELDS
            .iter()
            .map(|f| json!({ "fieldPath": f }))
            .collect();
        let q = json!({
            "from": [{ "collectionId": "memos" }],
            "select": { "fields": proj },
            "where": {
                "compositeFilter": {
                    "op": "AND",
                    "filters": [
                        {
                            "fieldFilter": {
                                "field": { "fieldPath": "is_active" },
                                "op": "EQUAL",
                                "value": { "booleanValue": true }
                            }
                        },
                        {
                            "fieldFilter": {
                                "field": { "fieldPath": "embedding_pending" },
                                "op": "EQUAL",
                                "value": { "booleanValue": true }
                            }
                        }
                    ]
                }
            },
            "limit": limit.max(1) as i64
        });
        let rows = self.run_query(q).await?;
        let mut out = Vec::with_capacity(rows.len());
        for (doc_id, mut map) in rows {
            map.entry("id".to_string()).or_insert(Value::String(doc_id));
            let memo = map_to_cloud_memo(map)?;
            if memo.is_active && memo.embedding_pending && !memo.remote.content.trim().is_empty() {
                out.push(memo);
            }
        }
        Ok(out)
    }

    async fn save_memo_embedding_if_hash_matches(
        &self,
        memo_id: &str,
        expected_hash: &str,
        embedding_i8_b64: &str,
    ) -> ServerResult<bool> {
        validate_safe_id(memo_id, "memo_id")?;
        for attempt in 0..3 {
            let tx = self.begin_transaction().await?;
            let doc = match self
                .get_document_masked(
                    "memos",
                    memo_id,
                    Some(&tx),
                    Some(&["is_active", "purged_at", "deleted_at", "content_hash"]),
                )
                .await
            {
                Ok(d) => d,
                Err(e) => {
                    self.rollback_transaction(&tx).await;
                    return Err(e);
                }
            };

            let Some((_id, map)) = doc else {
                self.rollback_transaction(&tx).await;
                return Ok(false);
            };

            let is_active = map
                .get("is_active")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let is_deleted = map.get("deleted_at").and_then(|v| v.as_str()).is_some()
                || map.get("purged_at").and_then(|v| v.as_str()).is_some();
            let current_hash = map
                .get("content_hash")
                .and_then(|v| v.as_str())
                .unwrap_or("");

            if !is_active || is_deleted || current_hash != expected_hash {
                self.rollback_transaction(&tx).await;
                return Ok(false);
            }

            let write = json!({
                "update": {
                    "name": self.doc_name("memos", memo_id),
                    "fields": {
                        "embedding_i8": fs_bytes(embedding_i8_b64),
                        "embedding_content_hash": { "stringValue": expected_hash },
                        "embedding_pending": { "booleanValue": false },
                    }
                },
                "updateMask": {
                    "fieldPaths": ["embedding_i8", "embedding_content_hash", "embedding_pending"]
                },
                "updateTransforms": [
                    {
                        "fieldPath": "server_updated_at",
                        "setToServerValue": "REQUEST_TIME"
                    }
                ]
            });

            match self.commit_writes(vec![write], Some(&tx)).await {
                Ok(_) => return Ok(true),
                Err(ServerError::Conflict(_)) if attempt < 2 => {
                    tokio::time::sleep(Duration::from_millis(40 * (attempt + 1) as u64)).await;
                    continue;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(false)
    }

    async fn try_consume_embedding_quota(
        &self,
        today_nz: &str,
        count: u64,
        daily_limit: u64,
    ) -> ServerResult<bool> {
        if count == 0 {
            return Ok(true);
        }
        if daily_limit == 0 {
            return Ok(false);
        }

        for attempt in 0..5 {
            let tx = self.begin_transaction().await?;
            let existing = match self
                .get_document("system_state", "global", Some(&tx))
                .await
            {
                Ok(d) => d,
                Err(e) => {
                    self.rollback_transaction(&tx).await;
                    return Err(e);
                }
            };

            let state: SystemState = existing
                .map(|(_, map)| serde_json::from_value(Value::Object(map)).unwrap_or_default())
                .unwrap_or_default();

            let current = if state.daily_embedding_date.as_deref() == Some(today_nz) {
                state.daily_embedding_count
            } else {
                0
            };

            if current.saturating_add(count) > daily_limit {
                self.rollback_transaction(&tx).await;
                return Ok(false);
            }

            let next_count = current + count;
            let write = json!({
                "update": {
                    "name": self.doc_name("system_state", "global"),
                    "fields": {
                        "daily_embedding_date": { "stringValue": today_nz },
                        "daily_embedding_count": { "integerValue": next_count.to_string() },
                    }
                },
                "updateMask": {
                    "fieldPaths": ["daily_embedding_date", "daily_embedding_count"]
                }
            });

            match self.commit_writes(vec![write], Some(&tx)).await {
                Ok(_) => return Ok(true),
                Err(ServerError::Conflict(_)) if attempt < 4 => {
                    tokio::time::sleep(Duration::from_millis(50 * (attempt + 1) as u64)).await;
                    continue;
                }
                Err(e) => return Err(e),
            }
        }
        Err(ServerError::Conflict(
            "Firestore daily embedding quota transaction aborted after retries".into(),
        ))
    }

    async fn record_embedding_failure(
        &self,
        memo_id: &str,
        expected_hash: &str,
        max_attempts: u32,
    ) -> ServerResult<bool> {
        validate_safe_id(memo_id, "memo_id")?;
        for attempt in 0..3 {
            let tx = self.begin_transaction().await?;
            let doc = match self
                .get_document_masked(
                    "memos",
                    memo_id,
                    Some(&tx),
                    Some(&["is_active", "content_hash", "embedding_pending", "embedding_attempts"]),
                )
                .await
            {
                Ok(d) => d,
                Err(e) => {
                    self.rollback_transaction(&tx).await;
                    return Err(e);
                }
            };
            let Some((_id, map)) = doc else {
                self.rollback_transaction(&tx).await;
                return Ok(false);
            };
            let is_active = map.get("is_active").and_then(|v| v.as_bool()).unwrap_or(false);
            let is_pending = map
                .get("embedding_pending")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let current_hash = map.get("content_hash").and_then(|v| v.as_str()).unwrap_or("");
            if !is_active || !is_pending || current_hash != expected_hash {
                self.rollback_transaction(&tx).await;
                return Ok(false);
            }
            let attempts = map
                .get("embedding_attempts")
                .and_then(|v| v.as_u64())
                .unwrap_or(0)
                .saturating_add(1);
            let give_up = attempts >= max_attempts as u64;

            let write = json!({
                "update": {
                    "name": self.doc_name("memos", memo_id),
                    "fields": {
                        "embedding_attempts": { "integerValue": attempts.to_string() },
                        "embedding_pending": { "booleanValue": !give_up },
                    }
                },
                "updateMask": { "fieldPaths": ["embedding_attempts", "embedding_pending"] }
            });
            match self.commit_writes(vec![write], Some(&tx)).await {
                Ok(_) => return Ok(give_up),
                Err(ServerError::Conflict(_)) if attempt < 2 => {
                    tokio::time::sleep(Duration::from_millis(40 * (attempt + 1) as u64)).await;
                    continue;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(false)
    }
}

fn map_to_remote_memo(mut map: Map<String, Value>) -> ServerResult<RemoteMemo> {
    // Ensure required defaults exist if absent
    map.entry("tags".to_string()).or_insert_with(|| json!([]));
    map.entry("referenced_ids".to_string())
        .or_insert_with(|| json!([]));
    map.entry("attachment_ids".to_string())
        .or_insert_with(|| json!([]));
    map.entry("flag_updated_at".to_string())
        .or_insert_with(|| json!({}));
    map.entry("server_updated_at".to_string())
        .or_insert_with(|| Value::String(now_utc_iso()));
    serde_json::from_value(Value::Object(map))
        .map_err(|e| ServerError::Upstream(format!("failed to decode RemoteMemo: {e}")))
}

fn map_to_cloud_memo(map: Map<String, Value>) -> ServerResult<CloudMemo> {
    let is_active = map
        .get("is_active")
        .and_then(|v| v.as_bool())
        .unwrap_or_else(|| {
            map.get("deleted_at").and_then(|v| v.as_str()).is_none()
                && map.get("purged_at").and_then(|v| v.as_str()).is_none()
        });
    let embedding_pending = map
        .get("embedding_pending")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let embedding_attempts = map
        .get("embedding_attempts")
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
        .min(u32::MAX as u64) as u32;
    let remote = map_to_remote_memo(map)?;
    Ok(CloudMemo {
        remote,
        is_active,
        embedding_pending,
        embedding_attempts,
    })
}

fn map_to_remote_attachment(mut map: Map<String, Value>) -> ServerResult<RemoteAttachment> {
    map.entry("server_updated_at".to_string())
        .or_insert_with(|| Value::String(now_utc_iso()));
    serde_json::from_value(Value::Object(map))
        .map_err(|e| ServerError::Upstream(format!("failed to decode RemoteAttachment: {e}")))
}

fn map_to_cloud_attachment(map: Map<String, Value>) -> ServerResult<CloudAttachment> {
    let drive_deleted_at = map
        .get("drive_deleted_at")
        .and_then(|v| v.as_str())
        .map(String::from);
    let remote = map_to_remote_attachment(map)?;
    Ok(CloudAttachment {
        remote,
        drive_deleted_at,
    })
}

fn map_to_remote_tag(mut map: Map<String, Value>) -> ServerResult<RemoteTag> {
    map.entry("server_updated_at".to_string())
        .or_insert_with(|| Value::String(now_utc_iso()));
    serde_json::from_value(Value::Object(map))
        .map_err(|e| ServerError::Upstream(format!("failed to decode RemoteTag: {e}")))
}

fn map_to_remote_setting(mut map: Map<String, Value>) -> ServerResult<RemoteSetting> {
    map.entry("server_updated_at".to_string())
        .or_insert_with(|| Value::String(now_utc_iso()));
    serde_json::from_value(Value::Object(map))
        .map_err(|e| ServerError::Upstream(format!("failed to decode RemoteSetting: {e}")))
}

fn url_encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push_str(&format!("%{:02X}", b));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_rs::{FlagUpdatedAt, MemoSource};

    #[test]
    fn firestore_pull_query_excludes_embedding_and_formats_cursor() {
        let repo = FirestoreRepository::new(
            "demo-proj",
            "(default)",
            GcpAccessTokenProvider::new(),
        )
        .unwrap();

        let cursor = SyncCursor {
            server_updated_at: Some("2026-12-12T10:00:00.000Z".into()),
            last_id: Some("01JFABC".into()),
        };
        let q = repo.build_pull_query("memos", &cursor, 500, Some(MEMO_PULL_FIELDS));
        let proj = q["select"]["fields"].as_array().unwrap();
        assert!(!proj.iter().any(|f| f["fieldPath"] == "embedding"));
        assert_eq!(q["limit"], json!(501));
        assert_eq!(q["startAt"]["before"], json!(false));
        assert_eq!(
            q["startAt"]["values"][1]["referenceValue"],
            json!("projects/demo-proj/databases/(default)/documents/memos/01JFABC")
        );

        // Rewound cursor (last_id = None) uses before: true
        let rewound = SyncCursor {
            server_updated_at: Some("2026-12-12T09:59:55.000Z".into()),
            last_id: None,
        };
        let q2 = repo.build_pull_query("memos", &rewound, 500, Some(MEMO_PULL_FIELDS));
        assert_eq!(q2["startAt"]["before"], json!(true));
        assert_eq!(q2["startAt"]["values"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn flush_queries_filter_processed_rows_before_limit() {
        let trash = FirestoreRepository::expired_trash_query("2026-11-12T00:00:00.000Z", 100);
        let filters = trash["where"]["compositeFilter"]["filters"].as_array().unwrap();
        assert_eq!(filters[0]["unaryFilter"]["op"], json!("IS_NULL"));
        assert_eq!(filters[0]["unaryFilter"]["field"]["fieldPath"], json!("purged_at"));
        assert_eq!(trash["limit"], json!(100));

        let drive = FirestoreRepository::pending_drive_deletions_query(100);
        let filters = drive["where"]["compositeFilter"]["filters"].as_array().unwrap();
        assert_eq!(filters[0]["unaryFilter"]["field"]["fieldPath"], json!("drive_deleted_at"));
        assert_eq!(drive["limit"], json!(100));
    }

    #[test]
    fn firestore_memo_write_uses_request_time_and_preserves_embedding_mask() {
        let repo = FirestoreRepository::new(
            "demo-proj",
            "(default)",
            GcpAccessTokenProvider::new(),
        )
        .unwrap();
        let memo = CloudMemo {
            remote: RemoteMemo {
                id: "01JF1234567890123456789012".into(),
                content: "hello #tag".into(),
                content_hash: core_rs::content_hash("hello #tag"),
                tags: vec!["tag".into()],
                referenced_ids: vec![],
                annotation_of: None,
                attachment_ids: vec![],
                is_pinned: false,
                is_starred: true,
                review_excluded: false,
                flag_updated_at: FlagUpdatedAt::default(),
                last_reviewed_at: None,
                prev_reviewed_at: None,
                created_at: "2026-12-12T10:00:00.000Z".into(),
                updated_at: "2026-12-12T10:00:00.000Z".into(),
                server_updated_at: "2026-12-12T10:00:00.000Z".into(),
                deleted_at: None,
                purged_at: None,
                source: MemoSource::Manual,
                embedding_i8: Some("AQID".into()),
                embedding_content_hash: Some(core_rs::content_hash("hello #tag")),
            },
            is_active: true,
            embedding_pending: false,
            embedding_attempts: 0,
        };

        let w = repo.build_memo_write(&memo, false).unwrap();
        assert_eq!(
            w["update"]["fields"]["embedding_i8"],
            json!({ "bytesValue": "AQID" })
        );
        assert_eq!(
            w["updateTransforms"][0]["fieldPath"],
            json!("server_updated_at")
        );
        assert_eq!(
            w["updateTransforms"][0]["setToServerValue"],
            json!("REQUEST_TIME")
        );
        let mask = w["updateMask"]["fieldPaths"].as_array().unwrap();
        assert!(!mask.iter().any(|v| v == "embedding"));

        let w_purge = repo.build_memo_write(&memo, true).unwrap();
        let mask_p = w_purge["updateMask"]["fieldPaths"].as_array().unwrap();
        assert!(mask_p.iter().any(|v| v == "embedding"));
    }
}
