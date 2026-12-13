# syntax=docker/dockerfile:1.7
#
# Reproducible build of libpylon-cabi.so for linux-x86_64.
#
# The Basler pylon SDK is installed from a pinned .deb.
#
# Build (run from the repo root):
#   docker buildx build \
#       --build-arg SOURCE_ID="$(git describe --always --dirty --abbrev=12 --exclude '*')" \
#       --file libpylon-cabi/Dockerfile \
#       --output type=local,dest=libpylon-cabi/out \
#       .
#
# Result: libpylon-cabi/out/libpylon-cabi.so and, beside it,
# PYLON-SHIM-NOTICE.txt. Publish the two together.
#
# Reproducibility: same Dockerfile + same PYLON_DEB_URL/SHA256 + same Debian
# base tag + same SOURCE_ID => same .so.

# This is bookworm-20250908-slim
FROM debian@sha256:df52e55e3361a81ac1bead266f3373ee55d29aa50cf0975d440c2be3483d8ed3 AS builder

# This is an internal URL and not generally accessible. We pin to a specific
# version for reproducibility. The .deb contains the pylon SDK and can be
# downloaded from Basler's website.
ARG PYLON_DEB_URL=https://internal-static.strawlab.org/software/pylon/pylon_7.3.0.27189-deb0_amd64.deb
ARG PYLON_DEB_SHA256=145d69f0eb081410317a510c0033bd25037e6d2fb51d6caacee560908ab74816

ENV DEBIAN_FRONTEND=noninteractive

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
           build-essential \
           ca-certificates \
           curl \
    && rm -rf /var/lib/apt/lists/*

# Download + verify + install the pylon .deb.
RUN curl --show-error --fail --silent "${PYLON_DEB_URL}" -o /tmp/pylon.deb \
    && echo "${PYLON_DEB_SHA256}  /tmp/pylon.deb" | sha256sum -c - \
    && apt-get update \
    && apt-get install -y --no-install-recommends /tmp/pylon.deb \
    && rm /tmp/pylon.deb \
    && rm -rf /var/lib/apt/lists/* \
    && test -f /opt/pylon/lib/libpylonbase.so \
    && test -d /opt/pylon/include/pylon

# Stage shim sources.
COPY libpylon-cabi/include/libpylon-cabi.h /work/include/libpylon-cabi.h
COPY libpylon-cabi/src/libpylon-cabi.cc /work/src/libpylon-cabi.cc
COPY libpylon-cabi/Makefile /work/Makefile

# The source revision recorded in the shim. There is no repository inside the
# build, so it is passed in.
ARG SOURCE_ID=unknown

WORKDIR /work
RUN make PYLON_ROOT=/opt/pylon SOURCE_ID="${SOURCE_ID}" \
    && test -f libpylon-cabi.so \
    && ldd libpylon-cabi.so

# Export stage: emits only the .so and the notice that has to travel with it,
# so `docker buildx build --output` writes them to the host without docker cp
# or a running container.
FROM scratch AS export
COPY --from=builder /work/libpylon-cabi.so /
COPY libpylon-cabi/PYLON-SHIM-NOTICE.txt /
