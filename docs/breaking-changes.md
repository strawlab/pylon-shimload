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
a node in the node map they came from, but do not borrow from it. A node can
therefore be used after its camera was dropped, which crashes in safe code:

```rust
let node = {
    let cam = create_first_device()?;
    cam.open()?;
    cam.node_map()?.integer_node("Width")?
};
node.value()?; // segmentation fault
```

The same holds for the nodes of `GrabResult::chunk_data_node_map()` once the
grab result is dropped or reused. Give the node types the lifetime of the node
map (`IntegerNode<'parent>`), so that the compiler refuses this. Using a node
after `InstantCamera::close()` is fine, it returns an error.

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

## Shim ABI 2

Nothing here is urgent. These changes come with a breaking release of the crate
after 0.2.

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

- A `GrabResult` does not keep the pylon runtime alive, as `InstantCamera` and
  `DeviceInfo` do, so it can be destroyed after the runtime was terminated. No
  crash was seen from this, but it should hold a runtime lease, too.
- The shim's source has no export annotations. The Windows build lists the
  exported functions by hand in `libpylon-cabi/build-windows-cross.sh`, so a new
  optional symbol is easily forgotten there. Add an export macro
  (`__declspec(dllexport)` on Windows, default visibility elsewhere) to the
  exported functions.
