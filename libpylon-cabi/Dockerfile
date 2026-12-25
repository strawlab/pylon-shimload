# syntax=docker/dockerfile:1.7
#
# Reproducible build of libpylon-cabi.so.2 for linux-x86_64 and linux-aarch64.
# The number is the ABI version.
#
# The Basler pylon SDK is unpacked from a pinned .tar.gz.
#
# Build (run from the repo root):
#   docker buildx build \
#       --platform linux/amd64 \
#       --build-arg SOURCE_ID="$(git describe --always --dirty --abbrev=12 --exclude '*')" \
#       --file libpylon-cabi/Dockerfile \
#       --output type=local,dest=libpylon-cabi/out \
#       .
#
# For aarch64, use `--platform linux/arm64`. A platform other than that of the
# computer needs QEMU user emulation (the Debian package qemu-user-binfmt).
# Always give the platform: without it, podman takes the base image that was
# used last, which can be the one for the other platform.
#
# Result: libpylon-cabi/out/libpylon-cabi.so.2 and, beside it,
# PYLON-SHIM-NOTICE.txt. Publish the two together.
#
# Reproducibility: same Dockerfile + same platform + same Debian base tag +
# same SOURCE_ID => same file.

# This is bookworm-20250908-slim
FROM debian@sha256:df52e55e3361a81ac1bead266f3373ee55d29aa50cf0975d440c2be3483d8ed3 AS builder

# This is an internal URL and not generally accessible. We pin to a specific
# version for reproducibility. The archives contain the pylon SDK and can be
# downloaded from Basler's website.
ARG PYLON_BASE_URL=https://internal-static.strawlab.org/software/pylon

ENV DEBIAN_FRONTEND=noninteractive

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
           build-essential \
           ca-certificates \
           curl \
    && rm -rf /var/lib/apt/lists/*

# Download + verify pylon, then unpack the headers and the libraries. The
# directories below lib/ belong to the pylon Viewer and other parts that the
# shim does not use.
ARG TARGETARCH
RUN case "${TARGETARCH}" in \
        amd64) \
            FILE=pylon_linux-x86_64_26112.tar.gz; \
            SHA256=7a4540988b3fa021d456fe5473926d48cdb36b87cabe5afa3966256105b6535e ;; \
        arm64) \
            FILE=pylon_linux-aarch64_26112.tar.gz; \
            SHA256=7bcbeae77450f8bad859d64708c0eed6d2c0fd7cd009881be66ad9884455c119 ;; \
        *) echo "no pylon for '${TARGETARCH}'" >&2; exit 1 ;; \
    esac \
    && curl --show-error --fail --silent "${PYLON_BASE_URL}/${FILE}" -o /tmp/pylon.tar.gz \
    && echo "${SHA256}  /tmp/pylon.tar.gz" | sha256sum -c - \
    && mkdir /opt/pylon \
    && tar -xzf /tmp/pylon.tar.gz -C /opt/pylon --no-same-owner \
           --exclude='lib/*/*' include lib \
    && rm /tmp/pylon.tar.gz \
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
RUN make PYLON_ROOT=/opt/pylon WERROR=-Werror SOURCE_ID="${SOURCE_ID}" \
    && ldd libpylon-cabi.so.*

# Export stage: emits only the library and the notice that has to travel with it,
# so `docker buildx build --output` writes them to the host without docker cp
# or a running container.
FROM scratch AS export
COPY --from=builder /work/libpylon-cabi.so.* /
COPY libpylon-cabi/PYLON-SHIM-NOTICE.txt /
