# The image is the compiler, not the deployment.  The instance that runs
# is a native process under systemd: the build stage below is turned into
# a binary, that binary is installed at /opt/sfm-rs/sfm-rs, and systemd
# starts it.  See docs/deployment.md.
#
# The runtime stage is still here for the container fallback -- the
# container that used to run this service, kept as a way back.
#
# The build base and the runtime base must agree on glibc.  A binary linked
# against a newer libc than the runtime image provides dies at startup with
# "version `GLIBC_2.39' not found", and it is not obvious from the Dockerfile
# which of the two moved.  DEBIAN_VERSION pins both to the same release, and
# the runtime stage below re-checks the finished binary against the libc it
# actually ships with.
#
# This ARG has to sit before the first FROM, otherwise it is scoped to the
# stage that follows it and the FROM lines below see an empty value.
ARG DEBIAN_VERSION=bookworm

# Build the React app first, then embed its dist/ into the Rust binary.
FROM node:20-alpine AS web
WORKDIR /web
COPY frontend/package.json frontend/package-lock.json ./
# The downloaded packages live in a cache mount, so they survive the layer
# that holds the sources. Without it, touching a line of frontend sends
# the whole dependency tree back to the registry.
RUN --mount=type=cache,target=/root/.npm npm ci
COPY frontend/ ./
RUN npm run build

FROM rust:1.92-${DEBIAN_VERSION} AS build
WORKDIR /app
COPY Cargo.toml Cargo.lock build.rs ./
COPY src ./src
# The skill package is compiled into the binary, so the folder has to
# be here at build time -- rust-embed reads it, it does not read it
# at runtime.
COPY connect ./connect
COPY --from=web /web/dist ./frontend/dist
# Two cache mounts, and they are the reason a rebuild is quick. The layer
# that holds the sources changes whenever anything is edited, and a cache
# mount is not part of that layer: the crates that were downloaded and the
# objects that were compiled stay where they are.
#
# The finished binary is copied out of the mounted target directory,
# because what leaves this stage has to be in the stage itself -- the
# mount is not.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/app/target \
    cargo build --release && \
    cp target/release/sfm-rs /app/sfm-rs
# Record the newest glibc symbol this binary actually asks for.
RUN set -eu; \
    syms="$(objdump -T target/release/sfm-rs | grep -o 'GLIBC_[0-9.]*' | sort -u -V | tail -1)"; \
    if [ -z "$syms" ]; then \
        echo "no dynamic glibc symbols found, nothing to check" >&2; \
        printf '0.0\n' > /build-glibc.txt; \
    else \
        printf '%s\n' "${syms#GLIBC_}" > /build-glibc.txt; \
    fi; \
    echo "the binary needs glibc ${syms:-none}"

FROM debian:${DEBIAN_VERSION}-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates poppler-utils curl bubblewrap \
    && rm -rf /var/lib/apt/lists/*

# Refuse to ship a binary that needs a newer glibc than this image provides.
COPY --from=build /build-glibc.txt /tmp/build-glibc.txt
RUN set -eu; \
    need="$(cat /tmp/build-glibc.txt)"; \
    have="$(ldd --version | head -1 | grep -oE '[0-9]+\.[0-9]+$')"; \
    if [ "$(printf '%s\n%s\n' "$need" "$have" | sort -V | head -1)" != "$need" ]; then \
        echo "glibc mismatch: the binary needs GLIBC_${need} but this image only provides ${have}" >&2; \
        exit 1; \
    fi; \
    echo "glibc ok: the binary needs ${need}, this image provides ${have}"; \
    rm -f /tmp/build-glibc.txt

WORKDIR /app
COPY --from=build /app/sfm-rs /usr/local/bin/sfm-rs

ENV STORAGE_PATH=/data \
    SFM_BIND=0.0.0.0:8080 \
    RUST_LOG=info

VOLUME ["/data"]
EXPOSE 8080

HEALTHCHECK --interval=60s --timeout=5s --start-period=10s \
    CMD curl -fsS http://127.0.0.1:8080/api/health/live || exit 1

CMD ["sfm-rs"]
