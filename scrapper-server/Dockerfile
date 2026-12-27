# syntax=docker/dockerfile:1.7@sha256:a57df69d0ea827fb7266491f2813635de6f17269be881f696fbfdf2d83dda33e
ARG RUST_IMAGE=rust:1.90.0-slim-trixie@sha256:7fa728f3678acf5980d5db70960cf8491aff9411976789086676bdf0c19db39e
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

FROM rust-source AS qualification
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    cargo fmt --all -- --check \
    && cargo test --locked -p scrapper-core --lib \
    && cargo test --locked -p scrapper-postgres --lib --bins \
    && cargo test --locked -p scrapper-media --features decoders --lib --bins --test storage_contracts \
    && cargo test --locked -p scrapper-http --lib --bins \
    && cargo test --locked -p scrapper-ops --lib \
    && cargo test --locked -p scrapper-logs -p scrapper-cli \
    && cargo clippy --locked --workspace --all-targets --all-features -- -D warnings \
    && RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --all-features --no-deps --document-private-items

FROM rust-source AS build
# The programs tell it, so that nobody has to guess what runs. See scripts/package-server.sh.
ARG SCRAPPER_COMMIT=
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    RUSTFLAGS="-D warnings" cargo build --locked --release --jobs 2 --workspace --bins \
       --features scrapper-media/decoders,scrapper-ops/library-sync \
    && ./target/release/scrapper-notices \
       --target "$(rustc -vV | sed -n 's/^host: //p')" \
       --features scrapper-media/decoders,scrapper-ops/library-sync \
       --cargo Cargo.toml=scrapper-http --cargo Cargo.toml=scrapper-media --cargo Cargo.toml=scrapper-ops --cargo Cargo.toml=scrapper-cli \
       --file CLIP=crates/core/src/clip/LICENSE \
       --output /source/THIRD-PARTY-NOTICES.txt

FROM scratch AS compact-operations
COPY --from=build /source/target/release/scrapper-ops /scrapper-ops
COPY --from=build /source/target/release/scrapper-caption-source /scrapper-caption-source

FROM ${RUNTIME_IMAGE} AS runtime
ARG APP_UID=1000
ARG APP_GID=1000
RUN apt-get update \
    && apt-get install --yes --no-install-recommends ca-certificates libssl3t64 \
    && rm -rf /var/lib/apt/lists/* /usr/share/gcc/python /usr/share/gdb/auto-load \
    && groupadd --gid "${APP_GID}" scrapper \
    && useradd --uid "${APP_UID}" --gid scrapper --no-create-home \
       --home-dir /nonexistent --shell /usr/sbin/nologin scrapper \
    && mkdir -p /var/lib/scrapper/staging /run/trust /archive \
    && chown "${APP_UID}:${APP_GID}" /var/lib/scrapper/staging
ENV HOME=/nonexistent
USER ${APP_UID}:${APP_GID}
STOPSIGNAL SIGTERM

FROM runtime AS apis
COPY --from=build /source/target/release/scrapper-core-apis /usr/local/bin/scrapper-core-apis
EXPOSE 8000
HEALTHCHECK --interval=20s --timeout=5s --start-period=20s --retries=5 \
    CMD ["/usr/local/bin/scrapper-core-apis", "--healthcheck"]
ENTRYPOINT ["/usr/local/bin/scrapper-core-apis"]

FROM runtime AS profile-manager
COPY --from=build /source/target/release/scrapper-profile-manager /usr/local/bin/scrapper-profile-manager
EXPOSE 8000
HEALTHCHECK --interval=20s --timeout=5s --start-period=20s --retries=5 \
    CMD ["/usr/local/bin/scrapper-profile-manager", "--healthcheck"]
ENTRYPOINT ["/usr/local/bin/scrapper-profile-manager"]

FROM runtime AS worker
USER root
RUN apt-get update \
    && apt-get install --yes --no-install-recommends \
       libheif1 libheif-plugin-dav1d libheif-plugin-libde265 \
    && rm -rf /var/lib/apt/lists/* /usr/share/gcc/python /usr/share/gdb/auto-load
USER ${APP_UID}:${APP_GID}
COPY --from=build /source/target/release/scrapper-core-worker /usr/local/bin/scrapper-core-worker
COPY --from=build /source/target/release/scrapper-sync-library /usr/local/bin/scrapper-sync-library
COPY --from=build /source/target/release/muselens /usr/local/bin/muselens
COPY --from=build /source/THIRD-PARTY-NOTICES.txt /usr/local/share/doc/muselens/
HEALTHCHECK --interval=30s --timeout=10s --start-period=30s --retries=5 \
    CMD ["/usr/local/bin/scrapper-core-worker", "--healthcheck"]
ENTRYPOINT ["/usr/local/bin/scrapper-core-worker"]

FROM ${CADDY_IMAGE} AS gateway
ARG GATEWAY_UID=10002
ARG GATEWAY_GID=10002
RUN apk add --no-cache curl \
    && setcap -r /usr/bin/caddy \
    && addgroup -S -g "${GATEWAY_GID}" scrappergateway \
    && adduser -S -D -H -u "${GATEWAY_UID}" -G scrappergateway scrappergateway
COPY --chown=${GATEWAY_UID}:${GATEWAY_GID} Caddyfile /etc/caddy/Caddyfile
USER ${GATEWAY_UID}:${GATEWAY_GID}
EXPOSE 8080
STOPSIGNAL SIGTERM

# The single maintained deployment target; preceding runtime stages supply its assets.
FROM worker AS unified
USER root
RUN apt-get update && apt-get install --yes --no-install-recommends curl \
    && rm -rf /var/lib/apt/lists/*
COPY --from=apis /usr/local/bin/scrapper-core-apis /usr/local/bin/
COPY --from=profile-manager /usr/local/bin/scrapper-profile-manager /usr/local/bin/
COPY --from=gateway /usr/bin/caddy /usr/local/bin/caddy
COPY --from=gateway /etc/caddy/Caddyfile /etc/caddy/Caddyfile
RUN sed -i 's/reverse_proxy apis:8000/reverse_proxy 127.0.0.1:8000/g; s/reverse_proxy profile-manager:8000/reverse_proxy 127.0.0.1:8001/g' /etc/caddy/Caddyfile \
    && chown ${APP_UID}:${APP_GID} /etc/caddy/Caddyfile \
    && chmod 0400 /etc/caddy/Caddyfile
COPY --chmod=0555 scripts/unified-runtime.sh /usr/local/bin/scrapper-backend
ENV XDG_CONFIG_HOME=/tmp/config XDG_DATA_HOME=/tmp/data
USER ${APP_UID}:${APP_GID}
# The container gets the real addresses when it starts.
RUN SCRAPPER_SITE_HOST=home.invalid SCRAPPER_ADMIN_FQDN=outside.invalid SCRAPPER_TRUSTED_EDGE_ADDRESS=192.0.2.1 \
    caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=30s --start-period=60s --retries=3 \
    CMD ["/usr/local/bin/scrapper-backend", "--healthcheck"]
ARG SCRAPPER_VERSION=
ARG SCRAPPER_BUILD=
ARG SCRAPPER_COMMIT=
LABEL org.opencontainers.image.version="${SCRAPPER_VERSION}" \
      org.opencontainers.image.revision="${SCRAPPER_COMMIT}" \
      muselens.build="${SCRAPPER_BUILD}"
ENTRYPOINT ["/usr/local/bin/scrapper-backend"]
