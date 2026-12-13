#!/bin/sh
# Cross-compiles libpylon-cabi.dylib for macos-aarch64 on Linux with clang and
# lld. Used by Dockerfile.macos; see there for the inputs.
#
# usage: build-macos-cross.sh PYLON_FW MACOS_SDK OUT_DYLIB
#
#   PYLON_FW   pylon.framework, as installed in /Library/Frameworks on macOS
#   MACOS_SDK  a macOS SDK (MacOSX.sdk)
#   OUT_DYLIB  the file to write
#
# Environment: SOURCE_ID (the source revision recorded in the shim), CLANGXX
# (the compiler to use; it must be able to find lld), MACOS_MIN (the oldest
# macOS to support).
set -eu

PYLON_FW="$1"
MACOS_SDK="$2"
OUT="$3"
HERE="$(dirname "$0")"
SOURCE_ID="${SOURCE_ID:-unknown}"
CLANGXX="${CLANGXX:-clang++}"
# pylon 7.3 for macOS itself supports macOS 11.0 and later.
MACOS_MIN="${MACOS_MIN:-11.0}"

# The ABI version is the major version in the install name. It is read from
# the header so that the two cannot drift apart.
ABI="$(sed -n 's/^#define PYLON_CABI_VERSION *//p' "$HERE/include/libpylon-cabi.h")"
test -n "$ABI"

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
"$CLANGXX" --target="arm64-apple-macos$MACOS_MIN" \
    -isysroot "$MACOS_SDK" \
    -std=c++14 -fPIC -O2 -Wall \
    "-DPYLON_CABI_SOURCE_ID=\"$SOURCE_ID\"" \
    -iframework "$PYLON_FW/.." \
    -isystem "$PYLON_FW/Headers/GenICam" \
    -I"$HERE/include" \
    -dynamiclib \
    -fuse-ld=lld \
    -install_name "@rpath/libpylon-cabi.$ABI.dylib" \
    -L"$PYLON_FW/Libraries" \
    -Wl,-rpath,/Library/Frameworks/pylon.framework/.. \
    -lpylonbase \
    -lpylonutility \
    -lGCBase_gcc_v3_1_Basler_pylon \
    -lGenApi_gcc_v3_1_Basler_pylon \
    -o "$OUT" \
    "$HERE/src/libpylon-cabi.cc"
