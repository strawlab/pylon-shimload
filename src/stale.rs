//! Detects the use of a parameter node whose node map is gone.
//!
//! A parameter refers to a node in a node map, which belongs to a camera or to
//! a grab result. The node types of this crate do not borrow from the node
//! map, so the compiler lets a node live longer than it. Using the node would
//! then read freed memory. To prevent this, the owner of the node map has an
//! [`Epoch`], which it ends before the node map is destroyed, and every
//! parameter is [`Tied`] to the epoch it was made in.
//!
//! This is a check at run time of a rule that the compiler could check. The
//! next breaking release gives the node types a lifetime, and this module can
//! then be removed. See `docs/breaking-changes.md`.

use std::ops::Deref;
use std::sync::{Arc, RwLock, RwLockReadGuard};

use crate::{PylonError, PylonResult};

/// The time during which the node maps of one camera or grab result exist.
///
/// The number counts how often they were destroyed.
pub(crate) struct Epoch(Arc<RwLock<u64>>);

impl Epoch {
    pub(crate) fn new() -> Self {
        Epoch(Arc::new(RwLock::new(0)))
    }

    /// Makes everything that is tied to this epoch unusable. This must be
    /// called before the node maps are destroyed.
    ///
    /// The owner can be on another thread than its nodes. If a node is in use
    /// there, this waits until that is done.
    pub(crate) fn end(&self) {
        let mut count = self.0.write().unwrap_or_else(|e| e.into_inner());
        *count = count.wrapping_add(1);
    }

    /// Ties `value` to the current epoch.
    pub(crate) fn tie<T>(&self, value: T) -> Tied<T> {
        let made_in = *self.0.read().unwrap_or_else(|e| e.into_inner());
        Tied {
            value,
            epoch: Arc::clone(&self.0),
            made_in,
        }
    }
}

/// A value that can be used only in the epoch it was made in.
pub(crate) struct Tied<T> {
    value: T,
    epoch: Arc<RwLock<u64>>,
    made_in: u64,
}

impl<T> Tied<T> {
    /// Gives access to the value, or returns [`PylonError::StaleNode`] if its
    /// epoch has ended. The epoch cannot end while the result exists.
    pub(crate) fn live(&self) -> PylonResult<Live<'_, T>> {
        let now = self.epoch.read().unwrap_or_else(|e| e.into_inner());
        if *now != self.made_in {
            return Err(PylonError::StaleNode);
        }
        Ok(Live {
            value: &self.value,
            _epoch: now,
        })
    }
}

/// Access to a [`Tied`] value. While this exists, its epoch does not end.
pub(crate) struct Live<'a, T> {
    value: &'a T,
    _epoch: RwLockReadGuard<'a, u64>,
}

impl<T> Deref for Live<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_stale<T>(tied: &Tied<T>) -> bool {
        matches!(tied.live(), Err(PylonError::StaleNode))
    }

    #[test]
    fn value_is_usable_until_its_epoch_ends() {
        let epoch = Epoch::new();
        let first = epoch.tie(1);
        assert_eq!(*first.live().unwrap(), 1);

        epoch.end();
        assert!(is_stale(&first));

        // What is made after the end belongs to the next epoch.
        let second = epoch.tie(2);
        assert_eq!(*second.live().unwrap(), 2);
        assert!(is_stale(&first));
    }

    #[test]
    fn value_is_stale_after_its_owner_is_dropped() {
        let epoch = Epoch::new();
        let tied = epoch.tie(1);
        // This is what the owner does when it is dropped.
        epoch.end();
        drop(epoch);
        assert!(is_stale(&tied));
    }

    #[test]
    fn epoch_does_not_end_while_a_value_is_in_use() {
        let epoch = Epoch::new();
        let tied = epoch.tie(1);
        let live = tied.live().unwrap();
        std::thread::scope(|scope| {
            let ender = scope.spawn(|| epoch.end());
            std::thread::sleep(std::time::Duration::from_millis(50));
            assert!(!ender.is_finished());
            assert_eq!(*live, 1);
            drop(live);
            ender.join().unwrap();
        });
        assert!(is_stale(&tied));
    }
}
