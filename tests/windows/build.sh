#!/usr/bin/env bash
# Build two minimal Windows DLLs without a CRT, SDK or camera.
set -eu
mkdir -p target/loader-fixtures
cd target/loader-fixtures
for name in dependency shim; do
    clang --target=x86_64-pc-windows-msvc -c "../../tests/windows/$name.c" -o "$name.obj"
done
lld-link -dll -noentry -out:pylon_fixture_runtime.dll -implib:runtime.lib dependency.obj
lld-link -dll -noentry -out:pylon-cabi-2.dll shim.obj runtime.lib
