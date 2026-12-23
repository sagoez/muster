//! `muster projects`: the registered projects, and changing one.

use std::path::Path;

use muster_client::resolve_project;
use muster_os::path::{expand_home, home_dir};

use super::{
    ending::{YES_FLAG, show},
    machine_wide::MachineWide,
};
use crate::cli::{
    command_line::invocation::Invocation,
    failure::error::CliError,
    present::{
        emit::{fail_command, fail_framed, finish_result, print_result, written},
        presenter::Presenter,
    },
    project::{
        idle_stop_override::IdleStopOverride,
        projects::{
            REMOVE_ASKED, REMOVE_QUESTION, add_project, addition_rows, idle_stop_rows, list,
            list_rows, removal_rows, remove, remove_unreadable, set_idle_stop, unreadable_named,
        },
        projects_command::ProjectsCommand,
    },
    status::output,
};

/// How `projects rm` ends when the person declined.
const NOTHING_REMOVED: &str = "nothing removed";
/// The command words of `muster projects rm`, for its title.
const PROJECTS_RM_WORDS: &str = "projects rm";
/// Why `projects rm` named no project.
const PROJECTS_RM_UNNAMED: &str =
    "name the project to remove, by name or folder, or with --project";
/// Why `projects add` refuses the global --project.
const PROJECTS_ADD_FLAGGED: &str = "`projects add` takes the folder to register as its \
                                    argument, such as `muster projects add ./docs`; --project \
                                    names a project, not a folder to register";
/// Why `projects rm` and `set` refuse a project named both ways.
const PROJECT_NAMED_TWICE: &str =
    "name the project once: either after the action or with --project, not both";

/// `muster projects`: the list, a folder registered with no process, or one
/// project changed, or stopped and forgotten.
pub(super) fn projects(invocation: &Invocation<'_>, command: Option<ProjectsCommand>, json: bool) {
    match command {
        None => {
            MachineWide::Projects.refuse_project(invocation, json);
            let listed = invocation
                .store()
                .and_then(|store| list(store.as_ref(), &invocation.cwd()?));
            match listed {
                Ok(listings) => {
                    print_result(json, &listings, |listings| show(&list_rows(listings)))
                },
                Err(error) => fail_command(json, &error),
            }
        },
        Some(ProjectsCommand::Add { folder }) => {
            let named = match invocation.project_flag() {
                Some(_) => Err(CliError::Usage(PROJECTS_ADD_FLAGGED.to_string())),
                None => Ok(folder),
            };
            let added = named.and_then(|named| {
                let store = invocation.store()?;
                let cwd = invocation.cwd()?;
                let folder = named.map_or_else(
                    || cwd.clone(),
                    |named| cwd.join(expand_home(Path::new(&named))),
                );
                add_project(
                    store.as_ref(),
                    &invocation.editor(store.as_ref()),
                    &folder,
                    home_dir().as_deref(),
                )
            });
            match added {
                Ok(addition) => {
                    print_result(json, &addition, |addition| show(&addition_rows(addition)))
                },
                Err(error) => fail_command(json, &error),
            }
        },
        Some(ProjectsCommand::Rm { project, yes }) => {
            match projects_operand(invocation, project).and_then(|named| {
                named.ok_or_else(|| CliError::Usage(PROJECTS_RM_UNNAMED.to_string()))
            }) {
                Ok(named) => remove_project(invocation, &named, yes, json),
                Err(error) => fail_command(json, &error),
            }
        },
        Some(ProjectsCommand::Set { project, idle_stop }) => {
            match projects_operand(invocation, project) {
                Ok(named) => set_project(invocation, named.as_deref(), idle_stop, json),
                Err(error) => fail_command(json, &error),
            }
        },
    }
}

/// The project a `projects` action names: its operand, or else the global
/// `--project`.
///
/// # Errors
/// Returns [`CliError::Usage`] when both name one, so neither is ignored.
fn projects_operand(
    invocation: &Invocation<'_>,
    operand: Option<String>,
) -> Result<Option<String>, CliError> {
    match (operand, invocation.project_flag()) {
        (Some(_), Some(_)) => Err(CliError::Usage(PROJECT_NAMED_TWICE.to_string())),
        (operand, flag) => Ok(operand.or_else(|| flag.map(str::to_string))),
    }
}

/// `muster projects set`: the project `named`, or the current one, given
/// the idle stop `choice` names.
fn set_project(
    invocation: &Invocation<'_>,
    named: Option<&str>,
    choice: IdleStopOverride,
    json: bool,
) {
    let presenter = Presenter::detect(json);
    let result = invocation.store().and_then(|store| {
        let project = match named {
            Some(named) => resolve_project(Some(named), None, &invocation.cwd()?, store.as_ref())?
                .registered()?,
            None => invocation.editing_project(store.as_ref())?,
        };
        set_idle_stop(
            store.as_ref(),
            &invocation.editor(store.as_ref()),
            &project,
            choice,
        )
    });
    match result {
        Ok(view) => print_result(json, &view, |view| {
            written(presenter.show(&idle_stop_rows(view)));
        }),
        Err(error) => fail_command(json, &error),
    }
}

/// `muster projects rm`: asks at a terminal, needs `--yes` elsewhere, then
/// stops the project's processes and forgets it. A project whose stored row
/// does not read is named by its folder and forgotten as it is.
fn remove_project(invocation: &Invocation<'_>, named: &str, yes: bool, json: bool) {
    let presenter = Presenter::detect(json);
    let prepared = invocation.store().and_then(|store| {
        let cwd = invocation.cwd()?;
        let target = match unreadable_named(store.as_ref(), named, &cwd)? {
            Some(root) => Err(root),
            None => Ok(resolve_project(Some(named), None, &cwd, store.as_ref())?.registered()?),
        };
        if !yes && !presenter.is_interactive() {
            return Err(CliError::NeedsYes(REMOVE_ASKED));
        }
        Ok((store, target))
    });
    let (store, target) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => fail_command(json, &error),
    };
    let title = match &target {
        Ok(project) => output::project_title(PROJECTS_RM_WORDS, project.name()),
        Err(root) => output::folder_title(PROJECTS_RM_WORDS, root),
    };
    written(presenter.open(&title));
    if !yes {
        match presenter.confirm(REMOVE_QUESTION, false, REMOVE_ASKED, YES_FLAG) {
            Ok(true) => {},
            Ok(false) => return written(presenter.conclude(NOTHING_REMOVED)),
            Err(error) => fail_framed(presenter, json, &error),
        }
    }
    let mut spinners = presenter.spinners();
    let result = match &target {
        Ok(project) => invocation.connect().and_then(|client| {
            remove(
                &client,
                store.as_ref(),
                invocation.notifier(),
                project,
                &mut spinners,
            )
        }),
        Err(root) => remove_unreadable(store.as_ref(), invocation.notifier(), root),
    };
    drop(spinners);
    match result {
        Ok(removal) => {
            finish_result(json, removal.failed(), &removal, |removal| {
                written(presenter.finish(&removal_rows(removal, home_dir().as_deref())));
            });
        },
        Err(error) => fail_framed(presenter, json, &error),
    }
}
