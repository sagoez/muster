use getset::Getters;
use muster_domain::{
    occupancy::ShellId,
    value::{ProcessName, ProjectName},
};
use typed_builder::TypedBuilder;

/// A launch a shell's entering of a project began.
#[derive(Debug, Getters, TypedBuilder)]
#[getset(get = "pub(crate)")]
pub(crate) struct EnteredLaunch {
    /// The shell that entered.
    shell: ShellId,
    /// The project it entered.
    project: ProjectName,
    /// The process launched.
    name: ProcessName,
}
