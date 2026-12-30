# syntax=docker/dockerfile:1.7@sha256:a57df69d0ea827fb7266491f2813635de6f17269be881f696fbfdf2d83dda33e
ARG RUST_IMAGE=rust:1.90.0-slim-trixie@sha256:7fa728f3678acf5980d5db70960cf8491aff9411976789086676bdf0c19db39e
# For the program that runs on the computer itself, outside every container. It asks for the C
# library of the Linux that it was made on or a newer one, so it is made on an older one. Raise
# both images together.
ARG HOST_RUST_IMAGE=rust:1.90.0-slim-bookworm@sha256:64232e656c058f4468e8d024e990acff04f0fd5a5c0a88a574dc37773d7325c9
ARG RUNTIME_IMAGE=debian:trixie-slim@sha256:f6b08b09a05725f9431502d3b5714f5c4576e82c1a84fa1debe0c24a7e0c3ec4
ARG CADDY_IMAGE=caddy:2.10.2-alpine@sha256:4c6e91c6ed0e2fa03efd5b44747b625fec79bc9cd06ac5235a779726618e530d

FROM ${RUST_IMAGE} AS rust-source
RUN apt-get update \
    && apt-get install --yes --no-install-recommends \
       pkg-config libheif-dev libdav1d-dev libde265-dev libaom-dev \
       clang libclang-dev libssl-dev ca-certificates \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /source
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates ./crates
COPY contracts ./contracts
COPY web/dist ./web/dist
COPY operations/sql ./operations/sql
COPY API.md LICENSE ./

FROM rust-source AS build
# The programs tell it, so that nobody has to guess what runs. See scripts/package-server.sh.
ARG MUSELENS_COMMIT=
# Few at once, for a computer that has other work.
ARG MUSELENS_BUILD_JOBS=2
# For ../scripts/try-server.sh only: what was compiled stays on that computer, and the next
# build compiles only what changed. Cargo goes by the times of the files, which say nothing when
# another checkout is sent, so every file with other content gets a
# new one. A release is always compiled from nothing.
ARG MUSELENS_TRIAL=
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/trial \
    if [ -n "${MUSELENS_TRIAL}" ]; then \
        find . -type f -print0 | xargs -0 sha256sum > /trial/sources.new; \
        touch -a /trial/sources; \
        { grep -vxFf /trial/sources /trial/sources.new || true; } | cut -c67- | xargs -r -d '\n' touch; \
        { grep -xFf /trial/sources.new /trial/sources || true; } > /trial/sources.same; \
        mv /trial/sources.same /trial/sources; \
        export CARGO_TARGET_DIR=/trial CARGO_INCREMENTAL=1 CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16; \
    fi; \
    RUSTFLAGS="-D warnings" cargo build --locked --release --jobs "${MUSELENS_BUILD_JOBS}" --workspace --exclude muselens-ops --bins \
       --features muselens-media/decoders \
    && if [ -n "${MUSELENS_TRIAL}" ]; then \
        mkdir -p target/release && find /trial/release -maxdepth 1 -type f -name 'muselens*' -executable -exec cp -t target/release {} + \
        && mv /trial/sources.new /trial/sources; \
    fi \
    && ./target/release/muselens-notices \
       --target "$(rustc -vV | sed -n 's/^host: //p')" \
       --features muselens-media/decoders \
       --cargo Cargo.toml=muselens-http --cargo Cargo.toml=muselens-media --cargo Cargo.toml=muselens-ops --cargo Cargo.toml=muselens-cli \
       --file CLIP=crates/core/src/captions/clip/LICENSE \
       --output /source/THIRD-PARTY-NOTICES.txt

FROM ${HOST_RUST_IMAGE} AS host-build
WORKDIR /source
COPY --from=rust-source /source ./
ARG MUSELENS_COMMIT=
ARG MUSELENS_BUILD_JOBS=2
ARG MUSELENS_TRIAL=
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    if [ -n "${MUSELENS_TRIAL}" ]; then export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16; fi; \
    RUSTFLAGS="-D warnings" cargo build --locked --release --jobs "${MUSELENS_BUILD_JOBS}" -p muselens-ops --bin muselens-ops

FROM scratch AS compact-operations
COPY --from=host-build /source/target/release/muselens-ops /muselens-ops

