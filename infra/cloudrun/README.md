# CoolDogFlomo Cloud Run Deployment & Operations Guide (Phase 2)

## 1. Prerequisites
- A GCP project with **Firestore (Native Mode)**, **Cloud Run**, **Cloud Build**, **Secret Manager**, **Cloud Scheduler**, and **Google Drive API** enabled.
- A Google Cloud OAuth 2.0 Client ID (Desktop app) with the OAuth consent screen **published to Production (正式版)** so the `drive.file` refresh token never expires after 7 days (see `docs/DESIGN.md` Section 6.3).

## 2. Obtain Google Drive Refresh Token (One-Time)
```powershell
$env:DRIVE_CLIENT_ID = "<your-oauth-client-id>"
$env:DRIVE_CLIENT_SECRET = "<your-oauth-client-secret>"
cargo run -p cooldog-server --bin drive-oauth
```
Follow the printed Google OAuth URL (requests minimal `https://www.googleapis.com/auth/drive.file` scope).

## 3. Create Single Merged JSON Secret in Secret Manager
Generate three independent 256-bit random tokens (`MASTER_API_TOKEN`, `WEBHOOK_TOKEN`, `MCP_TOKEN`), then store one JSON secret `cooldog-secrets`:
```json
{
  "master_api_token": "<256-bit-hex>",
  "webhook_token": "<256-bit-hex>",
  "mcp_token": "<256-bit-hex>",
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
Grant the Cloud Run runtime service account `roles/secretmanager.secretAccessor` and `roles/datastore.user`.

`scheduler_service_account` and the three `drive_*` fields are required: the server refuses `/internal/flush` without the scheduler account (any Google account can mint a signed ID token), and refuses to start in Firestore mode without Drive credentials (instead of silently keeping uploads in memory).

## 4. Pre-Flight Verification (Rust -> Firestore & Drive REST API)
Before deploying, verify Rust direct REST calls against your live Firestore and Drive:
```powershell
$env:GCP_PROJECT_ID = "<PROJECT_ID>"
$env:COOLDOG_SECRET_JSON = Get-Content secrets.json -Raw
cargo run -p cooldog-server --bin verify-gcp
```

## 5. Deploy to Cloud Run + Cloud Scheduler
```powershell
pwsh -File infra/cloudrun/deploy.ps1 `
  -ProjectId <PROJECT_ID> `
  -Region asia-east1 `
  -SchedulerServiceAccount "cooldog-scheduler@<PROJECT_ID>.iam.gserviceaccount.com"
```
Then create the composite indexes listed in `infra/cloudrun/firestore.indexes.json` in Firestore.

## 6. Monitoring & Cost Guardrails
- Cloud Run is deployed with `--min-instances 0 --max-instances 2 --cpu-boost`.
- Configure a **Cloud Monitoring log/metric alert** on HTTP 5xx for `/internal/flush` (the endpoint returns `500` with JSON details whenever a Drive mirror/backup/cleanup sub-task fails, preventing silent OAuth token expiry).
- Set a GCP Billing Budget alert (e.g. `$2/month`).

## 7. Webhook Quick Test (Idempotent)
```powershell
curl -X POST "https://<YOUR_CLOUD_RUN_URL>/api/v1/webhook/memo" `
  -H "Authorization: Bearer <WEBHOOK_TOKEN>" `
  -H "Idempotency-Key: shortcut-2026-12-12-001" `
  -H "Content-Type: application/json" `
  -d '{"content":"通过快捷指令写入 #收件箱"}'
```

## 8. Disaster Recovery (Restore from Weekly `.jsonl.gz` Backup)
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
