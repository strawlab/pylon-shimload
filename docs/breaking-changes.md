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

The changes that wait for a breaking release are collected below, so that those
of one kind are made together. A breaking release of the crate need not wait for
the next ABI version. When an item is done, remove it from this file.

## Crate 0.2

This release needs shim ABI 2.

### Say which types can be shared between threads

What may be sent to another thread is decided by the `unsafe impl Send` lines
in `src/ffi.rs` and a comment. Write the contract down for each public type,
with the sentence in pylon's headers that it rests on, and check it with
compile-time assertions: `InstantCamera` is `Send`, a node is not, and so on.

Then decide whether `InstantCamera` should be `Sync`. pylon documents the
methods of `CInstantCamera` as synchronized by the camera's own lock, and
`RetrieveResult()` as holding that lock only "while not waiting". As
`InstantCamera` is not `Sync`, a program with one thread that grabs and one
that sets parameters puts the camera in a `Mutex`, and holds the mutex during
`retrieve_result()`. Setting a parameter then waits until the next frame
arrives, or until the timeout if none does. A camera that is `Sync` needs no
mutex.

Two things to check first. Two threads could then use the same node map at the
same time, each through its own `NodeMap`, so the lock of the GenApi node map
must be enough for that. And the `RefCell` fields of the `stream` feature are
in the way, which the next item removes. Adding `Sync` is not a breaking
change by itself.

### A stream type of its own

With the `stream` feature, `InstantCamera` itself implements `Stream`, and
keeps the state for this in `RefCell` fields.

- The items are `GrabResult`. An error from `retrieve_result()` ends the
  stream in the same way as its normal end. The items should be
  `PylonResult<GrabResult>`.
- `poll_next()` panics in three cases: if `start_grabbing()` was called
  outside a tokio runtime, if the file descriptor reports an error, and if a
  grab result cannot be allocated.
- `start_grabbing()` registers the file descriptor only if a tokio runtime is
  current at that moment, so the same call does different things depending on
  where it is made.
- `AsyncFd::new()` is deprecated in current tokio (1.54 has this, 1.52 does
  not) as unsound, because the file descriptor can be closed while it is
  registered. Use `AsyncFd::register()`,
  and make sure the registration ends before the camera is destroyed.
- On Windows (from reading the code, it was not run): the thread that waits
  keeps the waker of the first poll only. A new `WaitObject` is allocated on
  every poll. The thread is never joined, spins while a result waits in the
  queue, and blocks for ever once grabbing has stopped.

Add a type for the stream, which borrows the camera and owns the registration,
for example from `InstantCamera::stream()`. The camera then has no fields for
it. Either repair the Windows version or remove it until it is needed.

## Not breaking, but related

These can go into any release.

- CI only checks the formatting and that the tests compile. The unit tests and
  `tests/default_shim_path.rs` need no shim, so CI can run them. Add clippy and
  `cargo semver-checks`, too.
- A shim for tests: an API table that is written in Rust, keeps a list of the
  objects that exist, and fails a test when one is used after it was
  destroyed, destroyed twice, or never destroyed. The crate can then be tested
  in CI without pylon, including the order in which objects are destroyed.
