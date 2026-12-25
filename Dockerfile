# syntax=docker/dockerfile:1.7
ARG RUST_IMAGE=rust:1.100.1-bookworm@sha256:ee8a3230f0354f37138a93947f3e75893448215e160623e125340aa2da114b1d
ARG FFMPEG_IMAGE=mwader/static-ffmpeg:9.1-1@sha256:52d9dd0ea1d6521e6205634f27bb187860b1c5a4bb8f7f1279aded27184ae138
ARG BUSYBOX_IMAGE=busybox:1.38.0-musl@sha256:d08c8fa1bd2ff48a2e28bab531d5076edf66eed42730a526557206210ebe529c
ARG RUNTIME_IMAGE=gcr.io/distroless/cc-debian12:nonroot@sha256:9dac0a79194e45a7da0158a9c6da57b217585af0786db3845d1f0ec1a0dd182f

FROM ${FFMPEG_IMAGE} AS media-tools
FROM ${BUSYBOX_IMAGE} AS busybox

FROM ${RUST_IMAGE} AS builder
WORKDIR /build

COPY Cargo.toml Cargo.lock rust-toolchain.toml README.md CHANGELOG.md CONTRIBUTING.md SECURITY.md LICENSE ./
COPY migrations ./migrations
COPY src ./src
COPY templates ./templates
COPY web ./web
COPY openapi.yaml ./openapi.yaml

RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/build/target,sharing=locked \
    cargo build --release --locked \
    && cp /build/target/release/gulfstream /tmp/gulfstream \
    && mkdir -p /tmp/runtime-data/storage /tmp/runtime-data/tmp

FROM ${RUNTIME_IMAGE} AS runtime
ARG GULFSTREAM_UID=10001
ARG GULFSTREAM_GID=10001

WORKDIR /app
COPY --from=builder /tmp/gulfstream /usr/local/bin/gulfstream
COPY --from=media-tools /ffmpeg /usr/bin/ffmpeg
COPY --from=media-tools /ffprobe /usr/bin/ffprobe
COPY --from=busybox /bin/busybox /usr/local/bin/busybox
COPY config/gulfstream.example.toml /etc/gulfstream/gulfstream.toml
COPY THIRD_PARTY_NOTICES.md /usr/share/doc/gulfstream/THIRD_PARTY_NOTICES.md
COPY templates ./templates
COPY web ./web
COPY --from=builder --chown=${GULFSTREAM_UID}:${GULFSTREAM_GID} /tmp/runtime-data /app/data

USER ${GULFSTREAM_UID}:${GULFSTREAM_GID}
ENV GULFSTREAM_CONFIG=/etc/gulfstream/gulfstream.toml \
    GULFSTREAM_HEALTHCHECK_URL=http://127.0.0.1:8080/health/ready
EXPOSE 8080
VOLUME ["/app/data"]
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
    CMD ["/usr/local/bin/busybox", "sh", "-c", "/usr/local/bin/busybox wget --spider -q \"${GULFSTREAM_HEALTHCHECK_URL}\""]
ENTRYPOINT ["/usr/local/bin/gulfstream"]
