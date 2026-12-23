use std::{
    fmt::{self, Display, Formatter},
    time::Duration,
};

/// Largest units an uptime or age is shown in: `1h 2m`, not `1h 2m 3s`.
const DURATION_UNITS: usize = 2;
/// Separates the units of a formatted duration.
const DURATION_UNIT_SEPARATOR: char = ' ';

/// A duration shown to the second, in its largest units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShortDuration(pub Duration);

impl Display for ShortDuration {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let whole = Duration::from_secs(self.0.as_secs());
        let units = humantime::format_duration(whole)
            .to_string()
            .split(DURATION_UNIT_SEPARATOR)
            .take(DURATION_UNITS)
            .collect::<Vec<_>>()
            .join(&DURATION_UNIT_SEPARATOR.to_string());
        f.write_str(&units)
    }
}
