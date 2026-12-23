use std::path::PathBuf;

use getset::Getters;
use typed_builder::TypedBuilder;

use crate::{
    config::{DeclaredPorts, FieldEdit, ProcessField, StartAfter},
    process::{ProcessIcon, ReadyCheck, RestartPolicy, StopSignal},
    value::{CommandLine, Description, EnvName, EnvValue, StopGrace},
};

/// What `muster set` changes on one process. Every field left unset keeps the
/// process's current value.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct ProcessChange {
    /// A new command.
    #[builder(default)]
    command: Option<CommandLine>,
    /// An edit to the working directory.
    #[builder(default)]
    working_dir: FieldEdit<PathBuf>,
    /// An edit to the description.
    #[builder(default)]
    description: FieldEdit<Description>,
    /// An edit to the icon.
    #[builder(default)]
    icon: FieldEdit<ProcessIcon>,
    /// Variables to add or replace.
    #[builder(default)]
    set_env: Vec<(EnvName, EnvValue)>,
    /// Variables to remove, applied after `set_env`.
    #[builder(default)]
    unset_env: Vec<EnvName>,
    /// A new autostart flag.
    #[builder(default)]
    autostart: Option<bool>,
    /// A new restart policy.
    #[builder(default)]
    restart: Option<RestartPolicy>,
    /// A new graceful stop signal.
    #[builder(default)]
    stop_signal: Option<StopSignal>,
    /// A new grace period before force-kill.
    #[builder(default)]
    stop_grace: Option<StopGrace>,
    /// An edit to the readiness check.
    #[builder(default)]
    ready: FieldEdit<ReadyCheck>,
    /// The ports it listens on, replacing the set; an empty set clears it.
    #[builder(default)]
    ports: Option<DeclaredPorts>,
    /// The processes it starts after, replacing the list; an empty list
    /// clears it.
    #[builder(default)]
    after: Option<StartAfter>,
}

impl ProcessChange {
    /// Whether this change leaves every field as it is.
    pub fn is_empty(&self) -> bool {
        self.fields().is_empty()
    }

    /// The fields this change edits, in definition order.
    pub fn fields(&self) -> Vec<ProcessField> {
        [
            (self.command.is_some(), ProcessField::Command),
            (!self.working_dir.is_keep(), ProcessField::WorkingDir),
            (!self.description.is_keep(), ProcessField::Description),
            (!self.icon.is_keep(), ProcessField::Icon),
            (
                !self.set_env.is_empty() || !self.unset_env.is_empty(),
                ProcessField::Environment,
            ),
            (self.autostart.is_some(), ProcessField::Autostart),
            (self.restart.is_some(), ProcessField::Restart),
            (self.stop_signal.is_some(), ProcessField::StopSignal),
            (self.stop_grace.is_some(), ProcessField::StopGrace),
            (!self.ready.is_keep(), ProcessField::Ready),
            (self.ports.is_some(), ProcessField::Ports),
            (self.after.is_some(), ProcessField::After),
        ]
        .into_iter()
        .filter_map(|(edited, field)| edited.then_some(field))
        .collect()
    }

    /// Whether a running process only takes this change when it next starts:
    /// a new command, working directory, environment, stop policy or
    /// readiness check. A description, icon, autostart, restart policy,
    /// ports or start order need no restart.
    pub fn needs_restart(&self) -> bool {
        self.command.is_some()
            || !self.working_dir.is_keep()
            || !self.set_env.is_empty()
            || !self.unset_env.is_empty()
            || self.stop_signal.is_some()
            || self.stop_grace.is_some()
            || !self.ready.is_keep()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::{LocalPort, ProcessName};

    /// An icon edit names the icon field, sets or clears it, and needs no
    /// restart.
    #[test]
    fn an_icon_edit_names_the_icon_field_and_needs_no_restart() {
        for edit in [FieldEdit::Set(ProcessIcon::Vite), FieldEdit::Clear] {
            let change = ProcessChange::builder().icon(edit).build();

            assert_eq!(change.fields(), [ProcessField::Icon]);
            assert!(!change.is_empty());
            assert!(!change.needs_restart());
        }
    }

    #[test]
    fn empty_only_when_nothing_changes() {
        assert!(ProcessChange::builder().build().is_empty());
        assert!(
            !ProcessChange::builder()
                .description(FieldEdit::Clear)
                .build()
                .is_empty()
        );
        assert!(
            !ProcessChange::builder()
                .unset_env(vec![EnvName::try_new("PORT").unwrap()])
                .build()
                .is_empty()
        );
        assert!(
            !ProcessChange::builder()
                .ready(FieldEdit::Clear)
                .build()
                .is_empty()
        );
    }

    /// A change names each field it edits once, environment sets and unsets
    /// as one field.
    #[test]
    fn a_change_names_the_fields_it_edits() {
        let change = ProcessChange::builder()
            .command(Some(CommandLine::try_new("npm start").unwrap()))
            .working_dir(FieldEdit::Clear)
            .set_env(vec![(
                EnvName::try_new("PORT").unwrap(),
                EnvValue::try_new("1").unwrap(),
            )])
            .unset_env(vec![EnvName::try_new("HOST").unwrap()])
            .restart(Some(RestartPolicy::Always))
            .build();

        assert_eq!(change.fields(), [
            ProcessField::Command,
            ProcessField::WorkingDir,
            ProcessField::Environment,
            ProcessField::Restart,
        ]);
        assert!(ProcessChange::builder().build().fields().is_empty());
    }

    /// Ports are checked before each launch, so changing them restarts
    /// nothing, and the change names only the ports field.
    #[test]
    fn a_ports_change_needs_no_restart_and_names_the_ports_field() {
        let change = ProcessChange::builder()
            .ports(Some(
                DeclaredPorts::of([LocalPort::try_new(3000).unwrap()]).unwrap(),
            ))
            .build();

        assert!(!change.needs_restart());
        assert!(!change.is_empty());
        assert_eq!(change.fields(), [ProcessField::Ports]);
        assert_eq!(
            ProcessChange::builder()
                .ports(Some(DeclaredPorts::default()))
                .build()
                .fields(),
            [ProcessField::Ports],
            "clearing the ports is a change too"
        );
    }

    /// The start order is read only when the process next starts, so a
    /// change to it restarts nothing, and clearing it is a change too.
    #[test]
    fn an_after_change_needs_no_restart_and_names_the_after_field() {
        let after = StartAfter::listed([ProcessName::try_new("db").unwrap()]).unwrap();
        for edit in [after, StartAfter::default()] {
            let change = ProcessChange::builder().after(Some(edit)).build();

            assert!(!change.needs_restart());
            assert_eq!(change.fields(), [ProcessField::After]);
        }
    }

    /// What a process reads at launch needs a restart; its description,
    /// autostart and restart policy do not.
    #[test]
    fn only_launch_fields_need_a_restart() {
        let unset = vec![EnvName::try_new("PORT").unwrap()];
        assert!(
            ProcessChange::builder()
                .unset_env(unset)
                .build()
                .needs_restart()
        );
        assert!(
            ProcessChange::builder()
                .working_dir(FieldEdit::Clear)
                .build()
                .needs_restart()
        );
        assert!(
            ProcessChange::builder()
                .ready(FieldEdit::Clear)
                .build()
                .needs_restart()
        );
        assert!(
            !ProcessChange::builder()
                .description(FieldEdit::Clear)
                .autostart(Some(true))
                .restart(Some(RestartPolicy::Always))
                .build()
                .needs_restart()
        );
    }
}
