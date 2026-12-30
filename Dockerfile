FROM rust:1-bookworm AS core
WORKDIR /build
COPY Cargo.toml Cargo.lock desktop-openapi.json ./
COPY src/ src/
COPY ui/ ui/
RUN cargo build --locked --release

FROM node:24-bookworm-slim AS api
RUN mkdir -p /data /app/target/release && chown 1000:1000 /data
WORKDIR /app
COPY --from=core /build/target/release/relay-core ./target/release/relay-core
COPY accounts/*.mjs accounts/
COPY accounts/public/ accounts/public/
COPY README.md Cargo.toml ./
COPY src/ src/
USER 1000:1000
ENV XDG_STATE_HOME=/data
ENTRYPOINT ["node","accounts/start.mjs","--no-open"]
