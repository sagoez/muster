use getset::{CopyGetters, Getters};
use serde::Serialize;
use strum::EnumMessage;

use super::{doctor_check::DoctorCheck, probe_outcome::ProbeOutcome};
use crate::cli::rows::{row::Row, row_kind::RowKind};

/// One diagnostic line: what was probed, how it went, and the detail text.
#[derive(Debug, Serialize, Getters, CopyGetters)]
pub struct Probe {
    /// What was probed.
    #[getset(get_copy = "pub")]
    check: DoctorCheck,
    /// Severity of the result.
    #[getset(get_copy = "pub")]
    outcome: ProbeOutcome,
    /// Human detail for the line.
    #[getset(get = "pub")]
    detail: String,
}

impl Probe {
    /// `check` is healthy, as `detail` says.
    pub fn ok(check: DoctorCheck, detail: impl Into<String>) -> Self {
        Self::of(check, ProbeOutcome::Ok, detail)
    }

    /// `check` found something to know that breaks nothing.
    pub fn warn(check: DoctorCheck, detail: impl Into<String>) -> Self {
        Self::of(check, ProbeOutcome::Warn, detail)
    }

    /// `check` is broken.
    pub fn fail(check: DoctorCheck, detail: impl Into<String>) -> Self {
        Self::of(check, ProbeOutcome::Fail, detail)
    }

    /// `check` came to `outcome`, as `detail` says.
    pub fn of(check: DoctorCheck, outcome: ProbeOutcome, detail: impl Into<String>) -> Self {
        Self {
            check,
            outcome,
            detail: detail.into(),
        }
    }
}

impl From<&Probe> for Row {
    /// The probe as a report row: outcome glyph, bold label, detail.
    fn from(probe: &Probe) -> Self {
        Self::labeled(
            RowKind::from(probe.outcome),
            probe.check.get_message().unwrap_or_default(),
            probe.detail.clone(),
        )
    }
}
