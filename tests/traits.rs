//! Check the public API from a downstream crate, including negative bounds.
use pylon_shimload::{runtime::RuntimeGuard, *};
use static_assertions::{assert_impl_all, assert_not_impl_any};
use std::fmt::Debug;
use std::hash::Hash;

assert_impl_all!(InstantCamera: Send, Sync, Unpin, Debug);
assert_not_impl_any!(InstantCamera: Clone);
assert_impl_all!(DeviceInfo: Send, Sync, Unpin, Debug, Clone);
assert_impl_all!(RuntimeGuard: Send, Sync, Unpin, Debug);
assert_not_impl_any!(RuntimeGuard: Clone);
assert_impl_all!(GrabResult: Send, Unpin, Debug);
assert_not_impl_any!(GrabResult: Sync, Clone);

#[cfg(feature = "stream")]
assert_impl_all!(GrabStream<'static>: Send, Unpin, Debug);
#[cfg(feature = "stream")]
assert_not_impl_any!(GrabStream<'static>: Sync, Clone);

assert_impl_all!(NodeMap<'static>: Copy, Debug, Unpin);
assert_not_impl_any!(NodeMap<'static>: Send, Sync);
macro_rules! check_nodes {
    ($($node:ident),*) => {$(
        assert_impl_all!($node<'static>: Clone, Debug, Unpin);
        assert_not_impl_any!($node<'static>: Send, Sync);
    )*};
}
check_nodes!(
    BooleanNode,
    IntegerNode,
    FloatNode,
    EnumNode,
    StringNode,
    CommandNode
);

assert_impl_all!(GrabOptions: Send, Sync, Unpin, Clone, Debug, Default, Eq, Hash);
assert_impl_all!(ShimConfig: Send, Sync, Unpin, Clone, Debug, Default);
assert_impl_all!(ShimInfo: Send, Sync, Unpin, Clone, Debug);
assert_impl_all!(PylonVersion: Send, Sync, Unpin, Copy, Debug, Ord, Hash);
assert_impl_all!(GrabStrategy: Send, Sync, Unpin, Copy, Debug, Eq, Hash);
assert_impl_all!(TimeoutHandling: Send, Sync, Unpin, Copy, Debug, Eq, Hash);
assert_impl_all!(SfncVersion: Send, Sync, Unpin, Copy, Debug, Eq, Hash);
assert_impl_all!(ErrorKind: Send, Sync, Unpin, Copy, Debug, Eq, Hash);
assert_impl_all!(PylonError: Send, Sync, Unpin, Clone, std::error::Error);
assert_impl_all!(ShimError: Send, Sync, Unpin, Clone, std::error::Error);
