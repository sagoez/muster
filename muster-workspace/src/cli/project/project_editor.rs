use std::path::Path;

use muster_application::StackEditor;
use muster_client::{ProjectIdentityView, ProjectTarget, ResolveError, ServiceClient, SettleWatch};
use muster_domain::{
    config::ConfigError,
    coordination::Author,
    port::{LocalState, StateChangeNotifier},
    project::Project,
    value::ProjectRoot,
};
use muster_os::path::project_root;
use typed_builder::TypedBuilder;

use super::{
    idle_stop_override::IdleStopOverride, idle_stop_source::IdleStopSource,
    idle_stop_view::IdleStopView, project_addition::ProjectAddition,
    project_removal::ProjectRemoval,
};
use crate::cli::failure::error::CliError;

/// What `muster projects` changes the registered projects through.
#[derive(TypedBuilder)]
pub struct ProjectEditor<'a> {
    /// Where the projects are kept.
    store: &'a dyn LocalState,
    /// What registers a project and sets its idle stop.
    editor: StackEditor<'a>,
    /// What tells a running service of a project removed.
    notifier: &'a dyn StateChangeNotifier,
}

impl ProjectEditor<'_> {
    /// Registers `folder` as a project with no process for the human, or finds
    /// it registered already. It refuses what `add` refuses (`/`, home, a
    /// folder above it, one holding a project) and a folder inside a project.
    ///
    /// # Errors
    /// Returns [`CliError::RefusedRegistration`] for a refused folder, or the
    /// [`CliError`] of a folder that is not a directory or a store that cannot
    /// be written.
    pub fn add(&self, folder: &Path, home: Option<&Path>) -> Result<ProjectAddition, CliError> {
        let target = ProjectTarget::Unregistered(project_root(folder)?)
            .registrable_alone(home, self.store)
            .map_err(|error| match error {
                ResolveError::Unregistrable { dir, why } => {
                    CliError::RefusedRegistration { dir, why }
                },
                other @ (ResolveError::UnknownProject { .. }
                | ResolveError::NotAProject { .. }
                | ResolveError::SpacedPath { .. }
                | ResolveError::Config(_)) => other.into(),
            })?;
        let (project, newly) = match target {
            ProjectTarget::Registered(project) => (project, false),
            ProjectTarget::Unregistered(root) => {
                let registration = self.editor.register(&root, &Author::human())?;
                let newly = *registration.newly_registered();
                (registration.project().clone(), newly)
            },
        };
        let identity = ProjectIdentityView::from(&project);
        Ok(ProjectAddition::builder()
            .registered(newly.then(|| identity.clone()))
            .project(identity)
            .build())
    }

    /// Gives `project` the idle stop `choice` names, telling a
    /// running service, and returns the idle stop now in effect, read
    /// from the setting when the project follows it.
    ///
    /// # Errors
    /// Returns the [`CliError`] of a store that cannot be read or written.
    pub fn set_idle_stop(
        &self,
        project: &Project,
        choice: IdleStopOverride,
    ) -> Result<IdleStopView, CliError> {
        let updated = self.editor.set_idle_stop(project.root(), choice.own())?;
        let (idle_stop, source) = match updated.idle_stop() {
            Some(own) => (*own, IdleStopSource::Project),
            None => (*self.store.load()?.idle_stop(), IdleStopSource::Setting),
        };
        Ok(IdleStopView::builder()
            .project(ProjectIdentityView::from(&updated))
            .idle_stop(idle_stop)
            .source(source)
            .build())
    }

    /// Stops every process of `project` through `client`, then forgets the
    /// project with its processes, environment and coordination state, and tells
    /// the service. `watch` hears what is still stopping.
    ///
    /// # Errors
    /// Returns the [`CliError`] of a service that cannot be reached or a store
    /// that cannot be written.
    pub fn remove(
        &self,
        client: &ServiceClient,
        project: &Project,
        watch: &mut dyn SettleWatch,
    ) -> Result<ProjectRemoval, CliError> {
        let stopped = match client.for_project(project).down(watch) {
            Ok(stopped) => Some(stopped),
            Err(_)
                if matches!(
                    self.store.stack(project.root()),
                    Err(ConfigError::CorruptRow { .. })
                ) =>
            {
                None
            },
            Err(error) => return Err(error.into()),
        };
        let removed = self.store.remove_project(project.root())?;
        self.notifier.stack_changed(project.root());
        Ok(ProjectRemoval::builder()
            .name(Some(project.name().clone()))
            .root(project.root().as_ref().clone())
            .removed(removed)
            .stopped(stopped)
            .build())
    }

    /// Forgets the project stored at `stored`, whose row does not read, with its
    /// processes, environment and coordination state, and tells the service when
    /// `stored` is a folder it could know. No service could load it, so nothing
    /// of it runs to stop first.
    ///
    /// # Errors
    /// Returns the [`CliError`] of a store that cannot be written.
    pub fn remove_unreadable(&self, stored: &Path) -> Result<ProjectRemoval, CliError> {
        let removed = self.store.remove_unreadable_project(stored)?;
        if let Ok(root) = ProjectRoot::try_new(stored.to_path_buf()) {
            self.notifier.stack_changed(&root);
        }
        Ok(ProjectRemoval::builder()
            .name(None)
            .root(stored.to_path_buf())
            .removed(removed)
            .stopped(None)
            .build())
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::PathBuf};

    use muster_client::{FailureKind, RefusedFolder, recording_notifier::RecordingNotifier};
    use muster_domain::{
        port::{ProjectStore, SettingsReader},
        value::{IdleStop, ProjectName},
    };
    use muster_store::test_support::fresh_store;

    use super::*;
    use crate::cli::{
        project::{
            project_addition::ALREADY_REGISTERED,
            testing::{idle, shop_store},
        },
        rows::report::{Report, plain},
    };

    /// `projects add` registers a folder with no process once, says so
    /// with a done mark as `add` does, and tells the notifier; again it says
    /// the folder is a project already, marked done too. A folder inside a
    /// project, and home, are refused.
    #[test]
    fn projects_add_registers_a_folder_once_and_refuses_one_inside_a_project() {
        let (store, scratch) = fresh_store();
        let notifier = RecordingNotifier::default();
        let editor = StackEditor::builder()
            .stacks(&store)
            .settings(&store)
            .notifier(&notifier)
            .build();
        let projects = ProjectEditor::builder()
            .store(&store)
            .editor(editor)
            .notifier(&notifier)
            .build();
        let notes = scratch.path().canonicalize().unwrap().join("notes");
        fs::create_dir_all(notes.join("src")).unwrap();

        let first = projects.add(&notes, None).unwrap();
        let again = projects.add(&notes, None).unwrap();

        let shown = |addition: &ProjectAddition| plain(&Report::from(addition));
        assert_eq!(
            shown(&first),
            format!("◇ registered project notes  {}", notes.display())
        );
        assert_eq!(
            serde_json::to_value(&first).unwrap()["registered"],
            serde_json::json!({"name": "notes", "root": notes})
        );
        assert!(again.registered().is_none());
        assert_eq!(
            shown(&again),
            format!("◇ {ALREADY_REGISTERED} notes  {}", notes.display())
        );
        assert_eq!(store.projects().unwrap().len(), 1);
        assert_eq!(notifier.registered().lock().unwrap().len(), 1);
        let inside = projects.add(&notes.join("src"), None).unwrap_err();
        assert!(
            matches!(&inside, CliError::RefusedRegistration {
                why: RefusedFolder::InsideProject(_),
                ..
            }),
            "{inside}"
        );
        let home = scratch.path().canonicalize().unwrap().join("home");
        fs::create_dir_all(&home).unwrap();
        let at_home = projects.add(&home, Some(&home)).unwrap_err();
        assert!(
            matches!(&at_home, CliError::RefusedRegistration {
                why: RefusedFolder::Home,
                ..
            }),
            "{at_home}"
        );
        assert_eq!(store.projects().unwrap().len(), 1);
    }

    /// Each refusal of `projects add` says what holds for that command:
    /// inside a project, that the project covers it already; otherwise what
    /// folder it takes, never `-p` or "run inside a project folder". Inside
    /// and holding a project exit alike, as a conflict with what is
    /// registered.
    #[test]
    fn projects_add_refusals_word_their_own_hint_and_share_an_exit_code() {
        let dir = PathBuf::from("/srv/notes/src");
        let refusal = |why: RefusedFolder| CliError::RefusedRegistration {
            dir: dir.clone(),
            why,
        };
        let notes = ProjectName::try_new("notes").unwrap();

        let inside = refusal(RefusedFolder::InsideProject(notes.clone()));
        assert_eq!(
            inside.to_string(),
            "/srv/notes/src is inside the project 'notes', whose notes, todos and locks already \
             cover it"
        );
        let holds = refusal(RefusedFolder::HoldsProject(notes));
        assert!(
            holds
                .to_string()
                .contains("`muster projects add` takes a project's own folder"),
            "{holds}"
        );
        for refused in [&inside, &holds, &refusal(RefusedFolder::Home)] {
            let text = refused.to_string();
            assert!(
                !text.contains("-p") && !text.contains("run inside"),
                "{text}"
            );
        }
        assert_eq!(inside.kind(), FailureKind::Conflict);
        assert_eq!(holds.kind(), FailureKind::Conflict);
        assert_eq!(
            refusal(RefusedFolder::Home).kind(),
            FailureKind::InvalidInput
        );
    }

    /// A parent registered between resolving a folder and registering it
    /// refuses the registration in the write, through the same use case.
    #[test]
    fn a_parent_registered_after_resolution_refuses_the_child() {
        let (store, scratch) = fresh_store();
        let notifier = RecordingNotifier::default();
        let editor = StackEditor::builder()
            .stacks(&store)
            .settings(&store)
            .notifier(&notifier)
            .build();
        let projects = ProjectEditor::builder()
            .store(&store)
            .editor(editor)
            .notifier(&notifier)
            .build();
        let notes = scratch.path().canonicalize().unwrap().join("notes");
        fs::create_dir_all(notes.join("src")).unwrap();
        let child = ProjectTarget::Unregistered(project_root(&notes.join("src")).unwrap())
            .registrable_alone(None, &store)
            .unwrap();

        projects.add(&notes, None).unwrap();
        let refused = projects.editor.register(child.root(), &Author::human());

        assert!(
            matches!(&refused, Err(ConfigError::InsideProject { project, .. }) if project.as_ref() == "notes"),
            "{refused:?}"
        );
        assert_eq!(store.projects().unwrap().len(), 1);
        assert_eq!(
            FailureKind::from(&refused.unwrap_err()),
            FailureKind::Conflict
        );
    }

    /// A duration and `never` are stored as the project's own, `default`
    /// clears it, each change is told to the service, and each answer names
    /// the idle stop in effect and where it comes from.
    #[test]
    fn projects_set_stores_a_duration_never_and_default() {
        let (store, project, _scratch) = shop_store();
        let notifier = RecordingNotifier::default();
        let editor = StackEditor::builder()
            .stacks(&store)
            .settings(&store)
            .notifier(&notifier)
            .build();
        let projects = ProjectEditor::builder()
            .store(&store)
            .editor(editor)
            .notifier(&notifier)
            .build();
        let stored = || {
            *store
                .project_at(project.root())
                .unwrap()
                .unwrap()
                .idle_stop()
        };

        let ten = projects
            .set_idle_stop(&project, IdleStopOverride::Own(idle("10m")))
            .unwrap();
        assert_eq!(stored(), Some(idle("10m")));
        assert_eq!(
            (ten.idle_stop(), ten.source()),
            (idle("10m"), IdleStopSource::Project)
        );

        let never = projects
            .set_idle_stop(&project, IdleStopOverride::Own(IdleStop::Never))
            .unwrap();
        assert_eq!(stored(), Some(IdleStop::Never));
        assert_eq!(never.idle_stop(), IdleStop::Never);

        let inherited = projects
            .set_idle_stop(&project, IdleStopOverride::Setting)
            .unwrap();
        assert_eq!(stored(), None);
        assert_eq!(
            (inherited.idle_stop(), inherited.source()),
            (*store.load().unwrap().idle_stop(), IdleStopSource::Setting)
        );
        assert_eq!(notifier.stacks().lock().unwrap().len(), 3);
        assert_eq!(plain(&Report::from(&ten)), "◇ shop idle-stop 10m");
        assert_eq!(
            plain(&Report::from(&inherited)),
            "◇ shop idle-stop follows the setting (30m)"
        );
    }

    /// The JSON of `projects set` names the project, the idle stop in
    /// effect, and its source.
    #[test]
    fn projects_set_json_names_the_source() {
        let (store, project, _scratch) = shop_store();
        let notifier = RecordingNotifier::default();
        let editor = StackEditor::builder()
            .stacks(&store)
            .settings(&store)
            .notifier(&notifier)
            .build();
        let projects = ProjectEditor::builder()
            .store(&store)
            .editor(editor)
            .notifier(&notifier)
            .build();
        let views: Vec<serde_json::Value> = [
            IdleStopOverride::Own(idle("10m")),
            IdleStopOverride::Own(IdleStop::Never),
            IdleStopOverride::Setting,
        ]
        .into_iter()
        .map(|choice| {
            let mut json =
                serde_json::to_value(projects.set_idle_stop(&project, choice).unwrap()).unwrap();
            json["project"]["root"] = serde_json::json!("/home/me/shop");
            json
        })
        .collect();

        insta::assert_snapshot!(serde_json::to_string_pretty(&views).unwrap());
    }
}
