# Versions and breaking changes

Two things can break, and they are versioned separately:

- the shim ABI (`PYLON_CABI_VERSION` in `libpylon-cabi/include/libpylon-cabi.h`,
  `EXPECTED_CABI_VERSION` in `src/lib.rs`), which is at 1;
- the Rust API of the crate, which is at 0.1.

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
2. A function that is added within an ABI version is a separate, optional
   symbol, as `pylon_cabi_build_info()` is. The table does not grow, because the
   crate refuses a shim whose table is smaller than it expects. If a shim lacks
   the function, only the feature that needs it returns an error. The next ABI
   version can move the function into the table.
3. What is needed to detect a wrong ABI version never changes: the entry point
   `pylon_shim_get_api()`, and `abi_version` and `struct_size` as the first two
   fields of the table. This way every crate can say what is wrong with every
   shim.
4. Each release of the crate supports one ABI version.
5. For a new ABI version, the shims for all platforms are published first, and
   then the crate. The shims of older versions stay available.
6. The README lists which ABI version each version of the crate needs.

The changes that wait for a breaking release are collected below, so that those
of one kind are made together. A breaking release of the crate need not wait for
the next ABI version. When an item is done, remove it from this file.

## Crate 0.2

This release stays on shim ABI 1.

### Parameter nodes borrow from their node map

`IntegerNode`, `FloatNode`, `BooleanNode`, `EnumNode` and `CommandNode` refer to
a node in the node map they came from, but do not borrow from it. The compiler
therefore accepts a node that is used after its camera was dropped:

```rust
let node = {
    let cam = create_first_device()?;
    cam.open()?;
    cam.node_map()?.integer_node("Width")?
};
node.value()?; // Err(PylonError::StaleNode)
```

The same holds for the nodes of `GrabResult::chunk_data_node_map()` once the
grab result is dropped or reused.

Up to 0.1.2 such a use read freed memory and crashed. `pylon-cxx`, from which
this crate is derived, has the same gap, so it was there from 0.1.0 on. Since
0.1.3 the use is detected at run time and returns `PylonError::StaleNode`
(`src/stale.rs`): the camera and the grab result count how often their node
maps were destroyed, and a node refuses to work if the count has changed since
it was made. This costs a lock for every access to a node.

In 0.2, give the node types the lifetime of the node map
(`IntegerNode<'parent>`), so that the compiler refuses this. Then remove
`src/stale.rs` and `PylonError::StaleNode`.

What was seen with pylon 7.3.0 and valgrind (2026-12-25), with an emulated
camera and with a GigE camera (a2A1920-51gcBAS):

- Before the check, using a node after its camera was dropped read freed
  memory. Dropping such a node without using it did not, so a stale node can
  be destroyed in the normal way.
- Before the check, a chunk data node (`ChunkTimestamp` of the GigE camera)
  that was used after its grab result was dropped read freed memory, and the
  program was aborted. After its grab result was used for the next image, the
  node did not read freed memory: it returned the timestamp of the new image.
  pylon seems to use the chunk data node map again. This is not a crash, but
  it is the value of another image than the one the node was made for.
- With the check, all of these return `PylonError::StaleNode`, and valgrind
  finds no invalid access.
