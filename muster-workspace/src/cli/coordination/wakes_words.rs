use strum::Display;

/// The words `muster wakes` prints around what it lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display)]
pub(crate) enum WakesWords {
    /// Printed when no wake was recorded.
    #[strum(serialize = "no wakes recorded yet")]
    NoWakes,
    /// Joins how far a wake got to why the user was told instead.
    #[strum(serialize = " because ")]
    Because,
    /// Marks a wake the service retried.
    #[strum(serialize = " (retry)")]
    Retry,
}
