FROM rust:1.93-slim-trixie AS build
RUN --mount=type=bind,target=/app \
    --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/target \
    cd /app && cargo build --release --locked --target-dir /target \
    && install -D -m 755 /target/release/pocketkit /out/pocketkit

FROM debian:trixie-slim
RUN mkdir /data && chown 10001:10001 /data && chmod 700 /data
COPY --from=build /out/pocketkit /usr/local/bin/pocketkit
USER 10001:10001
EXPOSE 8080
VOLUME ["/data"]
ENTRYPOINT ["/usr/local/bin/pocketkit"]
