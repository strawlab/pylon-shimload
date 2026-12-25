# Changes waiting for the next breaking release

Changes that cannot be made without breaking compatibility are collected here,
so that they are all made together when a breaking release happens. Two things
can break, and they are versioned separately:

- the shim ABI (`PYLON_CABI_VERSION` in `libpylon-cabi/include/libpylon-cabi.h`,
  `EXPECTED_CABI_VERSION` in `src/lib.rs`), which is at 1;
- the Rust API of the crate, which is at 0.1.

A new shim ABI makes every published shim unusable with the new crate, so new
shims have to be built and published for every platform before the crate is
released.

When an item is done, remove it from this file.

## Shim ABI 2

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

### Export symbols explicitly

The source has no export annotations and the repository has no recipe for the
Windows build. Once the build info is required, a shim that does not export it
no longer loads. Add an export macro (`__declspec(dllexport)` on Windows,
default visibility elsewhere) to the exported functions, and put the Windows
build in the repository.

### One name for the entry point

The header declares both `pylon_cabi_get_api()` and `pylon_shim_get_api()`,
and both `pylon_cabi_api` and `pylon_shim_api`. The loader uses
`pylon_shim_get_api`. Keep one of each. The `pylon_cabi_` names match the
library name.

### Names left from pylon-cxx

`pylon_cxx_free_str` and `pylon_cxx_free_ptr` still carry the prefix of the
crate this one is derived from. Rename them if the table is being changed
anyway.

## Crate 0.2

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

### `ShimInfo::build_info` becomes `String`

It is `Option<String>` only because ABI 1 shims may lack the build info. This
goes with requiring the build info in ABI 2.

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

## Not breaking, but related

- A `GrabResult` does not keep the pylon runtime alive, as `InstantCamera` and
  `DeviceInfo` do, so it can be destroyed after the runtime was terminated. No
  crash was seen from this, but it should hold a runtime lease, too.
- The loader checks the table size before the ABI version. A shim of an older
  ABI with a smaller table is therefore reported as "table too small" and not
  as "incompatible ABI version". Checking the version first can be done at any
  time.
