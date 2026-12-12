# Multi-stage Dockerfile for CoolDogFlomo Cloud Run Server (Rust axum)
# Build from repository root:
#   docker build -f infra/cloudrun/Dockerfile -t cooldog-server .

FROM rust:1.86-bookworm AS builder

WORKDIR /app

# Copy workspace manifests first for dependency caching
COPY Cargo.toml Cargo.lock ./
COPY crates/core-rs/Cargo.toml crates/core-rs/Cargo.toml
COPY crates/core-uniffi/Cargo.toml crates/core-uniffi/Cargo.toml
COPY crates/server/Cargo.toml crates/server/Cargo.toml

# Copy sources
COPY crates/core-rs crates/core-rs
COPY crates/core-uniffi crates/core-uniffi
COPY crates/server crates/server
COPY shared shared

# Build release binary for cooldog-server
RUN cargo build --release -p cooldog-server --bin cooldog-server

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
