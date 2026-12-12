use std::collections::{HashMap, HashSet};
use std::time::Duration;

use async_trait::async_trait;
use core_rs::time::{now_utc_iso, BUCKET_TIMEZONE};
use core_rs::{
    tag_doc_id, PushItemResult, PushItemStatus, PushMutation, RemoteAttachment, RemoteMemo,
    RemoteSetting, RemoteTag, SyncCursor, WebhookMemoRequest, WebhookMemoResponse,
};
use reqwest::{Client, StatusCode};
use serde_json::{json, Map, Value};

use crate::error::{ServerError, ServerResult};
use crate::gcp_auth::GcpAccessTokenProvider;
use crate::repository::firestore_value::{
    fs_document_to_json, fs_opt_timestamp, fs_timestamp, json_to_fs_value, normalize_fs_timestamp,
    object_to_fs_fields,
};
use crate::repository::{
    build_webhook_memo, compute_memo_transition, is_newer_ts, memo_year_month, BackupSnapshot,
    CloudAttachment, CloudMemo, CloudRepository, DriveMonthState, EntityPushOutcome,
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
];

const ATTACHMENT_TIMESTAMP_FIELDS: &[&str] = &[
    "updated_at",
    "server_updated_at",
    "deleted_at",
    "drive_deleted_at",
];

