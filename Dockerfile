# syntax=docker/dockerfile:1
# Multi-stage build: a big builder image compiles, a tiny runtime image ships.
# Nothing here is architecture-specific; building on an arm64 host (Oracle
# Ampere A1) yields arm64 binaries, on amd64 yields amd64.

# ---- Stage 1: builder ------------------------------------------------------
FROM rust:1-bookworm AS builder
WORKDIR /app

# sqlx's query! macros normally check SQL against a live database at compile
# time. Offline mode uses the committed .sqlx/ metadata instead, so no DB is
# needed during `docker build`.
ENV SQLX_OFFLINE=true

# rust-toolchain.toml is excluded via .dockerignore, so rustup does not fetch
# a second toolchain; the image's own stable Rust is used.
COPY . .

# Cache mounts persist between builds on the builder host but are NOT part of
# the image: the cargo registry/git caches (downloaded crates) and target/
# (incremental compiled output) make rebuilds fast. Because target/ is a cache
# mount it vanishes when the RUN ends, so the binaries are copied out to /out.
# --locked fails the build if Cargo.lock is out of date.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/app/target \
    cargo build --release --locked -p courtside -p courtside-cli \
    && mkdir -p /out \
    && cp target/release/courtside target/release/courtside-cli /out/

# ---- Stage 2: runtime ------------------------------------------------------
FROM debian:bookworm-slim

# ca-certificates: reqwest (rustls + platform verifier) uses the system trust
# store, so without it every HTTPS call to ESPN fails.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*

# Run as a non-root user with a fixed uid. /data/archive is created and owned
# by it *before* the volume is mounted: Docker copies that ownership into a
# fresh named volume, so the app can write archives.
RUN useradd --system --uid 10001 --no-create-home --shell /usr/sbin/nologin courtside \
    && mkdir -p /data/archive \
    && chown -R courtside:courtside /data

COPY --from=builder /out/courtside /out/courtside-cli /usr/local/bin/

ENV ARCHIVE_DIR=/data/archive \
    BIND_ADDR=0.0.0.0:8080
USER 10001
EXPOSE 8080

# DB migrations are embedded in the binary, so nothing else is needed.
# courtside-cli is in the same image: `docker compose exec app courtside-cli ...`.
ENTRYPOINT ["/usr/local/bin/courtside"]
