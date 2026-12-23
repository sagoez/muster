//! Values a statement binds as an integer, whatever their size.

use muster_domain::value::{EpochNanos, EpochSeconds};

/// A value SQLite binds as an integer, held at the largest it can store.
pub(crate) trait BindInteger {
    /// The integer bound.
    fn bound(self) -> i64;
}

impl BindInteger for EpochSeconds {
    fn bound(self) -> i64 {
        i64::try_from(self.into_inner()).unwrap_or(i64::MAX)
    }
}

impl BindInteger for EpochNanos {
    fn bound(self) -> i64 {
        i64::try_from(self.into_inner()).unwrap_or(i64::MAX)
    }
}

/// A count, such as a `LIMIT`, past any table when it is held.
impl BindInteger for usize {
    fn bound(self) -> i64 {
        i64::try_from(self).unwrap_or(i64::MAX)
    }
}
