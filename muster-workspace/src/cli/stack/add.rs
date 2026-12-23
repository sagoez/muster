//! `muster add`: a new process in a project, registering the folder first
//! when it is not one. Nothing is started.

use getset::Getters;
use muster_client::{DefinitionView, ProjectIdentityView, WorkingDirPlace};
use muster_domain::{
    config::{Environment, ProcessDraft},
    coordination::Author,
    value::{Description, ProcessName},
};
use serde::Serialize;
use typed_builder::TypedBuilder;

use crate::cli::{
    command_line::{CommandName, invocation::Invocation},
    failure::error::CliError,
    project::registration::Registration,
    rows::{report::Report, row::Row, row_kind::RowKind},
    stack::{add_args::AddArgs, command_words::CommandWords},
    status::Title,
};

/// Opens the line naming the added process.
const ADDED: &str = "added";
/// Between a name and what follows it on a line.
const GAP: &str = "  ";
/// Opens the hint for a process that autostarts, before `muster up`.
const AUTOSTART_ON: &str = "autostart on:";
/// Follows the command in a start hint.
const STARTS_IT: &str = "starts it";

/// What `muster add` did, as `--json` shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct AddView {
    /// The project it was added to.
    project: ProjectIdentityView,
    /// The project, when this add registered it: present only then, as on
    /// every command and tool that may register one.
    #[serde(skip_serializing_if = "Option::is_none")]
    registered: Option<ProjectIdentityView>,
    /// The process as stored, defaults filled in.
    process: DefinitionView,
}

impl AddView {
    /// How the added process gets started.
    fn start_hint(&self) -> String {
        let process = self.process();
        if process.autostart() {
            format!(
                "{AUTOSTART_ON} `{}` {STARTS_IT}",
                CommandName::Up.invocation()
            )
        } else {
            format!(
                "`{} {}` {STARTS_IT}",
                CommandName::Start.invocation(),
                process.name().shell_quoted()
            )
        }
    }
}

impl AddArgs {
    /// Adds the process these define to the project the invocation resolves
    /// to, registering that folder when it is not a project yet.
    ///
    /// # Errors
    /// Returns [`CliError::ProcessNameTaken`] for a name the project already
    /// has, or the [`CliError`] of a name, command, folder or variable that is
    /// not usable.
    pub fn add_to(self, invocation: &Invocation<'_>) -> Result<AddView, CliError> {
        let store = invocation.store()?;
        let target = invocation.registering_target(store.as_ref())?;
        let root = target.root().clone();
        let name = ProcessName::try_new(self.name().clone())
            .map_err(|error| CliError::invalid_name(self.name(), error))?;
        let command = CommandWords(self.command()).command_line()?;
        let working_dir = match self.cwd() {
            Some(dir) => WorkingDirPlace::of(&root, &invocation.in_cwd(dir)?)?.stored(),
            None => None,
        };
        let description = self
            .description()
            .clone()
            .map(|text| {
                Description::try_new(text.as_str())
                    .map_err(|error| CliError::description(&text, &error))
            })
            .transpose()?;
        let environment = Environment::of(self.flags().environment()?);
        let draft = ProcessDraft::builder()
            .name(name)
            .command(command)
            .working_dir(working_dir)
            .description(description)
            .icon(self.icon())
            .environment(environment)
            .autostart(self.flags().autostart())
            .restart(self.flags().restart())
            .stop_signal(self.flags().stop_signal())
            .stop_grace(self.flags().stop_grace())
            .ready(self.flags().ready()?)
            .ports(self.flags().ports()?.unwrap_or_default())
            .after(self.flags().after()?.unwrap_or_default())
            .build();
        let (registration, spec) = invocation
            .editor(store.as_ref())
            .add(&root, draft, &Author::human())
            .map_err(|error| CliError::adding(error, target.name(), ""))?;
        let project = ProjectIdentityView::from(registration.project());
        Ok(AddView::builder()
            .registered(registration.newly_registered().then(|| project.clone()))
            .project(project)
            .process(DefinitionView::from(&spec))
            .build())
    }
}

/// The process added, the project registered when it was new, and how to
/// start it.
impl From<&AddView> for Report {
    fn from(view: &AddView) -> Self {
        let process = view.process();
        let mut rows = vec![Row::unlabeled(
            RowKind::Ok,
            format!("{ADDED} {}{GAP}{}", process.name(), process.command()),
        )];
        if let Some(registered) = view.registered() {
            rows.push(Registration::Done.row(registered));
        }
        rows.push(Row::unlabeled(RowKind::Dim, view.start_hint()));
        Self::new(
            Title::of_command(CommandName::Add, view.project().name()),
            rows,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, time::Duration};

    use muster_domain::{
        config::ProcessSpec,
        process::{RestartPolicy, StopPolicy, StopSignal},
        project::Project,
        value::{CommandLine, ProjectName, ProjectRoot, StopGrace},
    };

    use super::*;
    use crate::cli::rows::report::plain;

    /// What adding `web` to a new project `shop` reports.
    fn view(autostart: bool, registered: bool) -> AddView {
        let spec = ProcessSpec::builder()
            .name(ProcessName::try_new("web").unwrap())
            .command(CommandLine::try_new("npm run dev").unwrap())
            .environment(Environment::empty())
            .autostart(autostart)
            .restart(RestartPolicy::Never)
            .stop(
                StopPolicy::builder()
                    .signal(StopSignal::Terminate)
                    .grace_period(StopGrace::try_new(Duration::from_secs(5)).unwrap())
                    .build(),
            )
            .build();
        let project = Project::builder()
            .root(ProjectRoot::try_new(PathBuf::from("/home/me/shop")).unwrap())
            .name(ProjectName::try_new("shop").unwrap())
            .build();
        let identity = ProjectIdentityView::from(&project);
        AddView::builder()
            .registered(registered.then(|| identity.clone()))
            .project(identity)
            .process(DefinitionView::from(&spec))
            .build()
    }

    /// The first add registers the project and says so with a done mark,
    /// as the add itself; a later one does not. The hint follows autostart.
    #[test]
    fn an_add_reports_the_process_the_project_and_how_to_start_it() {
        let first = Report::from(&view(false, true));
        assert_eq!(first.title(), "muster add · shop");
        assert_eq!(
            plain(&first),
            "◇ added web  npm run dev\n◇ registered project shop  /home/me/shop\n`muster start 'web'` starts it"
        );
        assert_eq!(
            plain(&Report::from(&view(true, false))),
            "◇ added web  npm run dev\nautostart on: `muster up` starts it"
        );
    }

    /// The JSON names the project, the definition, and the project again as
    /// `registered`, the shape every registering command and tool shares,
    /// only when the add registered it.
    #[test]
    fn an_add_reads_as_documented_json() {
        let value = serde_json::to_value(view(false, true)).unwrap();

        let shop = serde_json::json!({"name": "shop", "root": "/home/me/shop"});
        assert_eq!(value["project"], shop);
        assert_eq!(value["registered"], shop);
        assert_eq!(value["process"]["stop"]["grace"], 5.0);
        let later = serde_json::to_value(view(false, false)).unwrap();
        assert!(later.get("registered").is_none(), "{later}");
    }
}
