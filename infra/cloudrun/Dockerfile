# Multi-stage Dockerfile for CoolDogFlomo Cloud Run Server (Rust axum)
# Build from repository root:
#   docker build -f infra/cloudrun/Dockerfile -t cooldog-server .

FROM rust:1.100-bookworm AS builder

WORKDIR /app

# Copy workspace manifests first and pre-build dependencies with dummy targets for Docker layer caching
COPY Cargo.toml Cargo.lock ./
COPY crates/core-rs/Cargo.toml crates/core-rs/Cargo.toml
COPY crates/core-uniffi/Cargo.toml crates/core-uniffi/Cargo.toml
COPY crates/server/Cargo.toml crates/server/Cargo.toml
COPY crates/cooldog-cli/Cargo.toml crates/cooldog-cli/Cargo.toml

RUN mkdir -p crates/core-rs/src crates/core-uniffi/src crates/server/src/bin crates/cooldog-cli/src \
    && echo "pub fn _stub() {}" > crates/core-rs/src/lib.rs \
    && echo "pub fn _stub() {}" > crates/core-uniffi/src/lib.rs \
    && echo "pub fn _stub() {}" > crates/server/src/lib.rs \
    && echo "fn main() {}" > crates/server/src/main.rs \
    && echo "fn main() {}" > crates/server/src/bin/verify_gcp.rs \
    && echo "fn main() {}" > crates/server/src/bin/restore_backup.rs \
    && echo "fn main() {}" > crates/server/src/bin/drive_oauth.rs \
    && echo "pub fn _stub() {}" > crates/cooldog-cli/src/lib.rs \
    && echo "fn main() {}" > crates/cooldog-cli/src/main.rs \
    && cargo build --release --locked -p cooldog-server --bin cooldog-server \
    && rm -rf crates/core-rs/src crates/core-uniffi/src crates/server/src crates/cooldog-cli/src

# Copy real sources and build final binary
COPY crates/core-rs crates/core-rs
COPY crates/core-uniffi crates/core-uniffi
COPY crates/server crates/server
COPY crates/cooldog-cli crates/cooldog-cli
COPY shared shared

RUN touch crates/core-rs/src/lib.rs crates/server/src/lib.rs crates/server/src/main.rs \
    && cargo build --release --locked -p cooldog-server --bin cooldog-server

FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*

RUN useradd -m -u 10001 cooldog
USER cooldog

WORKDIR /app
COPY --from=builder /app/target/release/cooldog-server /usr/local/bin/cooldog-server

ENV PORT=8080
ENV STORAGE_BACKEND=firestore
ENV RUST_LOG=cooldog_server=info,tower_http=info

EXPOSE 8080

ENTRYPOINT ["/usr/local/bin/cooldog-server"]