- Using a node after `InstantCamera::close()` returns an error ("Node is not
  readable"), and the node works again after `open()`. See the next item.

How to do it:

- The methods of `NodeMap<'parent>` return `IntegerNode<'parent>`, and not a
  node with the lifetime of `&self`. A node map is often a temporary, as in
  `cam.node_map()?.integer_node("Width")?`, and this has to go on working.
- Make the lifetime part of the wrappers in `src/ffi.rs`, and not of each
  public type. `get_object()` and `get_object_by_name()` return a `Handle`,
  which says "the caller must destroy this" and was taken to mean "this
  depends on nothing". Only a `DeviceInfo` is such a copy. A parameter depends
  on its node map. The wrappers for objects that depend on another one should
  return a type that carries the lifetime of that one, so that a public type
  cannot leave it out.
- Add a `compile_fail` doctest for each rule: a node that outlives its camera,
  a chunk data node across `retrieve_result()`, a buffer across
  `retrieve_result()`. These need no shim, so they run in CI.

For users the change is small. Code that uses nodes as temporaries does not
change. Code that names the types writes `IntegerNode<'_>`. The pylon backend
of Strand Camera needed four such edits when this was tried.

### What `open()` and `close()` invalidate

Every method of `InstantCamera` takes `&self`, also `close()`. A `NodeMap`
borrows from the camera, but the compiler lets `close()` be called while one
exists. This is sound only if the node maps live as long as the camera object.
pylon does not promise this. Its header only says that a device must be
attached for `GetNodeMap()`, and open for `GetStreamGrabberNodeMap()`.

It was checked on 2026-12-25 with pylon 7.3.0, for an emulated camera and for
a GigE camera (a2A1920-51gcBAS), and for these it holds:

- The five node maps are the same objects while the camera is open, after
  `Close()` and after a second `Open()`. Those of the device, the transport
  layer and the instant camera exist before the first `Open()` already.
- A node of each of the five node maps, made while the camera was open, is not
  freed by `Close()`, and works after the second `Open()`. While the camera is
  closed, a node of the device returns an error ("Node is not readable"), and
  the nodes of the other node maps return their values.
- All of them are freed when the camera is destroyed, and not before.
- While the camera is closed, the node maps of the stream grabber and the
  event grabber cannot be asked for: pylon reports an error. The ones that
  were got before stay valid.
- The same from Rust: a `NodeMap` and a node that are kept across `close()`
  and `open()` and used in each state give no invalid access under valgrind.

So `open()` and `close()` can keep `&self` for these. A USB camera was not
checked, as none was at hand. Before 0.2, repeat the check with one: keep a
`NodeMap` and a node across `close()` and `open()`, use both in each state,
and run this under valgrind. (ASan cannot be used, because pylon loads its USB
library with `RTLD_DEEPBIND`.)

If a USB camera does free something, `open()` and `close()` have to take
`&mut self`, so that no node map and no node exists across them. A 0.1 release
can be protected first, with the check that is there for stale nodes: end the
epoch of the camera in `close()`, and let the methods of `NodeMap` check it,
too. A node that is kept across `close()` and `open()` then returns an error
where it works now.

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

### Remove `runtime::shutdown()`

It can never terminate pylon. While a camera, a device info or a guard
exists, it returns an error. When none exists, the last one that was dropped
has already terminated pylon, and `shutdown()` returns `Ok(())` without doing
anything. Dropping the last handle or guard is the deterministic teardown.

`RuntimeState::initialized` is always equal to `leases > 0`, and
`RuntimeLease::active` is always true. Remove both with it.

### Errors

- `ShimCallFailed::callsite` always names a line in this crate's own
  `src/lib.rs`, with the path it had on the machine that compiled it. The
  public methods are not `#[track_caller]`, so the caller that is tracked is
  the public method. Remove the field, as `op` says the same.
- `Display` wraps every message in `PylonError(...)` and prints a `ShimError`
  with `{:?}`. `ShimError` implements neither `Display` nor `Error`.
- `DlOpenFailed::source` is a `String`. A field of this name is expected to be
  the error that `Error::source()` returns, which is not implemented.
- `From<std::io::Error>` and `From<std::str::Utf8Error>` turn these errors
  into `Msg` and lose what they were.
- A caller cannot tell a timeout from a removed device or from a node that is
  not writable, except by reading the message. This needs the shim to say
  which it was, see ABI 2.

### Smaller changes to the API

- `set_value()` of the nodes takes `&mut self`. Everything else that changes
  the camera takes `&self`, also `CommandNode::execute()`. Use `&self`.
- `NodeMap::load_from_string()` takes a `String`. It should take `&str`.
- `HasProperties` is a trait with one implementor. Make its two methods
  inherent methods of `DeviceInfo`.
- `InstantCamera::get_grab_result_fd()`: drop the `get_`.
- `GrabResult::buffer_size()` is documented as the capacity of the buffer, but
  returns the image size (the shim calls `GetImageSize()`, as `pylon-cxx`
  does). Remove it until the shim has the real one.
- `GrabResult::stride()` returns 0 if pylon cannot compute the stride, because
  the shim ignores the result of `GetStride()`. Return an error or an `Option`.
- `DeviceInfo::clone()` panics if the shim reports an error.
- `PylonVersion` only derives `Debug`. Add `Clone`, `Copy`, `PartialEq`, `Eq`
  and `Display`.

### Shim errors name the shim's build

`ShimError::IncompatibleAbiVersion` and `ShimError::ApiTableTooSmall` give the
path and the numbers, but not the build info of the shim that was found.
Adding a field breaks code that matches these variants with all their fields.
Add the build info, and mark the variants `#[non_exhaustive]` so that later
additions do not break again.

### Look for the versioned library name first

Without `PYLON_CABI`, the crate loads the unversioned platform name
(`libpylon-cabi.so`, `libpylon-cabi.dylib`, `pylon-cabi.dll`). Since the shim
now has the SONAME `libpylon-cabi.so.<ABI>`, the default on Linux should be
that versioned name (and `libpylon-cabi.<ABI>.dylib` on macOS), so that shims
of two ABI versions can be installed side by side and a crate never picks up
the wrong one by name. This changes which file is found for anyone who relies
on the default name, and the README download instructions change with it.
Windows has no such convention, so a name has to be chosen there.

This has to be released before the first shim of ABI 2 is. Otherwise shims of
both ABI versions compete for the unversioned name.

## Proposed: let the API table grow within an ABI version

This would change rule 2 of the policy. It is not decided.

Rule 2 says the table does not grow, because the crate refuses a shim whose
table is smaller than it expects. That is true of the crate, but it is the
crate that can change. Every released crate (0.1.0 to 0.1.2) only refuses a
table that is *smaller* than its own. So a newer shim can add functions at the
end of the table, and all released crates still load it.

What is left is a newer crate with an older shim. The crate can accept every
table that is at least as large as the one of 0.1.0, and check each added
function when it is used: `op!` compares the offset of the field with
`struct_size`, and returns an error that says the shim is too old for this
function. That is the behaviour rule 2 asks for, without a separate symbol for
every function.

With this, functions like the pixel type of a grab result (see ABI 2) need no
new ABI version. A function that is removed or changed still does.

## Shim ABI 2

Nothing here is urgent. These changes come with a breaking release of the crate
after 0.2.

### Only objects that own themselves cross the ABI

ABI 1 gives out two kinds of pointers that depend on another object: node maps,
which belong to a camera or a grab result, and parameters, which refer to a
node in a node map. Every missing lifetime in the crate is about one of these,
and a user of the shim from another language has no compiler to help at all.

Give out only cameras, device infos and grab results. Access a node with one
call that names the owner, the node map and the node, for example
`instant_camera_node_get_integer(camera, which_map, name, name_len, &out)`,
and the same for a grab result and its chunk data. The shim looks up the node
map and the node each time, so nothing can be stale. In Rust a node is then
the borrowed owner and a name.

This removes the node map pointers, the five parameter classes and their
destroy functions. It costs one lookup of a name per access, which the
constructor of a parameter does now. Code that makes a node for every access,
as `cam.node_map()?.integer_node("Width")?.value()` does, is not slower.

### A status code and a kind of error

Fallible functions return null or an error message. The message is made with
`strdup()`, which returns null if memory is exhausted, and null means success.
Return an integer status, and give the message through an output argument.

The status should say what kind of error it was: a timeout, a node that is not
readable or writable, a value out of range, a removed device, exhausted
memory, or an exception that is not from pylon. The crate can then have an
error variant for each, see "Errors" above.

### No exception leaves the shim

`pylon_initialize()`, `pylon_terminate()`, `pylon_get_version()`,
`instant_camera_is_grabbing()` and the destroy functions do not catch
exceptions. If `PylonInitialize()` throws, the exception unwinds into Rust,
which is undefined behaviour. Every function in the table should catch, and
`pylon_initialize()` should be able to report an error. One function template
that wraps the body is easier to check than the `SHIM_TRY` and `SHIM_CATCH`
macros.

### One definition of the API table

The list of functions is written four times by hand: as prototypes in the
header, as the struct in the header, as the initializer in
`libpylon-cabi.cc`, and as `ShimApi` in `src/shim_loader.rs`. The initializer
has no names, so two functions of the same type that change places, for
example `integer_node_get_min` and `integer_node_get_max`, still compile.

- Write the list once in the shim (an X-macro, or at least designated
  initializers) and generate the others from it.
- Give the table the same layout on every platform. Now some fields exist
  only on Windows or only elsewhere, in the middle of the table. A function
  that a platform lacks should be a null pointer.
- Export only `pylon_shim_get_api()` and `pylon_cabi_build_info()`, and build
  with hidden visibility. The prototypes of the single functions and the list
  of exports in `build-windows-cross.sh` are then not needed.

### Functions to add

With the proposal above these need no new ABI version, but they are listed
here because they change the shim.

- The pixel type of a grab result. Without it a program has to read the
  `PixelFormat` node, which says what the camera is set to now and not what
  the frame is.
- The real size of the buffer of a grab result, see `buffer_size()` above.
- The number of images that were skipped.
- String nodes (`CStringParameter`), for example for `DeviceUserID`.
- Whether a node is readable and writable.
- Whether the device was removed.

### Require the build info

`pylon_cabi_build_info()` was added during ABI 1 as an optional symbol outside
the API table, so that shims built before it still load. In ABI 2:

- Every shim must provide it, and the loader must refuse a shim that does not.
- Decide whether it stays a separate symbol or moves into the API table. As a
  separate symbol it can be read before the ABI version is checked, so the
  error for a shim of the wrong ABI can say which shim it is. This argues for
  keeping it separate.
- Consider separate fields (pylon SDK version numbers, target, source
  revision) in place of one string that callers would have to parse.

### `ShimInfo::build_info` becomes `String`

It is `Option<String>` only because ABI 1 shims may lack the build info. This
is a change of the crate that goes with requiring the build info.

### One name for the entry point

The header declares both `pylon_cabi_get_api()` and `pylon_shim_get_api()`, and
both `pylon_cabi_api` and `pylon_shim_api`. Keep one of each. The function has
to be `pylon_shim_get_api()`, which every released crate looks up (see rule 3
of the policy), although the `pylon_cabi_` names match the library name.

### Names left from pylon-cxx

`pylon_cxx_free_str` and `pylon_cxx_free_ptr` still carry the prefix of the
crate this one is derived from. Rename them if the table is being changed
anyway.

## Not breaking, but related

These can go into a 0.1 release.

- `src/runtime.rs` is an old copy of `src/runtime_impl.rs`. It is not compiled,
  but it is in the published package. Delete it.
- In `InstantCamera`, the field `handle` is declared before `fd`, so with the
  `stream` feature the camera closes its file descriptor before tokio stops
  watching it. Declare `fd` first.
- `version()` initializes pylon and terminates it again if nothing else holds
  the runtime. `GetPylonVersion()` needs neither.
- CI only checks the formatting and that the tests compile. The unit tests and
  `tests/default_shim_path.rs` need no shim, so CI can run them. Add clippy and
  `cargo semver-checks`, too.
- A shim for tests: an API table that is written in Rust, keeps a list of the
  objects that exist, and fails a test when one is used after it was
  destroyed, destroyed twice, or never destroyed. The crate can then be tested
  in CI without pylon, including the order in which objects are destroyed.
- A test of the layout: the header is plain C and needs no pylon, so CI can
  compile it and compare `sizeof` and `offsetof` of the table with
  `ShimApi`.
- A table in the header that says, for every pointer a function gives out, who
  destroys it and what makes it invalid. The row for a parameter would have
  read "invalid when the camera is destroyed", which is the rule the crate did
  not have.
- The shim's source has no export annotations. The Windows build lists the
  exported functions by hand in `libpylon-cabi/build-windows-cross.sh`, so a new
  optional symbol is easily forgotten there. Add an export macro
  (`__declspec(dllexport)` on Windows, default visibility elsewhere) to the
  exported functions.
