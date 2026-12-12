#!/usr/bin/env bash
set -euo pipefail

PROJECT_ID="${1:?Usage: ./deploy.sh <PROJECT_ID> [REGION] [SCHEDULER_SA]}"
REGION="${2:-asia-east1}"
SCHEDULER_SA="${3:-}"
SERVICE_NAME="${SERVICE_NAME:-cooldog-server}"
SECRET_NAME="${SECRET_NAME:-cooldog-secrets}"
SCHEDULER_JOB_NAME="${SCHEDULER_JOB_NAME:-cooldog-flush-10m}"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
IMAGE="gcr.io/${PROJECT_ID}/${SERVICE_NAME}:latest"

echo "==> [1/3] Building image via Cloud Build: ${IMAGE}"
(cd "$REPO_ROOT" && gcloud builds submit --project "$PROJECT_ID" --config infra/cloudrun/cloudbuild.yaml --substitutions "_IMAGE=${IMAGE}" .)

echo "==> [2/3] Deploying Cloud Run service: ${SERVICE_NAME}"
gcloud run deploy "$SERVICE_NAME" \
  --project "$PROJECT_ID" \
  --region "$REGION" \
  --image "$IMAGE" \
  --platform managed \
  --allow-unauthenticated \
  --min-instances 0 \
  --max-instances 2 \
  --cpu 1 \
  --memory 512Mi \
  --cpu-boost \
  --timeout 120 \
  --set-env-vars "GCP_PROJECT_ID=${PROJECT_ID},STORAGE_BACKEND=firestore" \
  --set-secrets "COOLDOG_SECRET_JSON=${SECRET_NAME}:latest"

SERVICE_URL="$(gcloud run services describe "$SERVICE_NAME" --project "$PROJECT_ID" --region "$REGION" --format 'value(status.url)')"
echo "Cloud Run URL: ${SERVICE_URL}"

if [[ -n "$SCHEDULER_SA" ]]; then
  echo "==> [3/3] Upserting Cloud Scheduler job ${SCHEDULER_JOB_NAME}"
  if gcloud scheduler jobs describe "$SCHEDULER_JOB_NAME" --project "$PROJECT_ID" --location "$REGION" >/dev/null 2>&1; then
    gcloud scheduler jobs update http "$SCHEDULER_JOB_NAME" \
      --project "$PROJECT_ID" \
      --location "$REGION" \
      --schedule "*/10 * * * *" \
      --uri "${SERVICE_URL}/internal/flush" \
      --http-method POST \
      --oidc-service-account-email "$SCHEDULER_SA" \
      --oidc-token-audience "$SERVICE_URL" \
      --attempt-deadline 120s
  else
    gcloud scheduler jobs create http "$SCHEDULER_JOB_NAME" \
      --project "$PROJECT_ID" \
      --location "$REGION" \
      --schedule "*/10 * * * *" \
      --uri "${SERVICE_URL}/internal/flush" \
      --http-method POST \
      --oidc-service-account-email "$SCHEDULER_SA" \
      --oidc-token-audience "$SERVICE_URL" \
      --attempt-deadline 120s
  fi
fi

echo "Done! Health check: ${SERVICE_URL}/healthz"
