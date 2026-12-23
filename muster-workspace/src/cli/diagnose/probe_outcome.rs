use serde::Serialize;

use crate::cli::rows::row_kind::RowKind;

/// Severity of a probe result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProbeOutcome {
    /// Healthy.
    Ok,
    /// Advisory; does not fail the doctor run.
    Warn,
    /// Broken; the doctor run exits non-zero.
    Fail,
}

impl From<ProbeOutcome> for RowKind {
    fn from(outcome: ProbeOutcome) -> Self {
        match outcome {
            ProbeOutcome::Ok => Self::Ok,
            ProbeOutcome::Warn => Self::Hint,
            ProbeOutcome::Fail => Self::Fail,
        }
    }
}
