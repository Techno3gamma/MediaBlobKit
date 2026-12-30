# syntax=docker/dockerfile:1
FROM node:22-bookworm-slim AS web
WORKDIR /web
COPY frontend/package.json frontend/package-lock.json ./
RUN --mount=type=cache,target=/root/.npm npm ci --no-audit --no-fund
COPY frontend/ ./
ENV VITE_API_URL=/api
RUN npm run build && test -s dist/index.html

FROM lukemathwalker/cargo-chef:latest-rust-1-bookworm AS chef
WORKDIR /build
RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config libssl-dev clang lld ca-certificates curl unzip \
    && rm -rf /var/lib/apt/lists/*
ARG CARGO_BUILD_JOBS=1
ENV CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS}
ENV RUSTFLAGS="-C link-arg=-fuse-ld=lld"

FROM chef AS planner
COPY backend/ ./
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS server
COPY --from=planner /build/recipe.json .
RUN cargo chef cook --release --recipe-path recipe.json
COPY backend/ ./
RUN cargo build --release --locked --bin media-blob-kit \
    && install -m 0755 target/release/media-blob-kit /usr/local/bin/media-blob-kit

FROM debian:bookworm-slim AS runtime
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates libssl3 dumb-init curl \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=server /usr/local/bin/media-blob-kit /usr/local/bin/media-blob-kit
COPY --from=web /web/dist/ /app/public/
ENV HOST=0.0.0.0 PORT=3000 RUST_LOG=info STATIC_DIR=/app/public
USER 10001:10001
EXPOSE 3000
HEALTHCHECK --interval=30s --timeout=5s --start-period=45s --retries=3 \
  CMD curl -fsS http://127.0.0.1:3000/health | grep -Eq '"status"[[:space:]]*:[[:space:]]*"ok"' || exit 1
ENTRYPOINT ["/usr/bin/dumb-init", "--", "/usr/local/bin/media-blob-kit"]
