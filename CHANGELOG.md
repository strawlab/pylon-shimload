# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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
