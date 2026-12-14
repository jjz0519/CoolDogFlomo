param(
    [Parameter(Mandatory = $true)]
    [string]$ProjectId,

    [string]$Region = "asia-east1",
    [string]$ArtifactRepo = "cooldog",
    [string]$ServiceName = "cooldog-server",
    [string]$SecretName = "cooldog-secrets",
    [string]$SchedulerJobName = "cooldog-flush-10m",
    [string]$SchedulerServiceAccount = "",
    [string]$RuntimeServiceAccount = "",
    [string]$VertexAiLocation = "us-central1",
    [int]$DailyEmbeddingLimit = 2000
)

$ErrorActionPreference = "Stop"

function Invoke-Checked {
    param([string]$Label, [scriptblock]$Action)
    & $Action
    if ($LASTEXITCODE -ne 0) {
        throw "$Label failed with exit code $LASTEXITCODE"
    }
}

$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..\..")
$Tag = (Get-Date -Format "yyyyMMdd-HHmmss")
$Image = "$Region-docker.pkg.dev/$ProjectId/$ArtifactRepo/$ServiceName`:$Tag"

Write-Host "==> [1/4] Building container image via Cloud Build: $Image" -ForegroundColor Cyan
Push-Location $RepoRoot
try {
    Invoke-Checked "gcloud builds submit" {
        gcloud builds submit `
            --project $ProjectId `
            --config infra/cloudrun/cloudbuild.yaml `
            --substitutions "_IMAGE=$Image" `
            .
    }
} finally {
    Pop-Location
}

Write-Host "==> [2/4] Deploying Cloud Run service: $ServiceName (Scale-to-Zero, max-instances=2, concurrency=10)" -ForegroundColor Cyan
$deployArgs = @(
    "run", "deploy", $ServiceName,
    "--project", $ProjectId,
    "--region", $Region,
    "--image", $Image,
    "--platform", "managed",
    "--allow-unauthenticated",
    "--min-instances", "0",
    "--max-instances", "2",
    "--concurrency", "10",
    "--cpu", "1",
    "--memory", "512Mi",
    "--cpu-boost",
    "--timeout", "120",
    "--update-env-vars", "GCP_PROJECT_ID=$ProjectId,STORAGE_BACKEND=firestore,VERTEX_AI_LOCATION=$VertexAiLocation,DAILY_EMBEDDING_LIMIT=$DailyEmbeddingLimit",
    "--set-secrets", "COOLDOG_SECRET_JSON=${SecretName}:latest"
)
if ($RuntimeServiceAccount -ne "") {
    $deployArgs += @("--service-account", $RuntimeServiceAccount)
}
Invoke-Checked "gcloud run deploy" { & gcloud @deployArgs }

$ServiceUrl = (gcloud run services describe $ServiceName --project $ProjectId --region $Region --format "value(status.url)").Trim()
if ($LASTEXITCODE -ne 0 -or -not $ServiceUrl) {
    throw "Failed to resolve Cloud Run service URL"
}
Write-Host "Cloud Run URL: $ServiceUrl" -ForegroundColor Green

# Configure SCHEDULER_AUDIENCE to match the exact deployed Cloud Run URL (fail-closed OIDC validation).
Invoke-Checked "gcloud run services update SCHEDULER_AUDIENCE" {
    gcloud run services update $ServiceName `
        --project $ProjectId `
        --region $Region `
        --update-env-vars "SCHEDULER_AUDIENCE=$ServiceUrl"
}

Write-Host "==> [3/4] Deploying Firestore composite indexes" -ForegroundColor Cyan
Write-Host "Tip: run 'firebase deploy --only firestore:indexes' or create indexes from infra/cloudrun/firestore.indexes.json."

if ($SchedulerServiceAccount -ne "") {
    Write-Host "==> [4/4] Configuring Cloud Scheduler 10-minute /internal/flush job ($SchedulerJobName)" -ForegroundColor Cyan
    $TargetUri = "$ServiceUrl/internal/flush"

    & gcloud scheduler jobs describe $SchedulerJobName --project $ProjectId --location $Region *> $null
    if ($LASTEXITCODE -eq 0) {
        Invoke-Checked "gcloud scheduler jobs update" {
            gcloud scheduler jobs update http $SchedulerJobName `
                --project $ProjectId `
                --location $Region `
                --schedule "*/10 * * * *" `
                --uri $TargetUri `
                --http-method POST `
                --oidc-service-account-email $SchedulerServiceAccount `
                --oidc-token-audience $ServiceUrl `
                --attempt-deadline 120s
        }
    } else {
        Invoke-Checked "gcloud scheduler jobs create" {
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
    }
    Write-Host "Cloud Scheduler job '$SchedulerJobName' configured -> $TargetUri" -ForegroundColor Green
} else {
    Write-Host "==> [4/4] Skipping Cloud Scheduler (pass -SchedulerServiceAccount <email> to configure /internal/flush cron)" -ForegroundColor Yellow
}

Write-Host "Deployment complete! Health check: $ServiceUrl/api/v1/health" -ForegroundColor Green
