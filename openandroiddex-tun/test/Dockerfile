# The container the engine's test runs in (engine-on-linux.sh): a Linux with
# Rust to build the crate, and the tools the test looks through (curl, dig,
# ip, python for the stand-ins).
FROM ubuntu:24.04
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl build-essential iproute2 dnsutils python3 procps \
 && rm -rf /var/lib/apt/lists/*
RUN curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable
ENV PATH=/root/.cargo/bin:$PATH CARGO_TARGET_DIR=/target
WORKDIR /src
