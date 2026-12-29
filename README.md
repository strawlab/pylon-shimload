# pylon-shimload

[![Crates.io](https://img.shields.io/crates/v/pylon-shimload.svg)](https://crates.io/crates/pylon-shimload)
[![Documentation](https://docs.rs/pylon-shimload/badge.svg)](https://docs.rs/pylon-shimload/)
[![Crate License](https://img.shields.io/crates/l/pylon-shimload.svg)](https://crates.io/crates/pylon-shimload)
[![Dependency status](https://deps.rs/repo/github/strawlab/pylon-shimload/status.svg)](https://deps.rs/repo/github/strawlab/pylon-shimload)
[![CI](https://github.com/strawlab/pylon-shimload/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/strawlab/pylon-shimload/actions/workflows/ci.yml?query=branch%3Amain)

Rust wrapper of the Pylon libraries for Basler cameras, using a thin shim library
with a pure C ABI.

The crate dynamically loads a C ABI shim library at runtime, which in turn loads
the Pylon library. This allows the crate to be used without linking to the Pylon
library at compile time, and also allows it to be used with different versions
of the Pylon library without recompilation.

The main API entry points are:

- Top-level helpers like `create_first_device`, `enumerate_devices`, and `version`
- `runtime::init()` and `runtime::RuntimeGuard` for explicit runtime lifecycle control
- `InstantCamera` to open a device and grab images
- `NodeMap` and the typed node wrappers to access GenICam parameters
- `GrabResult` to inspect acquired image buffers

## Compatibility

This crate is derived from [pylon-cxx](https://crates.io/crates/pylon-cxx),
which is a more direct wrapper of the C++ API. The API is mostly the same, but
some differences exist due to the C ABI shim. Porting code from pylon-cxx should
be straightforward.

## Upgrading from 0.1

Version 0.2 requires **Rust 1.88 or later** and an
[ABI 2 shim](#downloading-a-shim). ABI 1 and ABI 2 use different library names and
can coexist. If you set `PYLON_CABI`, update it to point to the ABI 2 library.
On Windows, check the [new DLL search rules](#on-windows) if you relied on `PATH`.
Replace any pre-release ABI 2 shim with the release build. Early builds did
not guarantee initialized image padding.

New in 0.2 are string nodes, node access checks (`is_readable()` and
`is_writable()`), pixel type queries, skipped image counts and camera
removal detection.

### Cameras and images

- You can now share an `InstantCamera` across threads. Only one retrieval or
  stream can consume results at a time. A competing call returns
  `PylonError::RetrieveInProgress`.
- With the `stream` feature, create a stream with `let mut stream = camera.stream()?;`
  after each successful `start_grabbing()`. Replace `camera.next().await` with
  `stream.next().await`. Each item is a `PylonResult<GrabResult>`.
  See [Async streaming with Tokio](#async-streaming-with-tokio) for error
  handling and the restriction on `UpcomingImage`.
- Check `result.grab_succeeded()?` before reading `result.buffer()?`. An empty
  result or failed grab returns an error from `buffer()`. The borrowed slice
  has `image_size()?` bytes, including initialized row padding of unspecified
  value. It excludes trailing padding and chunk data.
- `image_size()`, `payload_size()` and `buffer_size()` now return sizes as
  `usize`. The payload includes chunk data. The buffer size is the whole
  allocation. Use `image_size()` for the image. An unavailable `stride()`
  now returns an error instead of zero.
- On Unix, replace `get_grab_result_fd()` with `grab_result_fd()`. The returned
  `OwnedFd` closes on drop. This method no longer requires the `stream` feature.
  On Windows, the stream's `WaitObject` is now internal.

### Nodes and device information

- Remove `?` from node map and node constructors. For example, use
  `camera.node_map().integer_node("Width").value()?`. The lookup happens
  when you use the node. Setters now take `&self`.
- Nodes borrow their camera or grab result. Write `IntegerNode<'_>` in type
  annotations, and likewise for the other nodes. Finish using chunk nodes
  before retrieving into the same result. `PylonError::StaleNode` is gone.
- Pass a `&str` to `NodeMap::load_from_string()`.
- Delete `use pylon_shimload::HasProperties`. Its methods belong to `DeviceInfo` now.

### Runtime, enums and errors

- Replace `RuntimeGuard::new()` with `runtime::init()` and keep the returned
  guard in scope. To shut down, drop the guard and all remaining handles.
  `runtime::shutdown()` was removed.
- Replace `runtime::version()` with `version()`.
- Add a wildcard arm when matching on `GrabStrategy` or the new `SfncVersion`.
  Both are non-exhaustive. `TimeoutHandling` remains exhaustive. None of the
  three guarantees an integer representation.
- Use `..` in patterns for error variants with named fields.
  `ShimCallFailed` now carries `kind` in place of `callsite`. Use
  `PylonError::kind()` to classify shim failures. The `source` field
  of `DlOpenFailed` now holds an error object instead of a string.
- Replace `set_default_shim_path(path)?` with
  `ShimConfig::new().path(path).install()?`. Install once at startup.
  A second installation is an error even if the path is the same.
- Replace matches on `PylonError::Msg` with the appropriate variant.
  Configuration errors are `AbsoluteShimPathRequired`, `ShimConfigAlreadyInstalled`
  and `ShimLoadStarted`. Feature files and streams can return `NonUtf8Path`
  and `NoTokioRuntime`, respectively.
- `ShimInfo::build_info` is now a `String` and always present.

## Versions

A program can ask for the versions of everything that is involved:

| What                                 | How                                          |
|--------------------------------------|----------------------------------------------|
| this crate                           | `CRATE_VERSION`                              |
| the loaded pylon                     | `version()`                                  |
| the ABI of the shim                  | `shim_info()?.abi_version`                   |
| the pylon the shim was compiled with | `shim_info()?.build_info_field("pylon-sdk")` |
| the source revision of the shim      | `shim_info()?.build_info_field("source")`    |
| the camera                           | the camera parameter `DeviceVersion`         |

None of them needs a camera, except the last. `cargo run --example show-version`
prints the others.

`DeviceVersion` is not the version of the camera's firmware. An a2A1920-51gcBAS, for
example, has the `DeviceVersion` 107823-23 and the firmware version 2.4.0. The
firmware version is in the camera parameter `DeviceFirmwareVersion`. To read either,
open the camera and use, for example,
`node_map().string_node("DeviceFirmwareVersion").value()?`. Include both when you
report a problem that may depend on the camera. (GigE cameras also have a
`DeviceVersion` in their `DeviceInfo`, but USB cameras do not.)

Since pylon 7.5.0, the C++ libraries have a version of their own, and this is what
`version()` gives: 12.5.2 for the releases 26.10.1 and 26.11.2 of the pylon Software
Suite. Pylon has no function that tells the version of the release.

## Platform support

Linux (x86_64) and macOS (aarch64) are tested. Windows (x86_64) is supported
and a precompiled shim is available, but it is less tested than the other two.
The macOS shim is a universal library, so it also serves macOS on x86_64,
which is the least tested of all. Linux (aarch64) has only been tested with
emulated cameras on an emulated CPU.

## Quick start

The smallest useful setup check is:

```bash
cargo run --example show-version
```

To talk to a camera synchronously:

```bash
cargo run --example grab
```

Examples included in this repository:

- `show-version`: print the crate and loaded Pylon version
- `grab`: grab images synchronously
- `grab-by-ip`: grab images from a GigE camera with a given IP address, over a slow
  network
- `async-grab`: grab images as a tokio stream
- `show-properties`: list device properties
- `show-pixel-formats`: inspect available pixel formats
- `feature-persistence`: save and restore node-map settings
- `chunk-data`: inspect chunk data from acquired images
- `reset-all-devices`: execute a reset command on discovered devices

## GigE cameras in other networks

`enumerate_devices()` and `create_first_device()` find GigE cameras with a
broadcast, which stays in the local network. For a camera behind a router or in a
VPN, give its IP address to `create_device_by_ip()`. To try it:

```bash
cargo run --example grab-by-ip -- 192.168.1.2
```

This needs a route to the camera and one back, so set the gateway of the camera.
It also needs a recent pylon: with 26.11 it works, with 7.3 the camera is found but
no images come.

Such a network is often slower than the camera, and cannot take packets as large
as in a local network. The example shows which settings help. More arguments give
the number of images and the rate in Mbit/s:

```bash
cargo run --example grab-by-ip -- 192.168.1.2 10 20
```

A camera has a lowest rate; an a2A1920-51gcBAS does not go below 15 Mbit/s. If the
network is slower than that, make the image smaller.

## Async streaming with Tokio

With the Cargo feature `stream`, call `camera.stream()?` after
`camera.start_grabbing(...)?`. Calling it before the grab starts or after it
ends returns `PylonError::NotGrabbing`. On Linux and macOS, create the stream
in a Tokio runtime with I/O enabled.

One stream owns the camera's results until the stream ends or you drop it.
During that time, a second `stream()` or a synchronous `retrieve_result()`
returns `PylonError::RetrieveInProgress`. You can still change settings or
stop grabbing from another thread. Canceling `next()` keeps the stream active.
Dropping the stream lets you switch consumers without stopping the camera.

Create a new stream for each grab. A retrieval error ends the stream after
one `Err` item. A failed image arrives as `Ok(result)` and the stream continues.
Check `result.grab_succeeded()?` before reading the image.

`GrabStrategy::UpcomingImage` needs a blocking call to queue an image buffer.
Use `retrieve_result()` with a nonzero timeout for that strategy. Calling
`stream()` returns `PylonError::UnsupportedStreamStrategy`.

To try streaming:

```bash
cargo run --example async-grab --features stream
```

## Downloading a shim

Shims for different platforms and Pylon versions can be found at
https://strawlab.org/assets/libpylon-cabi/precompiled/.

A shim has an ABI version, which must be the one the crate needs. It is the
`v2` in the names of the files.

| `pylon-shimload` | shim ABI |
| ---------------- | -------- |
| 0.2              | 2        |
| 0.1              | 1        |

Shims of both versions can be installed at the same time, because the names the
crate looks for differ: see [How the shim is found](#how-the-shim-is-found).
For a program that uses version 0.1, follow
[its README](https://docs.rs/crate/pylon-shimload/0.1/source/README.md).

The names also contain the pylon release that a shim was built with. Install that
release, or a later one whose C++ libraries have the same major version. A shim for
pylon 7.3 does not work with pylon 26.11, nor the other way round.

A compiled shim comes with conditions that the source code does not: see
[Basler pylon notice](#basler-pylon-notice) below.

### Verifying downloads

Run the following examples from the root of a trusted checkout of this
release in a directory you control. They check the download against
[`libpylon-cabi/SHA256SUMS`](libpylon-cabi/SHA256SUMS) before selecting
it. A shim is native code and can run before the crate checks its ABI.
Only use trusted builds and protect the shim and its dependencies from
modification.

### Linux (x86_64 and aarch64)

```bash
SHIM_FILENAME="libpylon-cabi-v2-linux-$(uname -m)-pylon_26.11.2.so"
SHIM_URL="https://strawlab.org/assets/libpylon-cabi/precompiled/${SHIM_FILENAME}"
curl --fail -L -o "$SHIM_FILENAME" "$SHIM_URL" &&
  awk -v file="$SHIM_FILENAME" '$2 == file' libpylon-cabi/SHA256SUMS | sha256sum -c - &&
  export PYLON_CABI="$PWD/$SHIM_FILENAME"
```

### macOS (aarch64 and x86_64)

The macOS shim is a universal library that serves both architectures.

```bash
SHIM_FILENAME="libpylon-cabi-v2-macos-universal-pylon_26.11.2.dylib"
SHIM_URL="https://strawlab.org/assets/libpylon-cabi/precompiled/${SHIM_FILENAME}"
curl --fail -L -o "$SHIM_FILENAME" "$SHIM_URL" &&
  awk -v file="$SHIM_FILENAME" '$2 == file' libpylon-cabi/SHA256SUMS | shasum -a 256 -c - &&
  export PYLON_CABI="$PWD/$SHIM_FILENAME"
```

### Windows (x86_64)

Use PowerShell to verify the DLL and select it for the current session.

```powershell
$ShimFilename = "pylon-cabi-v2-windows-x86_64-pylon_26.11.2.dll"
$ShimUrl = "https://strawlab.org/assets/libpylon-cabi/precompiled/$ShimFilename"
Invoke-WebRequest -Uri $ShimUrl -OutFile $ShimFilename -ErrorAction Stop
$Hash = (Get-FileHash -Algorithm SHA256 $ShimFilename -ErrorAction Stop).Hash
if ((Get-Content libpylon-cabi/SHA256SUMS -ErrorAction Stop) -notcontains "$Hash  $ShimFilename") {
    throw "Unexpected checksum for $ShimFilename"
}
$Env:PYLON_CABI = (Resolve-Path $ShimFilename).Path
```

## Compiling a shim

The source code for the C ABI shim library is in the `libpylon-cabi` directory. It
can be built independently of this Rust crate, and the resulting shared library
can be used with this crate.

Building locally requires the Basler Pylon SDK to be installed. The default
build paths are:

- Linux: `/opt/pylon`
- macOS: `/Library/Frameworks/pylon.framework`

Build the shim with:

```bash
make -C libpylon-cabi
```

You can override the Linux SDK location, for example:

```bash
make -C libpylon-cabi PYLON_ROOT=/opt/pylon
```

### Identifying a shim

A shim describes its own build, so a file can still be identified after it has
been renamed:

```console
$ strings libpylon-cabi.so.2 | grep build-info
libpylon-cabi build-info: abi=2 pylon-sdk=12.5.2.1565 target=linux-x86_64 compiler=gcc-12.2.0 os-sdk=glibc-2.36 source=5313eb399fa8
```

The fields are:

- `abi`: the ABI version of the shim.
- `pylon-sdk`: the version in the pylon headers the shim was compiled with,
  which is not the version of the pylon installer (see [Versions](#versions)).
- `target`: the operating system and CPU the shim is for.
- `compiler`: the compiler and its version.
- `os-sdk`: the system headers and libraries the shim was built against:
  glibc on Linux, the macOS SDK, or the Windows SDK.
- `os-min` (macOS only): the oldest macOS the shim is built to run on.
- `crt` (Windows only): the version of Microsoft's C/C++ runtime.
- `source`: the revision of this repository.

A universal macOS shim has one such line for each architecture. The line for
the architecture in use is available from Rust as
`pylon_shimload::shim_info()`, and `cargo run --example show-version` prints
it.

On Linux the shim also carries the SONAME `libpylon-cabi.so.<ABI version>`
(shown by `readelf -d`), and on macOS the matching install name.

### Changing the shim ABI

The shim ABI and the crate have separate versions. How they relate, and the
changes that are waiting for a breaking release of either, is described in
[`docs/breaking-changes.md`](docs/breaking-changes.md).

### Reproducible build of the shim

Reproducible builds of the shim can be done with Docker or podman, on Linux,
for these targets:

- Linux (x86_64 and aarch64): see `libpylon-cabi/Dockerfile`.
- Windows (x86_64): see `libpylon-cabi/Dockerfile.windows`. This cross-compiles
  the shim on Linux with clang, so no Windows is needed to build it.
- macOS (aarch64 and x86_64, in one universal library): see
  `libpylon-cabi/Dockerfile.macos`. This also cross-compiles on Linux with
  clang, so no Mac is needed to build it.

The [published checksums](libpylon-cabi/SHA256SUMS) cover builds from
`22f31acaacee`. Use that revision and pass `SOURCE_ID=22f31acaacee` to
the container build. The source ID is embedded in the binary, so building
a later commit can change the checksum even when the shim source is identical.
Match the pylon SDK, target and compiler versions as well.

The Windows build uses [cargo-xwin](https://github.com/rust-cross/cargo-xwin)
to download Microsoft's C/C++ runtime and Windows SDK headers and libraries.
By running that build you accept the Microsoft license at
https://go.microsoft.com/fwlink/?LinkId=2086102.

The macOS build downloads a macOS SDK, which is Apple's and is covered by the
[Xcode and Apple SDKs Agreement](https://www.apple.com/legal/sla/docs/xcode.pdf).
By running that build you take responsibility for complying with it. Note that
it restricts the use of the SDK to Apple-branded computers.

### Distributing a shim you compiled

A compiled shim is built against Basler's pylon. If you give one to others,
on its own or bundled with your software, include
[`libpylon-cabi/PYLON-SHIM-NOTICE.txt`](libpylon-cabi/PYLON-SHIM-NOTICE.txt)
with it (the Docker build writes it next to the shim). Do not distribute pylon
itself: Basler's license does not permit that.

## Running

```bash
cargo run --example grab
```

### How the shim is found

Most applications need no configuration. By default the crate selects
the first available name in this order.

1. The value of `PYLON_CABI`, if set and allowed.
2. The path supplied through `ShimConfig::path`, if given.
3. The platform default (`libpylon-cabi.so.2` on Linux,
   `libpylon-cabi.2.dylib` on macOS, `pylon-cabi-2.dll` on Windows).
   Unix uses the platform loader's search path. Windows looks beside the
   executable.

The application can install one configuration before starting camera
threads. Installation selects the name immediately and defers loading
until first use. Without explicit configuration, the first load attempt
selects the name. Even if loading fails, this choice is final. Retrying
uses the same name without falling back to another one.

`shim_path()` previews the selection without loading or locking it in.
`shim_info()?` loads the library and checks its ABI.

### Bundled shims and signed applications

To require a bundled shim, pass an absolute path in a trusted installation
directory and disable the environment override. Propagate any installation
error before using the crate.

```rust
use pylon_shimload::{PylonResult, ShimConfig};

fn configure_camera_support(shim: &std::path::Path) -> PylonResult<()> {
    ShimConfig::new()
        .path(shim)
        .allow_env_override(false)
        .install()
}
```

Omit `.allow_env_override(false)` to let users choose a different shim via
`PYLON_CABI`. This setting controls only the crate's choice of shim. It
does not authenticate the file or disable OS loader settings for its
dependencies. Keep the installation directory and dependencies protected.

Verify the [download checksum](#verifying-downloads) before signing or
modifying a shim. Signing changes the file's checksum. On macOS, plan for
[Hardened Runtime library validation](https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.security.cs.disable-library-validation)
for the shim **and** the Basler libraries it loads. Signing the shim with
your team's identity alone may leave the external framework ineligible.

### GenTL plugins

During device discovery, pylon can run native code from
[GenTL plugins](https://docs.baslerweb.com/frame-grabbers/using-the-gen-tl-interface)
(`.cti` files). `ShimConfig` does not restrict these plugins. Include only
trusted directories in `GENICAM_GENTL64_PATH`.

Native Basler USB3, GigE and camera emulation work with this variable
unset. On Linux with pylon 26.11.2, unsetting it also avoided a segfault
on exit after using a USB3 camera.

```bash
env -u GENICAM_GENTL64_PATH cargo run --example grab
```

### On macOS

On macOS, building works, but the Pylon framework libraries must still be found
at runtime. If they are not already discoverable on your system, set:

    export DYLD_LIBRARY_PATH="/Library/Frameworks/pylon.framework/Versions/A/Libraries/"

An article like
https://jorgen.tjer.no/post/2014/05/20/dt-rpath-ld-and-at-rpath-dyld/ which
describes approaches that may avoid relying on `DYLD_LIBRARY_PATH`.

### On Windows

Give an absolute path or place the shim beside the application executable.
A bare name always refers to that directory. Relative paths with directory
components are rejected. For `cargo run`, use the absolute `PYLON_CABI` path
from the [Windows download instructions](#windows-x86_64).

Windows resolves imports using the shim directory, application directory,
System32 and registered DLL directories. The loader temporarily registers
these standard Basler runtime directories when present under Program Files.

- `Basler\pylon\Runtime\x64`
- `Basler\pylon 7\Runtime\x64`

For a custom installation, the application can register a trusted runtime
directory with `AddDllDirectory` before using this crate. Such registrations
are process-wide. The loader does not search the working directory or
`PATH` by default. Putting the runtime on `PATH` alone no longer suffices.
If an import is missing, Windows may report that the shim cannot be found.

## Testing without pylon

`cargo test --lib mock_shim` exercises the Rust wrappers through an in-process
shim. It checks runtime initialization, object lifetimes and destruction order.
It also tracks allocations for strings and device lists and tests how the
wrappers handle errors and malformed outputs. Concurrency tests pause shim
calls to check which operations can proceed while another thread waits for
an image or reads device information. With the `stream` feature, the mock
signals Tokio when an image arrives or grabbing stops. The mock needs no SDK,
shared library or camera.

CI tests the default and all-feature builds on the minimum Rust version
declared in `Cargo.toml`. It also runs the mock tests under Miri on Linux.
To run the mock tests locally, including streams, use the following commands.

```bash
cargo test --all-features --lib mock_shim::
rustup toolchain install nightly --component miri
MIRIFLAGS="-Zmiri-strict-provenance" cargo +nightly miri test --all-features --lib mock_shim::
```

The Windows CI job also builds two small test DLLs with Clang and LLD.
To run that check in Git Bash on Windows, run `bash tests/windows/build.sh`
then `cargo test --test windows_loader -- --ignored`.

## Camera emulation

See [Basler's documentation](https://docs.baslerweb.com/camera-emulation). This can
simulate different frame rates, failures, etc.

```text
# on bash (e.g. linux)
export PYLON_CAMEMU=2
```

```text
# in Windows Powershell
$Env:PYLON_CAMEMU=2
```

## Basler pylon notice

Neither this crate nor a compiled shim contains pylon. To use them you must
obtain the pylon Camera Software Suite from [Basler](https://www.baslerweb.com/)
and accept Basler's pylon End-User License Agreement. Under that agreement
pylon may only be used to operate Basler camera products.

The pylon Camera Software Suite is Copyright (c) Basler AG, all rights
reserved. "Basler" and "pylon" are names and trademarks of Basler AG and are
used here only to say what this software works with. This project is not a
Basler product and is not endorsed by, sponsored by or affiliated with Basler
AG.

Basler AG, its affiliates and its suppliers are excluded from all liability
for any costs, losses or damages, and from any obligation to provide remedial
actions, that may result from the use or the distribution of this software or
of a compiled shim. Basler gives no warranty and no support for it; please
direct questions to this repository's issue tracker, not to Basler.

The full text that accompanies compiled shims is in
[`libpylon-cabi/PYLON-SHIM-NOTICE.txt`](libpylon-cabi/PYLON-SHIM-NOTICE.txt).

## Code of conduct

Anyone who interacts with this software in any space, including but not limited
to this GitHub repository, must follow our [code of
conduct](code_of_conduct.md).

## License

This crate is Copyright (C) Andrew Straw <strawman@astraw.com>.

Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
https://www.apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT or
https://opensource.org/licenses/MIT>, at your option. This file may not be
copied, modified, or distributed except according to those terms.

Note that this license only covers this Rust crate. The underlying Pylon library
has different license terms.
