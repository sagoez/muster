use std::time::Duration;

use muster_domain::{
    config::ConfigError,
    value::{IdleStop, PositiveDuration},
};
use strum::{Display, EnumString};

use crate::{sql::Field, state::idle_stop_refusal::IdleStopRefusal};

/// An idle stop, as its errors name it.
pub(super) const IDLE_STOP: &str = "idle stop";

/// How an idle stop is stored: the `idle_stop_kind` column of the settings
/// row and a project's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumString)]
#[strum(serialize_all = "kebab-case")]
pub(super) enum IdleStopKind {
    /// Stops once the project has been empty for `idle_stop_ms`.
    After,
    /// Never stops for being empty.
    Never,
}

impl IdleStopKind {
    /// The `idle_stop_kind` and `idle_stop_ms` columns `idle_stop` is stored as,
    /// in the settings row and a project's row alike.
    ///
    /// # Errors
    /// Returns [`ConfigError::TooLarge`] for a duration too long to store.
    pub(super) fn columns(idle_stop: &IdleStop) -> Result<(Self, Option<i64>), ConfigError> {
        match idle_stop {
            IdleStop::After(duration) => Ok((
                Self::After,
                Some(Field(IDLE_STOP).millis(duration.into_inner())?),
            )),
            IdleStop::Never => Ok((Self::Never, None)),
        }
    }

    /// The idle stop the `idle_stop_kind` and `idle_stop_ms` columns hold.
    ///
    /// # Errors
    /// Returns [`IdleStopRefusal::Mismatched`] for an unknown kind or milliseconds
    /// that do not match the kind, and [`IdleStopRefusal::NotPositive`] for a
    /// duration that is not positive.
    pub(super) fn idle_stop(kind: &str, millis: Option<i64>) -> Result<IdleStop, IdleStopRefusal> {
        let kind = kind
            .parse::<Self>()
            .map_err(|_| IdleStopRefusal::Mismatched)?;
        match (kind, millis) {
            (Self::After, Some(millis)) => u64::try_from(millis)
                .ok()
                .and_then(|millis| PositiveDuration::try_new(Duration::from_millis(millis)).ok())
                .map(IdleStop::After)
                .ok_or(IdleStopRefusal::NotPositive),
            (Self::Never, None) => Ok(IdleStop::Never),
            _ => Err(IdleStopRefusal::Mismatched),
        }
    }
}
