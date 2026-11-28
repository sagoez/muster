use std::time::Duration;

/// An hour, the unit a window of time is written in.
pub const ONE_HOUR: Duration = Duration::from_secs(60 * 60);
/// A day, the unit a retention is written in.
pub const ONE_DAY: Duration = Duration::from_secs(24 * ONE_HOUR.as_secs());

/// How many whole `unit`s `span` holds.
#[must_use]
pub const fn whole(span: Duration, unit: Duration) -> u64 {
    span.as_secs() / unit.as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A span counts in whole units, a part unit dropped.
    #[test]
    fn a_span_counts_whole_units() {
        assert_eq!(whole(ONE_DAY, ONE_HOUR), 24);
        assert_eq!(whole(ONE_DAY + ONE_HOUR, ONE_DAY), 1);
    }
}
