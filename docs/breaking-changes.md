# Versions and breaking changes

Two things can break, and they are versioned separately:

- the shim ABI (`PYLON_CABI_VERSION` in `libpylon-cabi/include/libpylon-cabi.h`,
  `EXPECTED_CABI_VERSION` in `src/lib.rs`), which is at 2;
- the Rust API of the crate, which has the version of the crate.

## Policy

**Requiring a new shim ABI is a breaking change of the crate. A breaking change
of the crate does not require a new shim ABI.**

The two affect different people. A breaking release of the crate affects Rust
developers, when they compile. A new ABI affects everyone who has a shim
installed, when they run a program, and new shims have to be built for every
platform. If a compatible release of the crate required a new ABI, `cargo
update` would be enough to make a program that cannot load its shim.

1. The ABI version changes only for incompatible changes: a function in the API
   table is removed, moved, or changed in its signature or meaning.
2. Functions can be added within an ABI version, but only at the end of the
   table. A shim can be older than the crate or newer:
   - A newer shim has a larger table than the crate knows. The crate ignores the
     rest.
   - An older shim has a smaller table. The crate treats the functions that it
     lacks like null pointers, and only the feature that needs one returns an
     error (`ShimError::MissingFunction`). So in `src/shim_api.rs`, a function
     that is added after the first shim of an ABI version was published goes into
     the group `optional`.
3. What is needed to detect a wrong ABI version never changes: the entry point
   `pylon_shim_get_api()`, and `abi_version` and `struct_size` as the first two
   fields of the table. This way every crate can say what is wrong with every
   shim. For the same reason `pylon_cabi_build_info()` stays a function outside
   the table, so that the message can say which shim it is.
4. Each release of the crate supports one ABI version.
5. Shims of different ABI versions can be installed side by side, because the
   ABI version is part of the file name: `libpylon-cabi.so.2`,
   `libpylon-cabi.2.dylib`, `pylon-cabi-2.dll`. The crate looks for the name of
   the version it needs. (ABI 1 used names without a version.)
6. For a new ABI version, the shims for all platforms are published first, and
   then the crate. The shims of older versions stay available. Their source is
   in the last release of the crate that needs them. For ABI 1 that is 0.1.3.
7. The README lists which ABI version each version of the crate needs.

## Frozen ABI 2 baseline

The first 71 slots are fixed in `tests/abi2/slots.inc`. The first 70 are
required. Slot 71, `wait_object_dup_fd`, is optional and may be null. Its
position is fixed even on Windows. The minimum accepted table ends just
before that slot.

Append new functions to both `PYLON_SHIM_FUNCTIONS` in the live header and
the `optional` group in `src/shim_api.rs`. Keep the frozen prefix and the
minimum size unchanged. When publishing an extension, record its new slots
as an additional frozen suffix so later changes cannot move them either.

Run both checks from the repository root without a camera or SDK.

```sh
cargo test --all-features --lib
clang -std=c11 -Wall -Wextra -pedantic -Werror -fsyntax-only -Ilibpylon-cabi/include tests/abi2/check.c
```

Rust checks the bindings against the live header and the frozen prefix.
The C compiler checks the actual field offsets and types, numeric constants,
node map layout and exported declarations. Keep the fixtures independent
of the live header. A failure on an existing slot requires restoring
compatibility or planning a new ABI.

Review behavioral changes separately. ABI 2 also fixes the ownership,
threading and lifetime rules in the header. In particular, every byte
returned by `grab_result_buffer`, including row padding, must be initialized
and remain unchanged until the result is reused or destroyed. Replace any
pre-release ABI 2 builds that lack this guarantee before releasing 0.2.0.

The changes that wait for a breaking release are collected below, so that those
of one kind are made together. A breaking release of the crate need not wait for
the next ABI version. When an item is done, remove it from this file.

## Breaking changes

None are waiting at the moment.
