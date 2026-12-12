param(
    [Parameter(Mandatory = $true)]
    [string]$ProjectId,

    [string]$Region = "asia-east1",
    [string]$ServiceName = "cooldog-server",
    [string]$SecretName = "cooldog-secrets",
    [string]$SchedulerJobName = "cooldog-flush-10m",
    [string]$SchedulerServiceAccount = ""
)

$ErrorActionPreference = "Stop"

$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..\..")
$Image = "gcr.io/$ProjectId/$ServiceName`:latest"

Write-Host "==> [1/4] Building container image via Cloud Build: $Image" -ForegroundColor Cyan
Push-Location $RepoRoot
try {
    gcloud builds submit `
        --project $ProjectId `
        --config infra/cloudrun/cloudbuild.yaml `
        --substitutions "_IMAGE=$Image" `
        .
} finally {
    Pop-Location
}

Write-Host "==> [2/4] Deploying Cloud Run service: $ServiceName (Scale-to-Zero, max-instances=2, CPU boost)" -ForegroundColor Cyan
gcloud run deploy $ServiceName `
    --project $ProjectId `
    --region $Region `
    --image $Image `
    --platform managed `
    --allow-unauthenticated `
    --min-instances 0 `
    --max-instances 2 `
    --cpu 1 `
    --memory 512Mi `
    --cpu-boost `
    --timeout 120 `
    --set-env-vars "GCP_PROJECT_ID=$ProjectId,STORAGE_BACKEND=firestore" `
    --set-secrets "COOLDOG_SECRET_JSON=${SecretName}:latest"

$ServiceUrl = (gcloud run services describe $ServiceName --project $ProjectId --region $Region --format "value(status.url)").Trim()
Write-Host "Cloud Run URL: $ServiceUrl" -ForegroundColor Green

Write-Host "==> [3/4] Deploying Firestore composite indexes" -ForegroundColor Cyan
Write-Host "Tip: run 'firebase deploy --only firestore:indexes' or create indexes from infra/cloudrun/firestore.indexes.json."

if ($SchedulerServiceAccount -ne "") {
    Write-Host "==> [4/4] Configuring Cloud Scheduler 10-minute /internal/flush job ($SchedulerJobName)" -ForegroundColor Cyan
    $TargetUri = "$ServiceUrl/internal/flush"

    $existing = gcloud scheduler jobs list --project $ProjectId --location $Region --format "value(name)" | Select-String -SimpleMatch $SchedulerJobName
    if ($existing) {
        gcloud scheduler jobs update http $SchedulerJobName `
            --project $ProjectId `
            --location $Region `
            --schedule "*/10 * * * *" `
            --uri $TargetUri `
            --http-method POST `
            --oidc-service-account-email $SchedulerServiceAccount `
            --oidc-token-audience $ServiceUrl `
            --attempt-deadline 120s
    } else {
        gcloud scheduler jobs create http $SchedulerJobName `
            --project $ProjectId `
            --location $Region `
            --schedule "*/10 * * * *" `
            --uri $TargetUri `
            --http-method POST `
            --oidc-service-account-email $SchedulerServiceAccount `
            --oidc-token-audience $ServiceUrl `
            --attempt-deadline 120s
    }
    Write-Host "Cloud Scheduler job '$SchedulerJobName' configured -> $TargetUri" -ForegroundColor Green
} else {
    Write-Host "==> [4/4] Skipping Cloud Scheduler (pass -SchedulerServiceAccount <email> to configure /internal/flush cron)" -ForegroundColor Yellow
}

Write-Host "Deployment complete! Health check: $ServiceUrl/healthz" -ForegroundColor Green
