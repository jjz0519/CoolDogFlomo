# CoolDogFlomo Cloud Run Deployment & Operations Guide (Phase 2 & Phase 3)

## 1. Prerequisites
- A GCP project with the following APIs enabled:
  - **Firestore (Native Mode)** (`firestore.googleapis.com`)
  - **Cloud Run** (`run.googleapis.com`)
  - **Cloud Build** (`cloudbuild.googleapis.com`)
  - **Secret Manager** (`secretmanager.googleapis.com`)
  - **Cloud Scheduler** (`cloudscheduler.googleapis.com`)
  - **Google Drive API** (`drive.googleapis.com`)
  - **Vertex AI API** (`aiplatform.googleapis.com`) — required for Phase 3 `gemini-embedding-001` (256-dim int8 quantized embeddings)
- A Google Cloud OAuth 2.0 Client ID (Desktop app) with the OAuth consent screen **published to Production (正式版)** so the `drive.file` refresh token never expires after 7 days (see `docs/DESIGN.md` Section 6.3).

## 2. Obtain Google Drive Refresh Token (One-Time)
```powershell
$env:DRIVE_CLIENT_ID = "<your-oauth-client-id>"
$env:DRIVE_CLIENT_SECRET = "<your-oauth-client-secret>"
cargo run -p cooldog-server --bin drive-oauth
```
Follow the printed Google OAuth URL (requests minimal `https://www.googleapis.com/auth/drive.file` scope).

## 3. Create Single Merged JSON Secret in Secret Manager & Grant IAM
Generate independent 256-bit random tokens (`MASTER_API_TOKEN`, `WEBHOOK_TOKEN`), then store one JSON secret `cooldog-secrets`:
```json
{
  "master_api_token": "<256-bit-hex>",
  "webhook_token": "<256-bit-hex>",
  "drive_client_id": "<oauth-client-id>",
  "drive_client_secret": "<oauth-client-secret>",
  "drive_refresh_token": "<oauth-refresh-token>",
  "drive_root_folder": "CoolDogFlomo",
  "scheduler_service_account": "cooldog-scheduler@<PROJECT_ID>.iam.gserviceaccount.com",
  "scheduler_audience": "https://<YOUR_CLOUD_RUN_URL>"
}
```
```powershell
gcloud secrets create cooldog-secrets --data-file=secrets.json --project <PROJECT_ID>
```
Grant the Cloud Run runtime service account these three roles:
- `roles/secretmanager.secretAccessor`
- `roles/datastore.user`
- `roles/aiplatform.user` (for Vertex AI `gemini-embedding-001` online prediction)

`scheduler_service_account` and the three `drive_*` fields are required: the server refuses `/internal/flush` without the scheduler account (any Google account can mint a signed ID token), and refuses to start in Firestore mode without Drive credentials (instead of silently keeping uploads in memory).

## 4. Pre-Flight Verification (Firestore + Google Drive + Vertex AI)
Before deploying, verify Rust direct REST calls against live Firestore, Google Drive, and Vertex AI (`gemini-embedding-001`, 256-dim int8 quantized):
```powershell
$env:GCP_PROJECT_ID = "<PROJECT_ID>"
$env:VERTEX_AI_LOCATION = "us-central1"
$env:COOLDOG_SECRET_JSON = Get-Content secrets.json -Raw
cargo run -p cooldog-server --bin verify-gcp
```

## 5. Deploy Firestore Indexes & Field Exclusions
Apply [firestore.indexes.json](firestore.indexes.json) (either via `firebase deploy --only firestore:indexes` or `gcloud firestore indexes`):
- Composite indexes:
  - `memos`: `(is_active ASC, created_at DESC)`
  - `memos`: `(is_active ASC, embedding_pending ASC)` (used by `/internal/flush` embedding backfill)
  - `memos`: `(purged_at ASC, deleted_at ASC)`
  - `attachments`: `(drive_deleted_at ASC, deleted_at ASC)`
- **No Firestore vector indexes** (all vector cosine similarity runs locally on Windows & Android SQLite).
- Single-field index exclusions (`fieldOverrides` with `indexes: []`) on `memos.content`, `memos.embedding_i8`, and `memos.flag_updated_at` to minimize Firestore storage cost.