/// Explicit field mask for pulling memos (strictly excludes `embedding` per Section 3.3.2 & 5).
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
    "created_at",
    "updated_at",
    "server_updated_at",
    "deleted_at",
    "purged_at",
    "source",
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
    "created_at",
    "updated_at",
    "deleted_at",
    "purged_at",
    "source",
    "is_active",
    "embedding_pending",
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

    async fn begin_transaction(&self) -> ServerResult<String> {
        let token = self.token_provider.get_token().await?;
        let url = format!("{}/{}/documents:beginTransaction", FIRESTORE_API_BASE, self.db_path);
        let resp = self
            .http
            .post(&url)
            .bearer_auth(&token)
            .json(&json!({ "options": { "readWrite": {} } }))
            .send()
            .await
            .map_err(|e| ServerError::Upstream(format!("Firestore beginTransaction failed: {e}")))?;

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
        let token = self.token_provider.get_token().await?;
        let mut url = format!("{}/{}", FIRESTORE_API_BASE, self.doc_name(collection, doc_id));
        if let Some(tx_id) = tx {
            url.push_str("?transaction=");
            url.push_str(&url_encode_component(tx_id));
        }

        let resp = self
            .http
            .get(&url)
            .bearer_auth(&token)
            .send()
            .await
            .map_err(|e| ServerError::Upstream(format!("Firestore get_document failed: {e}")))?;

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

    /// Commit a list of Firestore `Write` objects (optionally inside a read-write transaction)
    /// and return the normalized Firestore `commitTime`.
    async fn commit_writes(&self, writes: Vec<Value>, tx: Option<&str>) -> ServerResult<String> {
        let token = self.token_provider.get_token().await?;
        let url = format!("{}/{}/documents:commit", FIRESTORE_API_BASE, self.db_path);
        let mut body = json!({ "writes": writes });
        if let Some(tx_id) = tx {
            body["transaction"] = json!(tx_id);
        }

        let resp = self
            .http
            .post(&url)
            .bearer_auth(&token)
            .json(&body)
            .send()
            .await
            .map_err(|e| ServerError::Upstream(format!("Firestore commit failed: {e}")))?;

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
        let token = self.token_provider.get_token().await?;
        let url = format!("{}/{}/documents:runQuery", FIRESTORE_API_BASE, self.db_path);
        let resp = self
            .http
            .post(&url)
            .bearer_auth(&token)
            .json(&json!({ "structuredQuery": structured_query }))
            .send()
            .await
            .map_err(|e| ServerError::Upstream(format!("Firestore runQuery failed: {e}")))?;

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
        let mut obj = serde_json::to_value(memo)?
            .as_object()
            .cloned()
            .ok_or_else(|| ServerError::Internal("memo serialization must be object".into()))?;
        obj.remove("server_updated_at");
        let mut fields = object_to_fs_fields(&obj, MEMO_TIMESTAMP_FIELDS);
        let mut mask_paths: Vec<&str> = MEMO_WRITE_MASK_FIELDS.to_vec();
        if clear_embedding {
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

    fn build_dirty_month_write(&self, month: &str, now_iso: &str) -> Value {
        json!({
            "update": {
                "name": self.doc_name("drive_months", month),
                "fields": {
                    "month": { "stringValue": month },
                    "dirty": { "booleanValue": true },
                    "dirty_since": fs_timestamp(now_iso),
                }
            },
            "updateMask": {
                "fieldPaths": ["month", "dirty", "dirty_since"]
            }
        })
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
        let tz = BUCKET_TIMEZONE;

        // Retry up to 3 times on Firestore transaction contention
        for attempt in 0..3 {
            let tx = self.begin_transaction().await?;
            let existing = match self.get_document("memos", &mutation.entity_id, Some(&tx)).await {
                Ok(Some((_id, map))) => Some(map_to_cloud_memo(map)?),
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
                writes.push(self.build_memo_write(updated, clear_emb)?);
                if transition.mark_primary_month_dirty {
                    if let Some(ym) = memo_year_month(&updated.remote.created_at, tz) {
                        dirty_months.insert(ym);
                    }
                }
            }

            if let Some(ref copy) = transition.conflict_copy {
                writes.push(self.build_memo_write(copy, false)?);
                if let Some(ym) = memo_year_month(&copy.remote.created_at, tz) {
                    dirty_months.insert(ym);
                }
            }

            for att_id in &transition.attachments_to_soft_delete {
                if let Ok(Some((_id, _))) = self.get_document("attachments", att_id, Some(&tx)).await {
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

            for ym in dirty_months {
                writes.push(self.build_dirty_month_write(&ym, &now_iso));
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
                });
            }

            match self.commit_writes(writes, Some(&tx)).await {
                Ok(commit_time) => {
                    let conflict_copy = transition.conflict_copy.map(|mut c| {
                        c.remote.server_updated_at = commit_time.clone();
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
        let now_iso = now_utc_iso();
        let incoming_updated = mutation
            .payload
            .get("updated_at")
            .and_then(|v| v.as_str())
            .unwrap_or(&now_iso)
            .to_string();

        let tx = self.begin_transaction().await?;
        let existing = match self.get_document("tags", &doc_id, Some(&tx)).await {
            Ok(Some((_id, map))) => Some(map_to_remote_tag(map)?),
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
        let deleted_at = mutation
            .payload
            .get("deleted_at")
            .and_then(|v| v.as_str())
            .map(String::from);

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

        let commit_time = self.commit_writes(vec![write], Some(&tx)).await?;
        Ok(EntityPushOutcome {
            result: PushItemResult {
                local_seq: mutation.local_seq,
                entity_type: "tags".into(),
                entity_id: path,
                status: PushItemStatus::Applied,
                server_updated_at: Some(commit_time),
                conflict_copy_id: None,
            },
            server_record: None,
        })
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
        let value = mutation
            .payload
            .get("value")
            .cloned()
            .unwrap_or(Value::Null);
        let now_iso = now_utc_iso();
        let incoming_updated = mutation
            .payload
            .get("updated_at")
            .and_then(|v| v.as_str())
            .unwrap_or(&now_iso)
            .to_string();

        let tx = self.begin_transaction().await?;
        let existing = match self.get_document("settings", &key, Some(&tx)).await {
            Ok(Some((_id, map))) => Some(map_to_remote_setting(map)?),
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

        let commit_time = self.commit_writes(vec![write], Some(&tx)).await?;

        Ok(EntityPushOutcome {
            result: PushItemResult {
                local_seq: mutation.local_seq,
                entity_type: "settings".into(),
                entity_id: key,
                status: PushItemStatus::Applied,
                server_updated_at: Some(commit_time),
                conflict_copy_id: None,
            },
            server_record: None,
        })
    }

    async fn get_memo(&self, id: &str) -> ServerResult<Option<CloudMemo>> {
        match self.get_document("memos", id, None).await? {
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
        match self.get_document("attachments", id, None).await? {
            Some((_id, map)) => Ok(Some(map_to_cloud_attachment(map)?)),
            None => Ok(None),
        }
    }

    async fn save_attachment(
        &self,
        mut att: CloudAttachment,
        mark_memo_month_dirty: bool,
    ) -> ServerResult<CloudAttachment> {
        let mut obj = serde_json::to_value(&att)?
            .as_object()
            .cloned()
            .ok_or_else(|| ServerError::Internal("attachment serialization error".into()))?;
        obj.remove("server_updated_at");
        let fields = object_to_fs_fields(&obj, ATTACHMENT_TIMESTAMP_FIELDS);
        let mut writes = vec![json!({
            "update": {
                "name": self.doc_name("attachments", &att.remote.id),
                "fields": fields,
            },
            "updateTransforms": [
                { "fieldPath": "server_updated_at", "setToServerValue": "REQUEST_TIME" }
            ]
        })];

        if mark_memo_month_dirty && !att.remote.memo_id.is_empty() {
            if let Some((_id, map)) = self.get_document("memos", &att.remote.memo_id, None).await? {
                if let Some(created_at) = map.get("created_at").and_then(|v| v.as_str()) {
                    if let Some(ym) = memo_year_month(created_at, BUCKET_TIMEZONE) {
                        writes.push(self.build_dirty_month_write(&ym, &now_utc_iso()));
                    }
                }
            }
        }

        let commit_time = self.commit_writes(writes, None).await?;
        att.remote.server_updated_at = commit_time;
        Ok(att)
    }

    async fn create_webhook_memo(
        &self,
        idempotency_key: Option<&str>,
        req: &WebhookMemoRequest,
    ) -> ServerResult<WebhookMemoResponse> {
        let tz = BUCKET_TIMEZONE;

        if let Some(key) = idempotency_key.filter(|k| !k.trim().is_empty()) {
            let key_doc_id = core_rs::sha256_hex(key.trim().as_bytes());
            if let Some((_id, map)) = self.get_document("idempotency_keys", &key_doc_id, None).await?
            {
                if let Some(memo_id) = map.get("memo_id").and_then(|v| v.as_str()) {
                    if let Some((_mid, mmap)) = self.get_document("memos", memo_id, None).await? {
                        return Ok(WebhookMemoResponse {
                            memo: map_to_remote_memo(mmap)?,
                            idempotent_replay: true,
                        });
                    }
                }
            }

            let mut memo = build_webhook_memo(req)?;
            let now_iso = now_utc_iso();
            let tx = self.begin_transaction().await?;
            // Re-check inside transaction for race-free idempotency
            if let Some((_id, map)) = self
                .get_document("idempotency_keys", &key_doc_id, Some(&tx))
                .await?
            {
                self.rollback_transaction(&tx).await;
                if let Some(memo_id) = map.get("memo_id").and_then(|v| v.as_str()) {
                    if let Some((_mid, mmap)) = self.get_document("memos", memo_id, None).await? {
                        return Ok(WebhookMemoResponse {
                            memo: map_to_remote_memo(mmap)?,
                            idempotent_replay: true,
                        });
                    }
                }
            }

            let mut writes = vec![
                self.build_memo_write(&memo, false)?,
                json!({
                    "update": {
                        "name": self.doc_name("idempotency_keys", &key_doc_id),
                        "fields": {
                            "key": { "stringValue": key.trim() },
                            "memo_id": { "stringValue": memo.remote.id },
                            "created_at": fs_timestamp(&now_iso),
                        }
                    }
                }),
            ];
            if let Some(ym) = memo_year_month(&memo.remote.created_at, tz) {
                writes.push(self.build_dirty_month_write(&ym, &now_iso));
            }

            let commit_time = self.commit_writes(writes, Some(&tx)).await?;
            memo.remote.server_updated_at = commit_time;
            return Ok(WebhookMemoResponse {
                memo: memo.remote,
                idempotent_replay: false,
            });
        }

        let mut memo = build_webhook_memo(req)?;
        let now_iso = now_utc_iso();
        let mut writes = vec![self.build_memo_write(&memo, false)?];
        if let Some(ym) = memo_year_month(&memo.remote.created_at, tz) {
            writes.push(self.build_dirty_month_write(&ym, &now_iso));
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
        for (_doc_id, map) in rows {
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

    async fn mark_month_dirty(&self, year_month: &str, now_iso: &str) -> ServerResult<()> {
        let write = self.build_dirty_month_write(year_month, now_iso);
        self.commit_writes(vec![write], None).await?;
        Ok(())
    }

    async fn mark_all_months_dirty(&self, now_iso: &str) -> ServerResult<usize> {
        let months = self.collect_all_memo_months().await?;
        let count = months.len();
        for chunk in months.into_iter().collect::<Vec<_>>().chunks(200) {
            let writes: Vec<Value> = chunk
                .iter()
                .map(|m| self.build_dirty_month_write(m, now_iso))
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

        // Only clear `dirty` if no newer edit advanced `dirty_since` while we were uploading.
        let keep_dirty = match (expected_dirty_since, current_dirty_since) {
            (Some(exp), Some(cur)) => cur > exp,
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
        self.commit_writes(vec![write], Some(&tx)).await?;
        Ok(())
    }

    async fn list_active_memos_in_range(
        &self,
        start_utc: &str,
        end_utc: &str,
    ) -> ServerResult<Vec<RemoteMemo>> {
        let q = json!({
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
                { "field": { "fieldPath": "created_at" }, "direction": "DESCENDING" }
            ]
        });
        let rows = self.run_query(q).await?;
        let mut out = Vec::with_capacity(rows.len());
        for (doc_id, mut map) in rows {
            if !map.contains_key("id") {
                map.insert("id".into(), Value::String(doc_id));
            }
            out.push(map_to_remote_memo(map)?);
        }
        Ok(out)
    }

    async fn get_attachments_by_ids(
        &self,
        ids: &[String],
    ) -> ServerResult<HashMap<String, RemoteAttachment>> {
        let mut out = HashMap::new();
        for id in ids {
            if let Some(att) = self.get_attachment(id).await? {
                out.insert(id.clone(), att.remote);
            }
        }
        Ok(out)
    }

    async fn get_memo_previews_by_ids(
        &self,
        ids: &[String],
    ) -> ServerResult<HashMap<String, String>> {
        let mut out = HashMap::new();
        for id in ids {
            if let Some((_doc_id, map)) = self.get_document("memos", id, None).await? {
                let is_deleted = map.get("deleted_at").and_then(|v| v.as_str()).is_some()
                    || map.get("purged_at").and_then(|v| v.as_str()).is_some();
                if !is_deleted {
                    if let Some(content) = map.get("content").and_then(|v| v.as_str()) {
                        out.insert(id.clone(), content.to_string());
                    }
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

    async fn export_all_for_backup(&self) -> ServerResult<BackupSnapshot> {
        let mut memos = Vec::new();
        let mut cursor = SyncCursor::default();
        loop {
            let page = self.pull_memos(&cursor, 500).await?;
            memos.extend(page.items);
            if !page.has_more {
                break;
            }
            cursor = page.next_cursor;
        }

        let mut attachments = Vec::new();
        let mut cursor = SyncCursor::default();
        loop {
            let page = self.pull_attachments(&cursor, 500).await?;
            attachments.extend(page.items);
            if !page.has_more {
                break;
            }
            cursor = page.next_cursor;
        }

        let mut tags = Vec::new();
        let mut cursor = SyncCursor::default();
        loop {
            let page = self.pull_tags(&cursor, 500).await?;
            tags.extend(page.items);
            if !page.has_more {
                break;
            }
            cursor = page.next_cursor;
        }

        let mut settings = Vec::new();
        let mut cursor = SyncCursor::default();
        loop {
            let page = self.pull_settings(&cursor, 500).await?;
            settings.extend(page.items);
            if !page.has_more {
                break;
            }
            cursor = page.next_cursor;
        }

        Ok(BackupSnapshot {
            memos,
            attachments,
            tags,
            settings,
        })
    }

    async fn restore_memo(&self, memo: RemoteMemo) -> ServerResult<()> {
        let is_active = memo.deleted_at.is_none() && memo.purged_at.is_none();
        let embedding_pending = is_active && !memo.content.trim().is_empty();
        let cloud = CloudMemo {
            remote: memo,
            is_active,
            embedding_pending,
        };
        let write = self.build_memo_write(&cloud, false)?;
        self.commit_writes(vec![write], None).await?;
        Ok(())
    }

    async fn restore_attachment(&self, att: RemoteAttachment) -> ServerResult<()> {
        let cloud = CloudAttachment {
            remote: att,
            drive_deleted_at: None,
        };
        let _ = self.save_attachment(cloud, false).await?;
        Ok(())
    }

    async fn restore_tag(&self, tag: RemoteTag) -> ServerResult<()> {
        let doc_id = tag_doc_id(&tag.path);
        let write = json!({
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
        });
        self.commit_writes(vec![write], None).await?;
        Ok(())
    }

    async fn restore_setting(&self, setting: RemoteSetting) -> ServerResult<()> {
        let write = json!({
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
        });
        self.commit_writes(vec![write], None).await?;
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
    let remote = map_to_remote_memo(map)?;
    Ok(CloudMemo {
        remote,
        is_active,
        embedding_pending,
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
                created_at: "2026-12-12T10:00:00.000Z".into(),
                updated_at: "2026-12-12T10:00:00.000Z".into(),
                server_updated_at: "2026-12-12T10:00:00.000Z".into(),
                deleted_at: None,
                purged_at: None,
                source: MemoSource::Manual,
            },
            is_active: true,
            embedding_pending: true,
        };

        let w = repo.build_memo_write(&memo, false).unwrap();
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
