#!/bin/sh
# Cross-compiles pylon-cabi-ABI.dll, where ABI is the ABI version, for windows-x86_64 on Linux, using clang in its
# MSVC-compatible mode. Used by Dockerfile.windows; see there for the inputs.
#
# usage: build-windows-cross.sh PYLON_DEV XWIN OUT_DIR
#
#   PYLON_DEV  the "Development" directory of a pylon installation for Windows
#   XWIN       Microsoft's CRT and Windows SDK, as laid out by
#              `cargo xwin cache xwin` in the "xwin" directory of its cache
#   OUT_DIR    the directory to write the file to
#
# Environment: SOURCE_ID (the source revision recorded in the shim),
# WINDOWS_SDK_VERSION (the version of the Windows SDK in XWIN, also recorded
# in the shim), CLANG_CL and LLD_LINK (the commands to use, which may include
# arguments).
set -eu

PYLON_DEV="$1"
XWIN="$2"
OUT_DIR="$3"
HERE="$(dirname "$0")"
SOURCE_ID="${SOURCE_ID:-unknown}"
WINDOWS_SDK_VERSION="${WINDOWS_SDK_VERSION:-}"
CLANG_CL="${CLANG_CL:-clang-cl}"
LLD_LINK="${LLD_LINK:-lld-link}"

# The ABI version is part of the file name, so that shims of several ABI versions
# can be installed side by side. The crate looks for this name by default. The
# version is read from the header so that the two cannot drift apart.
ABI="$(sed -n 's/^#define PYLON_CABI_VERSION *//p' "$HERE/include/libpylon-cabi.h")"
test -n "$ABI"
mkdir -p "$OUT_DIR"
OUT="$OUT_DIR/pylon-cabi-$ABI.dll"

OBJ="$(mktemp -d)/libpylon-cabi.obj"

# The headers of the Windows SDK do not say which version it is.
SDK_DEFINE=""
if [ -n "$WINDOWS_SDK_VERSION" ]; then
    SDK_DEFINE="/DPYLON_CABI_WINDOWS_SDK=\"$WINDOWS_SDK_VERSION\""
fi

# /imsvc: a directory of system headers, in which warnings are not reported.
# /WX: a warning is an error. One was a function of the shim that had become one
# with a function of the C runtime.
# /MD: pylon is built against the DLL version of Microsoft's C++ runtime, and
# the shim passes C++ objects to it, so the shim has to use the same one.
$CLANG_CL --target=x86_64-pc-windows-msvc \
    /nologo /c /std:c++14 /EHsc /MD /O2 /W3 /WX \
    /D_CRT_SECURE_NO_WARNINGS /D_CRT_NONSTDC_NO_WARNINGS \
    "/DPYLON_CABI_SOURCE_ID=\"$SOURCE_ID\"" \
    $SDK_DEFINE \
    /imsvc "$XWIN/crt/include" \
    /imsvc "$XWIN/sdk/include/ucrt" \
    /imsvc "$XWIN/sdk/include/um" \
    /imsvc "$XWIN/sdk/include/shared" \
    /imsvc "$PYLON_DEV/include" \
    /I "$HERE/include" \
    "/Fo$OBJ" \
    "$HERE/src/libpylon-cabi.cc"

# /Brepro: a DLL normally records the time it was linked. This replaces the
# timestamp with a hash of the contents, so that equal inputs give equal files.
$LLD_LINK /nologo /dll /noimplib /Brepro /opt:ref /opt:icf \
    "/out:$OUT" \
    "/libpath:$XWIN/crt/lib/x86_64" \
    "/libpath:$XWIN/sdk/lib/um/x86_64" \
    "/libpath:$XWIN/sdk/lib/ucrt/x86_64" \
    "/libpath:$PYLON_DEV/lib/x64" \
    "$OBJ"
