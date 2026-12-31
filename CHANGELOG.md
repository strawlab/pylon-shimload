# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.1](https://github.com/strawlab/pylon-shimload/compare/v0.2.0...v0.2.1) - 2026-12-31

### Fixed

- name a missing pylon when the shim library cannot be loaded (Claude Fable 5.2)

## [0.2.0](https://github.com/strawlab/pylon-shimload/compare/v0.1.3...v0.2.0) - 2026-12-29

### Added

- [**breaking**] do not search PATH for the DLLs of pylon on Windows (Codex GPT-5)
- [**breaking**] replace set_default_shim_path with ShimConfig (Codex GPT-5)
- document and check public trait guarantees (Codex GPT-5)
- [**breaking**] give grab streams exclusive access to results (Codex GPT-5)
- let several threads use a camera at the same time (Claude Opus 5.6)
- [**breaking**] give the async stream a type of its own (Claude Opus 5.6)
- [**breaking**] use shim ABI 2 and give nodes the lifetime of their camera (Claude Opus 5.6)
- [**breaking**] give the errors sources and readable messages (Claude Opus 5.6)
- [**breaking**] tidy the signatures of nodes, node maps and device infos (Claude Opus 5.6)
- [**breaking**] remove runtime::shutdown() (Claude Opus 5.6)

### Fixed

- keep grab streams from consuming a later acquisition (Codex GPT-5)
- reject null string entries and test FFI ownership (Codex GPT-5)
- guarantee initialized bytes in GrabResult::buffer() (Codex GPT-5)

### Other

- explain GenTL plugin security and USB3 shutdown workaround (Codex GPT-5)
- explain thread-local node map construction (Codex GPT-5)
- identify PYLON_CABI as an environment variable (Codex GPT-5)
- introduce camera control and image capture before runtime setup (Codex GPT-5)
- add checksums of the ABI 2 shims (Codex GPT-5)
- correct what differs between USB and GigE cameras (Claude Opus 5.6)
- say what happens when a camera is unplugged (Claude Opus 5.6)
- [**breaking**] remove runtime::version(), a duplicate of version() (Claude Opus 5.6)
- test the MSRV and run mock shim tests under Miri (Codex GPT-5)
- freeze the ABI 2 shim baseline (Codex GPT-5)
- [**breaking**] replace message-only errors with typed variants (Codex GPT-5)
- [**breaking**] make node map and node construction infallible (Codex GPT-5)
- [**breaking**] decouple public enums from shim codes (Codex GPT-5)
- exercise concurrent camera and runtime access with the mock shim (Codex GPT-5)
- run mock shim tests in a separate step (Codex GPT-5)
- check runtime and handle lifetimes with a mock shim (Codex GPT-5)
- show on docs.rs which items need the stream feature (Claude Opus 5.6)
- add badges to the README (Claude Opus 5.6)
- name some functions as in the C++ API (Claude Opus 5.6)
- time_stamp() is also 0 with firmware version 2.4.2 (Claude Opus 5.6)
- say how to upgrade from 0.1 (Claude Opus 5.6)
- run the tests and clippy (Claude Opus 5.6)

## [0.1.3](https://github.com/strawlab/pylon-shimload/compare/v0.1.2...v0.1.3) - 2026-12-27

### Added

- add create_device_by_ip() for GigE cameras in other networks (Claude Opus 5.6)
- make all versions available to programs (Claude Opus 5.6)
- add set_default_shim_path() and shim_path() (Claude Opus 5.6)
- build the macOS shim as a universal library (Claude Fable 5.2)
- record the compiler and system SDK in the shim's build info (Claude Fable 5.2)
- add a reproducible macOS build of the shim (Claude Fable 5.2)
- add a reproducible Windows build of the shim (Claude Fable 5.2)
- add a SONAME and build info to the shim (Claude Fable 5.2)

### Fixed

- require tokio 1.55 and use AsyncFd::register() (Claude Opus 5.6)
- let tokio stop watching a camera before its file descriptor is reused (Claude Opus 5.6)
- keep the pylon runtime alive for a GrabResult (Claude Fable 5.2)
- return an error from a parameter node whose node map is gone (Claude Fable 5.2)
- check the shim's ABI version before its table size (Claude Opus 5.6)

### Other

- declare Rust 1.88 and tidy up the dependencies (Claude Opus 5.6)
- call the shim thin, not the crate minimal (Claude Opus 5.6)
- tell DeviceVersion from DeviceFirmwareVersion (Claude Opus 5.6)
- say what depends on the pylon version (Claude Opus 5.6)
- use pylon 26.11.2 for the shims (Claude Opus 5.6)
- call the crate a minimal wrapper with a thin shim (Claude Opus 5.6)
- say what GrabResult::buffer_size() returns (Claude Opus 5.6)
- record what a GigE camera does on close and with chunk data (Claude Fable 5.2)
- list more changes for crate 0.2 and shim ABI 2 (Claude Fable 5.2)
- add a policy for shim ABI and crate versions (Claude Opus 5.6)
- call the shim through a few audited wrappers (Claude Opus 5.6)
- list the missing lifetime of parameter nodes (Claude Opus 5.6)
- name the universal macOS shim in the download instructions (Claude Fable 5.2)
- record that the pinned macOS SDK was checked against Apple's (Claude Fable 5.2)
- list the changes waiting for a breaking release (Claude Fable 5.2)
- drop the outdated year from the copyright notice
- add a notice about Basler pylon for compiled shims
- add Windows examples to the README

## [0.1.2](https://github.com/strawlab/pylon-shimload/compare/v0.1.1...v0.1.2) - 2026-12-11

### Fixed

- name the shim path when it fails to load on Windows

### Other

- update to Rust edition 2024
- remove the unused winapi dependency
- drop two needless borrows that clippy reports

## [0.1.1](https://github.com/strawlab/pylon-shimload/compare/v0.1.0...v0.1.1) - 2026-05-31

### Fixed

- rename C library to more conventional 'libpylon-cabi'

### Other

- setup trusted publishing to crate.io with release-plz
- setup trusted publishing to crate.io with release-plz
