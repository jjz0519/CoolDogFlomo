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
│   ├── core-rs/                # Shared Rust engine (SQLite + FTS5, parser, media, heatmap, daily review)
│   └── core-uniffi/            # UniFFI bindings crate for Android Kotlin
├── apps/
│   ├── desktop/                # Windows desktop app (Tauri v2 + Svelte 5 + Tiptap)
│   └── android/bindings-smoke/ # UniFFI Kotlin CRUD smoke test harness
└── scripts/
    └── build-android-uniffi.ps1 # Cross-compile core-uniffi to aarch64-linux-android
```

## Phase 1 Quick Commands

### Rust Core & UniFFI Tests
```powershell
cargo test --workspace
```

### Desktop App (Tauri v2 + Svelte 5 + Tiptap)
```powershell
pnpm --dir apps/desktop install
pnpm --dir apps/desktop check
pnpm --dir apps/desktop test
pnpm --dir apps/desktop build
pnpm --dir apps/desktop tauri dev
```

### Android Cross-Compilation & UniFFI Kotlin Bindings
```powershell
# Cross-compile libcore_uniffi.so for aarch64-linux-android
pwsh -File scripts/build-android-uniffi.ps1

# Generate Kotlin bindings
cargo run -p core-uniffi --features bindgen-cli --bin uniffi-bindgen -- `
  generate --library target/debug/core_uniffi.dll --language kotlin `
  --out-dir apps/android/bindings-smoke/generated
```
