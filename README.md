# CoolDogFlomo

Local-first card-based note-taking application inspired by Flomo PRO.  
See [docs/DESIGN.md](docs/DESIGN.md) for the complete architecture and roadmap.

## Workspace Layout

```text
CoolDogFlomo/
├── docs/DESIGN.md              # Architecture & phase roadmap
├── shared/
│   └── tag-syntax-tests.json   # Authoritative tag & memo-ref test suite (shared by core-rs & desktop)
├── crates/
│   ├── core-rs/                # Shared Rust engine (SQLite + FTS5, parser, media, sync engine, mirror renderer)
│   ├── core-uniffi/            # UniFFI bindings crate for Android Kotlin
│   └── server/                 # GCP Cloud Run server (Sync API, Webhook, Drive mirror/attachments/backups, /internal/flush)
├── apps/
│   ├── desktop/                # Windows desktop app (Tauri v2 + Svelte 5 + Tiptap + Credential Manager sync)
│   └── android/                # Android app (Kotlin + Jetpack Compose + UniFFI + Keystore + WorkManager)
├── infra/
│   └── cloudrun/               # Dockerfile, Firestore composite indexes, deploy scripts & operations guide
└── scripts/
    └── build-android-uniffi.ps1 # Cross-compile core-uniffi to aarch64-linux-android
```

## Quick Commands

### Rust Core, Server & UniFFI Tests
```powershell
cargo test --workspace
```

### Phase 2 Cloud Run Server (Local Dev & Tools)
```powershell
# Run server locally with in-memory Firestore/Drive mock
$env:STORAGE_BACKEND = "memory"
$env:MASTER_API_TOKEN = "dev-master-token"
$env:WEBHOOK_TOKEN = "dev-webhook-token"
$env:ALLOW_UNAUTHENTICATED_FLUSH = "true"
cargo run -p cooldog-server --bin cooldog-server

# Pre-flight verify live Firestore REST v1 & Google Drive REST v3
cargo run -p cooldog-server --bin verify-gcp

# One-time local Google Drive OAuth2 (drive.file) refresh token helper
cargo run -p cooldog-server --bin drive-oauth

# Restore weekly .jsonl.gz backup into Firestore
cargo run -p cooldog-server --bin restore-backup -- 2026-12-12.jsonl.gz
```

See [infra/cloudrun/README.md](infra/cloudrun/README.md) for Cloud Run & Cloud Scheduler deployment.

### Desktop App (Tauri v2 + Svelte 5 + Tiptap)
```powershell
pnpm --dir apps/desktop install
pnpm --dir apps/desktop check
pnpm --dir apps/desktop test
pnpm --dir apps/desktop build
pnpm --dir apps/desktop tauri dev
```

### Android Cross-Compilation, UniFFI Bindings & APK Build
```powershell
# 1. Cross-compile libcore_uniffi.so for aarch64-linux-android, copy into app jniLibs, and regenerate Kotlin bindings
pwsh -File scripts/build-android-uniffi.ps1 -InstallAppLibs

# 2. Run Android JVM unit tests & build directly installable Debug + Release APKs
Push-Location apps/android
.\gradlew.bat testDebugUnitTest assembleDebug assembleRelease
Pop-Location
```

Output APKs:
- `apps/android/app/build/outputs/apk/release/app-release.apk`
- `apps/android/app/build/outputs/apk/debug/app-debug.apk`
