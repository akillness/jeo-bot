# syntax=docker/dockerfile:1.7
# Multi-stage hardened nonroot Dockerfile for jeo-bot (Option B single-node).
# Pinned versions; final runtime installs bubblewrap for Linux sandbox enforcement
# and runs as UID/GID 10001.
# For production supply-chain pinning, append `@sha256:<digest>` to both FROM lines:
#   docker buildx imagetools inspect rust:1.87.0-bookworm
#   docker buildx imagetools inspect debian:12.10-slim

FROM rust:1.87.0-bookworm AS builder
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY rattle ./rattle
ARG CARGO_FEATURES=""
RUN cargo build --release --locked --bin jeo-bot ${CARGO_FEATURES:+--features "$CARGO_FEATURES"}

FROM debian:12.10-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates bubblewrap \
    && rm -rf /var/lib/apt/lists/* /var/cache/apt/* \
    && groupadd --gid 10001 nonroot \
    && useradd --uid 10001 --gid 10001 --home-dir /data --no-create-home --shell /usr/sbin/nologin nonroot \
    && mkdir -p /data/.jeo-bot \
    && chown -R 10001:10001 /data

COPY --from=builder /src/target/release/jeo-bot /usr/local/bin/jeo-bot
USER 10001:10001
ENV HOME=/data
ENV JEO_BOT_HOME=/data/.jeo-bot
ENV JEO_BOT_SANDBOX_MODE=enforce
VOLUME ["/data/.jeo-bot"]
EXPOSE 4789

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD ["jeo-bot", "healthcheck", "--url", "http://127.0.0.1:4789/healthz"]

ENTRYPOINT ["/usr/local/bin/jeo-bot"]
CMD ["serve", "--ui", "--host", "127.0.0.1", "--port", "4789"]
