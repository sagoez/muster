//! `muster projects`: the registered projects, and changing one.

use std::path::Path;

use muster_client::resolve_project;
use muster_domain::port::LocalState;
use muster_os::path::{expand_home, home_dir};

use super::{dispatcher::Dispatcher, ending::YES_FLAG, machine_wide::MachineWide};
use crate::cli::{
    failure::error::CliError,
    present::{answer_form::AnswerForm, or_end::OrEnd, presenter::Presenter},
    project::{
        idle_stop_override::IdleStopOverride, project_editor::ProjectEditor,
        project_listing::ProjectListing, projects_command::ProjectsCommand,
    },
    rows::report::Report,
    status::Title,
};

/// The question `projects rm` asks at a terminal.
const REMOVE_QUESTION: &str =
    "Remove this project, its processes and its shared notes, todos and values?";
/// What the plain layout says it could not ask.
const REMOVE_ASKED: &str = "whether to remove the project";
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

impl Dispatcher<'_> {
    /// `muster projects`: the list, a folder registered with no process, or one
    /// project changed, or stopped and forgotten.
    pub(super) fn projects(&self, command: Option<ProjectsCommand>, json: bool) {
        match command {
            None => {
                MachineWide::Projects.refuse_project(self.invocation, json);
                let listed = self.invocation.store().and_then(|store| {
                    ProjectListing::every(store.as_ref(), &self.invocation.cwd()?)
                });
                match listed {
                    Ok(listings) => AnswerForm::of(json).print(&listings, |listings| {
                        Self::show(&ProjectListing::report(listings))
                    }),
                    Err(error) => AnswerForm::of(json).fail(&error),
                }
            },
            Some(ProjectsCommand::Add { folder }) => {
                let named = match self.invocation.project_flag() {
                    Some(_) => Err(CliError::Usage(PROJECTS_ADD_FLAGGED.to_string())),
                    None => Ok(folder),
                };
                let added = named.and_then(|named| {
                    let store = self.invocation.store()?;
                    let cwd = self.invocation.cwd()?;
                    let folder = named.map_or_else(
                        || cwd.clone(),
                        |named| cwd.join(expand_home(Path::new(&named))),
                    );
                    self.project_editor(store.as_ref())
                        .add(&folder, home_dir().as_deref())
                });
                match added {
                    Ok(addition) => AnswerForm::of(json)
                        .print(&addition, |addition| Self::show(&Report::from(addition))),
                    Err(error) => AnswerForm::of(json).fail(&error),
                }
            },
            Some(ProjectsCommand::Rm { project, yes }) => {
                match self.projects_operand(project).and_then(|named| {
                    named.ok_or_else(|| CliError::Usage(PROJECTS_RM_UNNAMED.to_string()))
                }) {
                    Ok(named) => self.remove_project(&named, yes, json),
                    Err(error) => AnswerForm::of(json).fail(&error),
                }
            },
            Some(ProjectsCommand::Set { project, idle_stop }) => {
                match self.projects_operand(project) {
                    Ok(named) => self.set_project(named.as_deref(), idle_stop, json),
                    Err(error) => AnswerForm::of(json).fail(&error),
                }
            },
        }
    }

    /// What changes the projects in `store`, telling a running service.
    fn project_editor<'s>(&'s self, store: &'s dyn LocalState) -> ProjectEditor<'s> {
        ProjectEditor::builder()
            .store(store)
            .editor(self.invocation.editor(store))
            .notifier(self.invocation.notifier())
            .build()
    }

    /// The project a `projects` action names: its operand, or else the global
    /// `--project`.
    ///
    /// # Errors
    /// Returns [`CliError::Usage`] when both name one, so neither is ignored.
    fn projects_operand(&self, operand: Option<String>) -> Result<Option<String>, CliError> {
        match (operand, self.invocation.project_flag()) {
            (Some(_), Some(_)) => Err(CliError::Usage(PROJECT_NAMED_TWICE.to_string())),
            (operand, flag) => Ok(operand.or_else(|| flag.map(str::to_string))),
        }
    }

    /// `muster projects set`: the project `named`, or the current one, given
    /// the idle stop `choice` names.
    fn set_project(&self, named: Option<&str>, choice: IdleStopOverride, json: bool) {
        let presenter = Presenter::detect(json);
        let result = self.invocation.store().and_then(|store| {
            let project = match named {
                Some(named) => {
                    resolve_project(Some(named), None, &self.invocation.cwd()?, store.as_ref())?
                        .registered()?
                },
                None => self.invocation.editing_project(store.as_ref())?,
            };
            self.project_editor(store.as_ref())
                .set_idle_stop(&project, choice)
        });
        match result {
            Ok(view) => AnswerForm::of(json).print(&view, |view| {
                presenter.show(&Report::from(view)).or_end();
            }),
            Err(error) => AnswerForm::of(json).fail(&error),
        }
    }

    /// `muster projects rm`: asks at a terminal, needs `--yes` elsewhere, then
    /// stops the project's processes and forgets it. A project whose stored row
    /// does not read is named by its folder and forgotten as it is.
    fn remove_project(&self, named: &str, yes: bool, json: bool) {
        let presenter = Presenter::detect(json);
        let prepared = self.invocation.store().and_then(|store| {
            let cwd = self.invocation.cwd()?;
            let target = match ProjectListing::unreadable_named(store.as_ref(), named, &cwd)? {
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
            Err(error) => AnswerForm::of(json).fail(&error),
        };
        let title = match &target {
            Ok(project) => Title::of_words(PROJECTS_RM_WORDS, project.name()),
            Err(root) => Title::of_folder(PROJECTS_RM_WORDS, root),
        };
        presenter.open(title).or_end();
        if !yes {
            match presenter.confirm(REMOVE_QUESTION, false, REMOVE_ASKED, YES_FLAG) {
                Ok(true) => {},
                Ok(false) => return presenter.conclude(NOTHING_REMOVED).or_end(),
                Err(error) => AnswerForm::of(json).fail_in(presenter, &error),
            }
        }
        let projects = self.project_editor(store.as_ref());
        let mut spinners = presenter.spinners();
        let result = match &target {
            Ok(project) => self
                .invocation
                .connect()
                .and_then(|client| projects.remove(&client, project, &mut spinners)),
            Err(root) => projects.remove_unreadable(root),
        };
        drop(spinners);
        match result {
            Ok(removal) => {
                AnswerForm::of(json).finish(removal.failed(), &removal, |removal| {
                    presenter
                        .finish(&removal.report(home_dir().as_deref()))
                        .or_end();
                });
            },
            Err(error) => AnswerForm::of(json).fail_in(presenter, &error),
        }
    }
}