## 6. Deploy to Cloud Run + Cloud Scheduler
```powershell
pwsh -File infra/cloudrun/deploy.ps1 `
  -ProjectId <PROJECT_ID> `
  -Region asia-east1 `
  -VertexAiLocation us-central1 `
  -DailyEmbeddingLimit 2000 `
  -SchedulerServiceAccount "cooldog-scheduler@<PROJECT_ID>.iam.gserviceaccount.com"
```
Optional runtime environment variables:
- `VERTEX_AI_LOCATION` (default `us-central1`)
- `VERTEX_AI_EMBEDDING_MODEL` (default `gemini-embedding-001`)
- `DAILY_EMBEDDING_LIMIT` (default `2000`; can be raised temporarily during initial historical backfill). `/internal/flush` backfill only spends up to 80% of it; the remaining 20% stays reserved for `/embed/query` and inline push/webhook embeddings.
- `EMBEDDING_BACKEND` (`vertex` / `mock` / `disabled`; defaults to `vertex` in Firestore mode and `mock` in Memory mode)

## 7. Historical Embedding Backfill & Query Endpoint Test
Existing active memos already carry `embedding_pending = true`. Once deployed, Cloud Scheduler's 10-minute `/internal/flush` automatically backfills up to 40 memos per tick (concurrency 4, 35s budget, protected by `DAILY_EMBEDDING_LIMIT`), and both desktop and Android clients incrementally pull the 256-byte `embedding_i8` vectors into local SQLite.

Verify `POST /api/v1/embed/query` (returns 256-byte Base64 int8 query vector without reading Firestore):
```powershell
curl -X POST "https://<YOUR_CLOUD_RUN_URL>/api/v1/embed/query" `
  -H "Authorization: Bearer <MASTER_API_TOKEN>" `
  -H "Content-Type: application/json" `
  -d '{"query":"手冲咖啡萃取参数"}'
```

## 8. Monitoring & Cost Guardrails
- Cloud Run is deployed with `--min-instances 0 --max-instances 2 --cpu-boost`.
- Daily Vertex AI calls are capped by `DAILY_EMBEDDING_LIMIT` (bucketed in `Pacific/Auckland` via `system_state`). Hitting the daily quota sets `embedding_quota_reached: true` and returns HTTP `200` on `/internal/flush` (protective circuit breaker, not a 5xx alert); Vertex AI auth/5xx failures still return `500` so Cloud Monitoring alerts fire.
- A memo whose text Vertex AI rejects permanently (HTTP 400 / invalid vector) is only logged; after 3 rejections it leaves the backfill queue (`embedding_attempts`, server-only) until its content changes. Three consecutive failures within one tick abort that tick's backfill and return `500`.
- Configure a **Cloud Monitoring log/metric alert** on HTTP 5xx for `/internal/flush` and a GCP Billing Budget alert (e.g. `$2/month`).

## 9. Webhook Quick Test (Idempotent)
```powershell
curl -X POST "https://<YOUR_CLOUD_RUN_URL>/api/v1/webhook/memo" `
  -H "Authorization: Bearer <WEBHOOK_TOKEN>" `
  -H "Idempotency-Key: shortcut-2026-12-12-001" `
  -H "Content-Type: application/json" `
  -d '{"content":"通过快捷指令写入 #收件箱"}'
```

## 10. Disaster Recovery (Restore from Weekly `.jsonl.gz` Backup)
```powershell
# Restore from a local backup file:
$env:GCP_PROJECT_ID = "<PROJECT_ID>"
cargo run -p cooldog-server --bin restore-backup -- 2026-12-12.jsonl.gz

# Or pull directly from Google Drive CoolDogFlomo/Backups/:
$env:GCP_PROJECT_ID = "<PROJECT_ID>"
$env:COOLDOG_SECRET_JSON = Get-Content secrets.json -Raw
cargo run -p cooldog-server --bin restore-backup -- --from-drive 2026-12-12.jsonl.gz
```
Restored active memos are automatically marked `embedding_pending = true`, and all historical months are marked `dirty = true` for mirror regeneration.
