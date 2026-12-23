use getset::{CopyGetters, Getters};
use serde::Serialize;

use super::{probe::Probe, probe_outcome::ProbeOutcome};
use crate::cli::{
    command_line::CommandName,
    rows::{report::Report, row::Row},
};

/// What `muster doctor --json` prints: every probe, and whether one failed.
#[derive(Debug, Serialize, Getters, CopyGetters)]
pub struct DoctorView<'a> {
    /// The probes, in the order they ran.
    #[getset(get = "pub")]
    checks: &'a [Probe],
    /// Whether any failed, which makes the command exit non-zero.
    #[getset(get_copy = "pub")]
    failed: bool,
}

impl<'a> DoctorView<'a> {
    /// What `checks` came to; a warning fails nothing.
    pub fn of(checks: &'a [Probe]) -> Self {
        Self {
            checks,
            failed: checks
                .iter()
                .any(|probe| probe.outcome() == ProbeOutcome::Fail),
        }
    }
}

impl From<&DoctorView<'_>> for Report {
    /// One labeled row per probe, closed by a summary counting outcomes
    /// (shown in the interactive layout only), and failed when a probe
    /// failed.
    fn from(view: &DoctorView<'_>) -> Self {
        Self::new(
            CommandName::Doctor.invocation(),
            view.checks.iter().map(Row::from).collect(),
        )
        .with_tally()
        .with_failure(view.failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{diagnose::doctor_check::DoctorCheck, rows::row_kind::RowKind};

    /// The doctor report maps probes to labeled rows and counts the summary.
    #[test]
    fn doctor_report_maps_probes_and_summarizes() {
        let probes = vec![
            Probe::ok(DoctorCheck::Database, "fine"),
            Probe::warn(DoctorCheck::Completions, "not registered"),
        ];

        let report = Report::from(&DoctorView::of(&probes));

        assert_eq!(report.rows().len(), 2);
        assert_eq!(report.rows()[0].kind(), RowKind::Ok);
        assert_eq!(report.rows()[0].label().as_deref(), Some("database"));
        assert_eq!(report.rows()[1].kind(), RowKind::Hint);
        assert_eq!(report.summary().as_deref(), Some("1 ok · 1 hint"));
    }

    /// `--json` names each check and outcome in kebab case and says whether
    /// one failed.
    #[test]
    fn the_json_names_checks_and_outcomes() {
        let probes = vec![
            Probe::ok(DoctorCheck::ThisFolder, "here"),
            Probe::fail(DoctorCheck::OldFiles, "bad"),
        ];
        let view = DoctorView::of(&probes);

        assert_eq!(
            serde_json::to_value(&view).unwrap(),
            serde_json::json!({
                "checks": [
                    {"check": "this-folder", "outcome": "ok", "detail": "here"},
                    {"check": "old-files", "outcome": "fail", "detail": "bad"},
                ],
                "failed": true,
            })
        );
    }
}
