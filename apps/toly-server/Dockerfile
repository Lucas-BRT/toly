FROM rust:1.99.1-slim-bookworm AS builder
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends gcc libc6-dev pkg-config libssl-dev git && rm -rf /var/lib/apt/lists/*
RUN cargo install --locked topcoat-cli --version 0.12.0
COPY Cargo.toml Cargo.lock install.sh ./
COPY apps ./apps
COPY crates ./crates
COPY tools ./tools
RUN cargo build --release --locked -p toly-server \
    && cd apps/toly-server && topcoat asset bundle --release --out /app/target/release/assets

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=builder /app/target/release/toly-server /usr/local/bin/toly-server
COPY --from=builder /app/target/release/assets /usr/local/bin/assets
ENV TOLY_SERVER_BIND=0.0.0.0:3000
ENV TOLY_MIRROR_DATA=/data/releases
ENV TOLY_TELEMETRY_DB=/data/toly-metrics.db
VOLUME ["/data"]
EXPOSE 3000
CMD ["toly-server"]
