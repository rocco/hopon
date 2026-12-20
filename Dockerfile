# syntax=docker/dockerfile:1
# The official image currently publishes 1.100.0; install our exact patch toolchain below.
FROM rust:1.100.0-slim-bookworm AS build
WORKDIR /source
# The official slim Rust image already supplies GCC, binutils, libc headers, and CA roots.
RUN rustup toolchain install 1.100.1 --profile minimal --component clippy --component rustfmt
COPY Cargo.toml Cargo.lock rust-toolchain.toml build.rs ./
COPY migrations ./migrations
COPY src ./src
RUN --mount=type=cache,target=/usr/local/cargo/registry cargo build --release --locked

FROM debian:bookworm-slim AS runtime
RUN mkdir -p /app /data && chown 10001:10001 /data
WORKDIR /app
COPY --from=build /source/target/release/hopon /usr/local/bin/hopon
COPY --from=build /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY templates ./templates
LABEL org.opencontainers.image.title="Hopon" \
      org.opencontainers.image.description="Newsletter signup with double opt-in" \
      org.opencontainers.image.source="https://github.com/rocco/hopon" \
      org.opencontainers.image.licenses="MIT"
ENV LISTEN_ADDR=0.0.0.0:8080
USER 10001:10001
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD ["/usr/local/bin/hopon", "healthcheck"]
ENTRYPOINT ["/usr/local/bin/hopon"]
