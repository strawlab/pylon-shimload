# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.3](https://github.com/strawlab/pylon-shimload/compare/v0.1.2...v0.1.3) - 2026-12-13

### Added

- build the macOS shim as a universal library (Claude Fable 5.2)
- record the compiler and system SDK in the shim's build info (Claude Fable 5.2)
- add a reproducible macOS build of the shim (Claude Fable 5.2)
- add a reproducible Windows build of the shim (Claude Fable 5.2)
- add a SONAME and build info to the shim (Claude Fable 5.2)

### Other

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
