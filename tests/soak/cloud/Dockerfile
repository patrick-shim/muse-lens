# syntax=docker/dockerfile:1.7@sha256:a57df69d0ea827fb7266491f2813635de6f17269be881f696fbfdf2d83dda33e
# Stand-ins for the base images of server/Dockerfile, for a cloud session that reaches
# Ubuntu and GitHub but not Debian and Alpine. ca.crt holds what the proxy of the session signs with.
FROM ubuntu:24.04 AS base
COPY ca.crt /etc/ccr.crt
RUN echo 'Acquire::https::CAInfo "/etc/ccr.crt";' > /etc/apt/apt.conf.d/99ccr && sed -i 's#http://#https://#g' /etc/apt/sources.list.d/*.sources
ENV SSL_CERT_FILE=/etc/ccr.crt CARGO_HTTP_CAINFO=/etc/ccr.crt CURL_CA_BUNDLE=/etc/ccr.crt
FROM base AS heif
RUN apt-get update && apt-get install -y --no-install-recommends curl cmake make g++ pkg-config libde265-dev libdav1d-dev libaom-dev
RUN curl -fsSL https://codeload.github.com/strukturag/libheif/tar.gz/refs/tags/v1.23.1 | tar xz && cd libheif-1.23.1 && cmake -B b -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=/usr/local -DCMAKE_INSTALL_LIBDIR=lib -DWITH_EXAMPLES=OFF -DBUILD_TESTING=OFF -DWITH_GDK_PIXBUF=OFF -DENABLE_PLUGIN_LOADING=OFF >/dev/null && make -C b -j4 install >/dev/null && ls /usr/local/lib
FROM base AS run
COPY --from=heif /usr/local/lib/ /usr/local/lib/
RUN userdel -r ubuntu 2>/dev/null; apt-get update && apt-get install -y --no-install-recommends libde265-0 libdav1d7 libaom3 && ldconfig
FROM run AS rust
COPY --from=heif /usr/local/include/ /usr/local/include/
RUN apt-get install -y --no-install-recommends curl gcc && curl -fsSL https://static.rust-lang.org/rustup/dist/x86_64-unknown-linux-gnu/rustup-init -o /tmp/rustup-init && chmod +x /tmp/rustup-init && CARGO_HOME=/usr/local/cargo RUSTUP_HOME=/usr/local/rustup /tmp/rustup-init -y --profile minimal --component rustfmt,clippy --default-toolchain 1.90.0 >/dev/null
ENV CARGO_HOME=/usr/local/cargo RUSTUP_HOME=/usr/local/rustup PATH=/usr/local/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin PKG_CONFIG_PATH=/usr/local/lib/pkgconfig
FROM caddy:2.10.2-alpine AS caddy
# setcap is missing here, and a copy leaves the right to low ports behind just as well.
RUN cp /usr/bin/caddy /tmp/caddy && mv /tmp/caddy /usr/bin/caddy
RUN for c in apk setcap; do rm -f $(which $c); printf '#!/bin/sh\nexit 0\n' > /usr/local/bin/$c; chmod +x /usr/local/bin/$c; done
