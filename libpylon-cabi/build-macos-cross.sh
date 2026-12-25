#!/bin/sh
# Cross-compiles a universal libpylon-cabi.ABI.dylib, where ABI is the ABI
# version, for macOS (aarch64 and x86_64) on Linux with clang and lld. Used by Dockerfile.macos; see there for
# the inputs.
#
# usage: build-macos-cross.sh PYLON_FW MACOS_SDK OUT_DIR
#
#   PYLON_FW   pylon.framework, as installed in /Library/Frameworks on macOS
#   MACOS_SDK  a macOS SDK (MacOSX.sdk)
#   OUT_DIR    the directory to write the file to
#
# Environment: SOURCE_ID (the source revision recorded in the shim), CLANGXX
# (the compiler to use; it must be able to find lld), LLVM_LIPO (the tool that
# joins the two architectures), MACOS_MIN (the oldest macOS to support).
set -eu

PYLON_FW="$1"
MACOS_SDK="$2"
OUT_DIR="$3"
HERE="$(dirname "$0")"
SOURCE_ID="${SOURCE_ID:-unknown}"
CLANGXX="${CLANGXX:-clang++}"
LLVM_LIPO="${LLVM_LIPO:-llvm-lipo}"
# pylon 26.11 for macOS itself supports macOS 12.0 and later, on both
# architectures.
MACOS_MIN="${MACOS_MIN:-12.0}"

# The ABI version is part of the file name, which is also the install name, so
# that shims of several ABI versions can be installed side by side. The crate
# looks for this name by default. The version is read from the header so that the
# two cannot drift apart.
ABI="$(sed -n 's/^#define PYLON_CABI_VERSION *//p' "$HERE/include/libpylon-cabi.h")"
test -n "$ABI"
mkdir -p "$OUT_DIR"
NAME="libpylon-cabi.$ABI.dylib"

# These flags follow the Darwin branch of the Makefile.
#
# -iframework: the directory that holds pylon.framework, so that
# `#include "pylon/Foo.h"` finds pylon.framework/Headers/Foo.h. Like -isystem,
# it marks the headers as system headers, in which warnings are not reported.
#
# -rpath: pylon's libraries have install names that start with
# @rpath/pylon.framework/, so the rpath is the directory that holds the
# framework where it is installed on the user's Mac.
#
# On arm64, macOS only loads signed code. lld adds an ad hoc signature, which
# needs no identity and depends only on the contents of the file.
#
# pylon.framework and the macOS SDK both cover arm64 and x86_64. The shim is
# built once for each and the two are then joined into one universal file,
# from which macOS loads the part that matches the running program.
#
# Each part is written under the name of the final file, because lld records
# the file name in the signature.
TMP="$(mktemp -d)"
for ARCH in arm64 x86_64; do
mkdir "$TMP/$ARCH"
"$CLANGXX" --target="$ARCH-apple-macos$MACOS_MIN" \
    -isysroot "$MACOS_SDK" \
    -std=c++14 -fPIC -O2 -Wall -Wextra -Werror -fvisibility=hidden \
    "-DPYLON_CABI_SOURCE_ID=\"$SOURCE_ID\"" \
    -iframework "$PYLON_FW/.." \
    -isystem "$PYLON_FW/Headers/GenICam" \
    -I"$HERE/include" \
    -dynamiclib \
    -fuse-ld=lld \
    -install_name "@rpath/$NAME" \
    -L"$PYLON_FW/Libraries" \
    -Wl,-rpath,/Library/Frameworks/pylon.framework/.. \
    -lpylonbase \
    -lpylonutility \
    -lGCBase_gcc_v3_5_Basler_pylon_v1 \
    -lGenApi_gcc_v3_5_Basler_pylon_v1 \
    -o "$TMP/$ARCH/$NAME" \
    "$HERE/src/libpylon-cabi.cc"
done

"$LLVM_LIPO" -create "$TMP/arm64/$NAME" "$TMP/x86_64/$NAME" -output "$OUT_DIR/$NAME"
