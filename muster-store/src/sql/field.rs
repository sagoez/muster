//! The values columns hold, converted to and from the domain's, each failure
//! naming the stored value it is about.

use std::{fmt::Display, time::Duration};

use muster_domain::{
    config::ConfigError,
    coordination::Author,
    value::{EpochSeconds, PositiveDuration, StopGrace},
};

use crate::state::refusal::Refusal;

/// Nanoseconds in a millisecond, for rounding a stored duration up.
const NANOS_PER_MILLI: u128 = 1_000_000;

/// What a stored author is called in a refusal.
pub(crate) const AUTHOR: &str = "author";

/// Why a stored value that does not read as its type is refused.
pub(crate) const OUT_OF_FORM: &str = "it is not in the form muster writes";

/// What a stored value is called in a refusal.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Field<'a>(pub(crate) &'a str);

impl Field<'_> {
    /// The error for a stored value the domain refuses, saying why in words:
    /// the row was edited by hand or written by a different muster.
    pub(crate) fn corrupt(self, reason: impl Display) -> ConfigError {
        ConfigError::CorruptRow {
            what: self.0.to_string(),
            reason: reason.to_string(),
        }
    }

    /// As [`Self::corrupt`], for a validator's `error`, whose own text names a
    /// Rust type: the reason is the plain sentence its [`Refusal`] reads as.
    pub(crate) fn refused(self, error: &impl Refusal) -> ConfigError {
        self.corrupt(error.reason())
    }

    /// What the text `stored` reads as through `read`, once it is seen to be
    /// just as muster writes it, since statements compare the stored text.
    ///
    /// # Errors
    /// Returns [`ConfigError::CorruptRow`] when it is not.
    pub(crate) fn as_written<T: AsRef<str>, E>(
        self,
        stored: &str,
        read: impl FnOnce(String) -> Result<T, E>,
    ) -> Result<T, ConfigError> {
        read(stored.to_string())
            .ok()
            .filter(|read| read.as_ref() == stored)
            .ok_or_else(|| self.corrupt(OUT_OF_FORM))
    }

    /// `value` as the integer SQLite stores.
    ///
    /// # Errors
    /// Returns [`ConfigError::TooLarge`] when it does not fit.
    pub(crate) fn integer(self, value: impl TryInto<i64>) -> Result<i64, ConfigError> {
        value.try_into().map_err(|_| ConfigError::TooLarge {
            what: self.0.to_string(),
        })
    }

    /// `duration` as whole milliseconds, rounded up so a positive duration
    /// never stores as zero.
    ///
    /// # Errors
    /// Returns [`ConfigError::TooLarge`] when it does not fit.
    pub(crate) fn millis(self, duration: Duration) -> Result<i64, ConfigError> {
        self.integer(duration.as_nanos().div_ceil(NANOS_PER_MILLI))
    }

    /// The duration a millisecond column holds.
    ///
    /// # Errors
    /// Returns [`ConfigError::CorruptRow`] when it is negative.
    pub(crate) fn duration(self, millis: i64) -> Result<Duration, ConfigError> {
        u64::try_from(millis)
            .map_err(|error| self.refused(&error))
            .map(Duration::from_millis)
    }

    /// The positive duration a millisecond column holds.
    ///
    /// # Errors
    /// Returns [`ConfigError::CorruptRow`] when it is not positive.
    pub(crate) fn positive(self, millis: i64) -> Result<PositiveDuration, ConfigError> {
        PositiveDuration::try_new(self.duration(millis)?).map_err(|error| self.refused(&error))
    }

    /// The stop grace a millisecond column holds.
    ///
    /// # Errors
    /// Returns [`ConfigError::CorruptRow`] when it is not a grace muster
    /// accepts.
    pub(crate) fn grace(self, millis: i64) -> Result<StopGrace, ConfigError> {
        StopGrace::try_new(self.duration(millis)?).map_err(|error| self.refused(&error))
    }

    /// The moment a seconds column holds.
    ///
    /// # Errors
    /// Returns [`ConfigError::CorruptRow`] when it is negative.
    pub(crate) fn epoch(self, secs: i64) -> Result<EpochSeconds, ConfigError> {
        u64::try_from(secs)
            .map(EpochSeconds::new)
            .map_err(|error| self.refused(&error))
    }

    /// The author a stored label names; a blank one is a corrupt row.
    ///
    /// # Errors
    /// Returns [`ConfigError::CorruptRow`] for a blank label.
    pub(crate) fn author(self, label: &str) -> Result<Author, ConfigError> {
        Author::from_label(label).map_err(|error| self.corrupt(error))
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::{
        process::StopSignal,
        value::{COMMAND_MAX_CHARS, CommandLine, EnvName, ProcessName},
    };

    use super::*;

    /// A sub-millisecond duration, such as a write time, is stored rounded
    /// up, never as zero, and a non-positive stored grace is refused.
    #[test]
    fn a_grace_rounds_up_to_whole_milliseconds() {
        let millis = |nanos| Field("grace").millis(Duration::from_nanos(nanos)).unwrap();

        assert_eq!(millis(1_500_000), 2);
        assert_eq!(millis(1), 1);
        assert_eq!(
            Field("grace").grace(5000).unwrap().into_inner(),
            Duration::from_secs(5)
        );
        assert!(Field("grace").grace(0).is_err());
        assert!(Field("grace").grace(-1).is_err());
        assert!(matches!(
            Field("grace").grace(3_600_001),
            Err(ConfigError::CorruptRow { .. })
        ));
        assert!(Field("timeout").positive(0).is_err());
    }

    /// A stored value a validator refuses reads as a sentence naming the
    /// field, never the validator's type or test.
    #[test]
    fn a_refused_value_reads_as_a_sentence_naming_the_field() {
        let reason = |error: ConfigError| error.to_string();

        assert_eq!(
            reason(Field("process name").refused(&ProcessName::try_new("  ").unwrap_err())),
            "stored process name is invalid: it is empty"
        );
        let unsafe_name =
            reason(Field("process name").refused(&ProcessName::try_new("a\u{7}").unwrap_err()));
        assert_eq!(
            unsafe_name,
            "stored process name is invalid: it holds a control or format character"
        );
        assert_eq!(
            reason(Field("variable name").refused(&EnvName::try_new("MUSTER_PORT").unwrap_err())),
            "stored variable name is invalid: it is empty, holds '=' or NUL, or starts with MUSTER_"
        );
        assert_eq!(
            reason(
                Field("default stop grace")
                    .refused(&StopGrace::try_new(Duration::from_micros(1500)).unwrap_err())
            ),
            "stored default stop grace is invalid: it is not a positive whole number of \
             milliseconds up to the longest grace"
        );
        assert_eq!(
            reason(
                Field("command")
                    .refused(&CommandLine::try_new("x".repeat(COMMAND_MAX_CHARS + 1)).unwrap_err())
            ),
            "stored command is invalid: it is longer than muster allows"
        );
        assert_eq!(
            reason(Field("lock count").refused(&usize::try_from(-1_i64).unwrap_err())),
            "stored lock count is invalid: it is out of range"
        );
        let signal =
            reason(Field("stop signal").refused(&"nope".parse::<StopSignal>().unwrap_err()));
        assert_eq!(
            signal,
            "stored stop signal is invalid: it is not one muster knows"
        );
        for text in [&unsafe_name, &signal] {
            assert!(
                !text.contains("predicate") && !text.contains("Matching"),
                "{text}"
            );
        }
    }

    /// A duration too long for a millisecond column is refused, never
    /// wrapped.
    #[test]
    fn a_duration_too_large_to_store_is_refused() {
        assert!(matches!(
            Field("timeout").millis(Duration::MAX),
            Err(ConfigError::TooLarge { .. })
        ));
        assert!(matches!(
            Field("size").integer(u64::MAX),
            Err(ConfigError::TooLarge { .. })
        ));
    }
}
