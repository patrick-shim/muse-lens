FROM node:24-trixie-slim AS node
FROM rust:1.90.0-slim-trixie AS app
RUN apt-get update && apt-get install -y --no-install-recommends pkg-config libheif-dev libdav1d-dev libde265-dev libaom-dev \
  clang libclang-dev libssl-dev ca-certificates g++ make git openssl procps postgresql-client xvfb xauth dbus \
  libnss3 libatk1.0-0t64 libatk-bridge2.0-0t64 libcups2t64 libdrm2 libxkbcommon0 libxcomposite1 libxdamage1 libxfixes3 \
  libxrandr2 libgbm1 libasound2t64 libpango-1.0-0 libcairo2 libgtk-3-0t64 fonts-noto-cjk curl && rm -rf /var/lib/apt/lists/*
COPY --from=node /usr/local/bin/node /usr/local/bin/node
COPY --from=node /usr/local/lib/node_modules /usr/local/lib/node_modules
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm && ln -s ../lib/node_modules/npm/bin/npx-cli.js /usr/local/bin/npx
COPY . /src
WORKDIR /src
RUN cd clients/desktop && npm ci && (npx install-electron || node node_modules/electron/install.js || true) && node scripts/build.mjs --platform mac
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/usr/local/cargo/git \
  (cd server && cargo build --locked -j 10 -p muselens-cli) && (cd clients/engine && cargo build --locked -j 10 --features soak) \
  && find server/target clients/engine/target -mindepth 2 -maxdepth 2 -type d \( -name deps -o -name build -o -name incremental -o -name .fingerprint \) -exec rm -rf {} +
RUN useradd -m -u 1000 soak && chown -R soak /src/tests
USER soak
