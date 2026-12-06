FROM rust:1.99.1-slim-bookworm AS builder
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends gcc libc6-dev && rm -rf /var/lib/apt/lists/*
COPY Cargo.toml Cargo.lock install.sh ./
COPY apps ./apps
COPY crates ./crates
COPY tools ./tools
RUN cargo build --release --locked -p toly-server

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=builder /app/target/release/toly-server /usr/local/bin/toly-server
ENV TOLY_SERVER_BIND=0.0.0.0:3000
ENV TOLY_MIRROR_DATA=/data/releases
ENV TOLY_TELEMETRY_DB=/data/toly-metrics.db
VOLUME ["/data"]
EXPOSE 3000
CMD ["toly-server"]