FROM ${RUNTIME_IMAGE} AS runtime
ARG APP_UID=1000
ARG APP_GID=1000
RUN apt-get update \
    && apt-get install --yes --no-install-recommends ca-certificates libssl3t64 \
    && rm -rf /var/lib/apt/lists/* /usr/share/gcc/python /usr/share/gdb/auto-load \
    && groupadd --gid "${APP_GID}" muselens \
    && useradd --uid "${APP_UID}" --gid muselens --no-create-home \
       --home-dir /nonexistent --shell /usr/sbin/nologin muselens \
    && mkdir -p /var/lib/muselens/staging /run/trust /archive \
    && chown "${APP_UID}:${APP_GID}" /var/lib/muselens/staging
ENV HOME=/nonexistent
USER ${APP_UID}:${APP_GID}
STOPSIGNAL SIGTERM

FROM runtime AS apis
COPY --from=build /source/target/release/muselens-core-apis /usr/local/bin/muselens-core-apis
EXPOSE 8000
HEALTHCHECK --interval=20s --timeout=5s --start-period=20s --retries=5 \
    CMD ["/usr/local/bin/muselens-core-apis", "--healthcheck"]
ENTRYPOINT ["/usr/local/bin/muselens-core-apis"]

FROM runtime AS profile-manager
COPY --from=build /source/target/release/muselens-profile-manager /usr/local/bin/muselens-profile-manager
EXPOSE 8000
HEALTHCHECK --interval=20s --timeout=5s --start-period=20s --retries=5 \
    CMD ["/usr/local/bin/muselens-profile-manager", "--healthcheck"]
ENTRYPOINT ["/usr/local/bin/muselens-profile-manager"]

FROM runtime AS worker
USER root
RUN apt-get update \
    && apt-get install --yes --no-install-recommends \
       libheif1 libheif-plugin-dav1d libheif-plugin-libde265 \
    && rm -rf /var/lib/apt/lists/* /usr/share/gcc/python /usr/share/gdb/auto-load
USER ${APP_UID}:${APP_GID}
COPY --from=build /source/target/release/muselens-core-worker /usr/local/bin/muselens-core-worker
COPY --from=build /source/target/release/muselens /usr/local/bin/muselens
COPY --from=build /source/THIRD-PARTY-NOTICES.txt /usr/local/share/doc/muselens/
HEALTHCHECK --interval=30s --timeout=10s --start-period=30s --retries=5 \
    CMD ["/usr/local/bin/muselens-core-worker", "--healthcheck"]
ENTRYPOINT ["/usr/local/bin/muselens-core-worker"]

FROM ${CADDY_IMAGE} AS gateway
ARG GATEWAY_UID=10002
ARG GATEWAY_GID=10002
RUN apk add --no-cache curl \
    && setcap -r /usr/bin/caddy \
    && addgroup -S -g "${GATEWAY_GID}" muselensgateway \
    && adduser -S -D -H -u "${GATEWAY_UID}" -G muselensgateway muselensgateway
COPY --chown=${GATEWAY_UID}:${GATEWAY_GID} Caddyfile /etc/caddy/Caddyfile
USER ${GATEWAY_UID}:${GATEWAY_GID}
EXPOSE 8080
STOPSIGNAL SIGTERM

# The single maintained deployment target; preceding runtime stages supply its assets. It runs as
# the account that installed the server, whatever its number is, so that one has to read everything.
FROM worker AS unified
USER root
RUN apt-get update && apt-get install --yes --no-install-recommends curl \
    && rm -rf /var/lib/apt/lists/*
COPY --from=apis /usr/local/bin/muselens-core-apis /usr/local/bin/
COPY --from=profile-manager /usr/local/bin/muselens-profile-manager /usr/local/bin/
COPY --from=gateway /usr/bin/caddy /usr/local/bin/caddy
COPY --from=gateway /etc/caddy/Caddyfile /etc/caddy/Caddyfile
RUN sed -i 's/reverse_proxy apis:8000/reverse_proxy 127.0.0.1:8000/g; s/reverse_proxy profile-manager:8000/reverse_proxy 127.0.0.1:8001/g' /etc/caddy/Caddyfile \
    && chmod 0444 /etc/caddy/Caddyfile
COPY --chmod=0555 scripts/unified-runtime.sh /usr/local/bin/muselens-backend
ENV XDG_CONFIG_HOME=/tmp/config XDG_DATA_HOME=/tmp/data
# The server tells its commands here what it speaks.
ENV MUSELENS_LANGUAGE_FILE=/tmp/muselens-language
USER ${APP_UID}:${APP_GID}
# The container gets the real addresses when it starts.
RUN MUSELENS_SITE_HOST=home.invalid MUSELENS_ADMIN_FQDN=outside.invalid MUSELENS_TRUSTED_EDGE_ADDRESS=192.0.2.1 \
    caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=30s --start-period=60s --retries=3 \
    CMD ["/usr/local/bin/muselens-backend", "--healthcheck"]
ARG MUSELENS_VERSION=
ARG MUSELENS_BUILD=
ARG MUSELENS_COMMIT=
# After everything that takes long, as it is another one every time.
ARG MUSELENS_MADE=
ENV MUSELENS_MADE="${MUSELENS_MADE}"
ENV MUSELENS_VERSION=${MUSELENS_VERSION}
LABEL org.opencontainers.image.version="${MUSELENS_VERSION}" \
      org.opencontainers.image.revision="${MUSELENS_COMMIT}" \
      muselens.build="${MUSELENS_BUILD}"
ENTRYPOINT ["/usr/local/bin/muselens-backend"]
