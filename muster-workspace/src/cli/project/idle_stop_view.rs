use getset::{CopyGetters, Getters};
use muster_client::ProjectIdentityView;
use muster_domain::value::IdleStop;
use serde::Serialize;
use typed_builder::TypedBuilder;

use super::idle_stop_source::IdleStopSource;
use crate::cli::{
    command_line::CommandName,
    rows::{report::Report, row::Row, row_kind::RowKind},
};

/// Names a project's idle stop in its rows.
pub(super) const IDLE_STOP_LABEL: &str = "idle-stop";
/// Says a project's idle stop is the setting's, before the setting's value.
const FOLLOWS_SETTING: &str = "follows the setting";

/// A project's idle stop after `muster projects set`, as `--json` prints it:
/// the value in effect and whether it is the project's own or the setting's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Getters, CopyGetters, TypedBuilder)]
pub struct IdleStopView {
    /// The project.
    #[getset(get = "pub")]
    project: ProjectIdentityView,
    /// The idle stop in effect: whole seconds in JSON, or null for never.
    #[serde(with = "muster_client::idle_stop_seconds")]
    #[getset(get_copy = "pub")]
    idle_stop: IdleStop,
    /// Where it comes from.
    #[getset(get_copy = "pub")]
    source: IdleStopSource,
}

/// The framed line `projects set` prints: `shop idle-stop 10m`, or `shop
/// idle-stop follows the setting (30m)`.
impl From<&IdleStopView> for Report {
    fn from(view: &IdleStopView) -> Self {
        let value = match view.source {
            IdleStopSource::Project => view.idle_stop.to_string(),
            IdleStopSource::Setting => format!("{FOLLOWS_SETTING} ({})", view.idle_stop),
        };
        Self::new(CommandName::Projects.invocation(), vec![Row::unlabeled(
            RowKind::Ok,
            format!("{} {IDLE_STOP_LABEL} {value}", view.project.name()),
        )])
    }
}
