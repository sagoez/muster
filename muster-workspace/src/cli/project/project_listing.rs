use std::{
    fs,
    path::{Path, PathBuf},
};

use getset::{CopyGetters, Getters};
use muster_domain::{
    config::ConfigError,
    port::LocalState,
    value::{IdleStop, ProjectName, printable},
};
use muster_os::path::expand_home;
use serde::Serialize;
use typed_builder::TypedBuilder;

use super::{
    idle_stop_source::IdleStopSource, idle_stop_view::IDLE_STOP_LABEL, project_removal::UNNAMED,
};
use crate::cli::{
    command_line::CommandName,
    failure::error::CliError,
    rows::{report::Report, row::Row, row_kind::RowKind},
    status::TextTable,
};

/// Marks the project containing the current folder.
const CURRENT_MARKER: &str = "* ";
/// Aligns the other projects with the marked one.
const OTHER_INDENT: &str = "  ";
/// One process, counted.
const PROCESS: &str = "process";
/// Several processes, counted.
const PROCESSES: &str = "processes";
/// Said when no project is registered.
const NO_PROJECTS: &str = "no registered projects; `muster projects add` registers the current \
                           folder, and `muster add <name> -- <command>` starts one with a process";
/// Opens the reason a project's processes do not read.
const INVALID: &str = "unreadable: ";

/// One registered project, as `projects --json` lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Getters, CopyGetters, TypedBuilder)]
pub struct ProjectListing {
    /// The project's name, or none when its stored row does not read.
    #[getset(get = "pub")]
    name: Option<ProjectName>,
    /// Its folder.
    #[getset(get = "pub")]
    root: PathBuf,
    /// How many processes it has, or none when its stored processes do not
    /// read.
    #[getset(get_copy = "pub")]
    processes: Option<usize>,
    /// Why its stored row or processes do not read, when they do not.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(default)]
    #[getset(get = "pub")]
    invalid: Option<String>,
    /// Whether it contains the current folder.
    #[getset(get_copy = "pub")]
    current: bool,
    /// The idle stop in effect, its own or the setting's: whole seconds in
    /// JSON, or null for never, when its stored row does not read, or when
    /// it follows a setting that does not read.
    #[serde(serialize_with = "muster_client::idle_stop_seconds::serialize_optional")]
    #[builder(default)]
    #[getset(get_copy = "pub")]
    idle_stop: Option<IdleStop>,
    /// Where its idle stop comes from, or none when its stored row does not
    /// read.
    #[builder(default)]
    #[getset(get_copy = "pub")]
    source: Option<IdleStopSource>,
    /// Why the setting its idle stop follows does not read, when it does
    /// not.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[builder(default)]
    #[getset(get = "pub")]
    idle_stop_invalid: Option<String>,
}

impl ProjectListing {
    /// Every registered project, the one containing `cwd` marked current, then
    /// every project whose stored row does not read, by folder. A project whose
    /// row or processes do not read is listed with the reason, so one corrupt
    /// row never hides the others. Each readable project carries the idle stop
    /// in effect and its source; one following a settings row that does not
    /// read carries the reason instead of an idle stop.
    ///
    /// # Errors
    /// Returns the [`CliError`] of a store that cannot be read.
    pub fn every(store: &dyn LocalState, cwd: &Path) -> Result<Vec<Self>, CliError> {
        let current = match store.project_containing(cwd) {
            Ok(current) => current,
            Err(ConfigError::CorruptRow { .. }) => None,
            Err(error) => return Err(error.into()),
        };
        let setting = store
            .load()
            .map(|settings| *settings.idle_stop())
            .map_err(|error| error.to_string());
        let readable = store.projects()?.into_iter().map(|project| {
            let (processes, invalid) = match store.stack(project.root()) {
                Ok(stack) => (Some(stack.map_or(0, |stack| stack.processes().len())), None),
                Err(error @ ConfigError::CorruptRow { .. }) => (None, Some(error.to_string())),
                Err(error) => return Err(error.into()),
            };
            let (idle_stop, source, idle_stop_invalid) = match (project.idle_stop(), &setting) {
                (Some(own), _) => (Some(*own), IdleStopSource::Project, None),
                (None, Ok(setting)) => (Some(*setting), IdleStopSource::Setting, None),
                (None, Err(reason)) => (None, IdleStopSource::Setting, Some(reason.clone())),
            };
            Ok(Self::builder()
                .current(current.as_ref() == Some(&project))
                .name(Some(project.name().clone()))
                .root(project.root().as_ref().clone())
                .processes(processes)
                .invalid(invalid)
                .idle_stop(idle_stop)
                .source(Some(source))
                .idle_stop_invalid(idle_stop_invalid)
                .build())
        });
        let unreadable = store.unreadable_projects()?.into_iter().map(|project| {
            Ok(Self::builder()
                .name(None)
                .root(project.root().clone())
                .processes(None)
                .invalid(Some(project.reason().clone()))
                .current(false)
                .build())
        });
        readable.chain(unreadable).collect()
    }

    /// The stored root of the project whose row does not read that `named`
    /// names, either as the exact text it is listed under or as a folder given
    /// against `cwd`; none when no such project is there.
    ///
    /// # Errors
    /// Returns the [`CliError`] of a store that cannot be read.
    pub fn unreadable_named(
        store: &dyn LocalState,
        named: &str,
        cwd: &Path,
    ) -> Result<Option<PathBuf>, CliError> {
        let typed = Path::new(named);
        let path = cwd.join(expand_home(typed));
        let resolved = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        Ok(store
            .unreadable_projects()?
            .into_iter()
            .map(|project| project.root().clone())
            .find(|stored| stored == typed || stored == &path || stored == &resolved))
    }

    /// The human list of `listings`: `name  folder  N processes`, then the
    /// project's own idle stop when it has one, or why the setting it
    /// follows does not read, aligned, the current project marked.
    pub fn report(listings: &[Self]) -> Report {
        if listings.is_empty() {
            return Report::new(CommandName::Projects.invocation(), vec![Row::unlabeled(
                RowKind::Hint,
                NO_PROJECTS,
            )]);
        }
        let cells = listings.iter().map(Self::cells).collect();
        let rows = listings
            .iter()
            .zip(TextTable::new(cells).lines())
            .map(|(listing, line)| {
                let marker = if listing.current {
                    CURRENT_MARKER
                } else {
                    OTHER_INDENT
                };
                Row::unlabeled(RowKind::Plain, format!("{marker}{line}"))
            })
            .collect();
        Report::new(CommandName::Projects.invocation(), rows)
    }

    /// Its columns: name, folder, contents and idle stop.
    fn cells(&self) -> Vec<String> {
        vec![
            self.name
                .as_ref()
                .map_or_else(|| UNNAMED.to_string(), ToString::to_string),
            printable(&self.root.to_string_lossy()),
            self.contents(),
            self.idle_stop_cell(),
        ]
    }

    /// How many processes it has, or why they do not read.
    fn contents(&self) -> String {
        match (self.processes, &self.invalid) {
            (Some(1), _) => format!("1 {PROCESS}"),
            (Some(count), _) => format!("{count} {PROCESSES}"),
            (None, reason) => format!("{INVALID}{}", reason.as_deref().unwrap_or_default()),
        }
    }

    /// Its own idle stop, or why the setting it follows does not read;
    /// empty when it follows one that does.
    fn idle_stop_cell(&self) -> String {
        match (self.source, self.idle_stop, &self.idle_stop_invalid) {
            (Some(IdleStopSource::Project), Some(own), _) => format!("{IDLE_STOP_LABEL} {own}"),
            (_, _, Some(reason)) => format!("{IDLE_STOP_LABEL} {INVALID}{}", printable(reason)),
            _ => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::{
        config::ImportMode,
        port::{SettingsReader, StackStore},
        value::ProjectRoot,
    };
    use muster_store::test_support::{database, spec};
    use rusqlite::Connection;

    use super::*;
    use crate::cli::{
        project::testing::{idle, shop_store},
        rows::report::plain,
    };

    /// A listing of `name` at `root` with `processes`, `current` or not,
    /// following a 30 minute idle-stop setting.
    fn listing(name: &str, root: &str, processes: usize, current: bool) -> ProjectListing {
        ProjectListing::builder()
            .name(Some(ProjectName::try_new(name).unwrap()))
            .root(PathBuf::from(root))
            .processes(Some(processes))
            .current(current)
            .idle_stop(Some(idle("30m")))
            .source(Some(IdleStopSource::Setting))
            .build()
    }

    /// A project whose stored row does not read is listed by its folder,
    /// with the reason and no name.
    #[test]
    fn a_project_whose_row_does_not_read_is_listed_by_its_folder() {
        let broken = ProjectListing::builder()
            .name(None)
            .root(PathBuf::from("/srv/odd"))
            .processes(None)
            .invalid(Some("its name is refused".to_string()))
            .current(false)
            .build();

        assert_eq!(
            plain(&ProjectListing::report(&[
                listing("shop", "/home/me/shop", 3, true),
                broken.clone()
            ])),
            "* shop  /home/me/shop  3 processes\n  ?     /srv/odd       unreadable: its name is \
             refused"
        );
        assert_eq!(
            serde_json::to_value(broken).unwrap(),
            serde_json::json!({"name": null, "root": "/srv/odd", "processes": null, "current": false, "invalid": "its name is refused", "idle_stop": null, "source": null})
        );
    }

    /// A project whose processes do not read is listed with the reason.
    #[test]
    fn an_unreadable_project_is_listed_with_its_reason() {
        let broken = ProjectListing::builder()
            .name(Some(ProjectName::try_new("blog").unwrap()))
            .root(PathBuf::from("/srv/blog"))
            .processes(None)
            .invalid(Some("stored stop grace is invalid".to_string()))
            .current(false)
            .build();

        assert_eq!(
            plain(&ProjectListing::report(&[
                listing("shop", "/home/me/shop", 3, true),
                broken.clone()
            ])),
            "* shop  /home/me/shop  3 processes\n  blog  /srv/blog      unreadable: stored stop \
             grace is invalid"
        );
        assert_eq!(
            serde_json::to_value(broken).unwrap(),
            serde_json::json!({"name": "blog", "root": "/srv/blog", "processes": null, "current": false, "invalid": "stored stop grace is invalid", "idle_stop": null, "source": null})
        );
    }

    /// Each project is one aligned line with its folder and count, the
    /// current one marked.
    #[test]
    fn projects_are_listed_aligned_with_the_current_one_marked() {
        let report = ProjectListing::report(&[
            listing("shop", "/home/me/shop", 3, true),
            listing("blog-2", "/srv/blog", 1, false),
        ]);

        assert_eq!(
            plain(&report),
            "* shop    /home/me/shop  3 processes\n  blog-2  /srv/blog      1 process"
        );
        assert!(plain(&ProjectListing::report(&[])).contains("muster add"));
    }

    /// The JSON names, roots, counts and marks each project, with the idle
    /// stop in effect in whole seconds, null for never, and its source.
    #[test]
    fn a_listing_reads_as_json() {
        assert_eq!(
            serde_json::to_value(listing("shop", "/home/me/shop", 3, true)).unwrap(),
            serde_json::json!({"name": "shop", "root": "/home/me/shop", "processes": 3, "current": true, "idle_stop": 1800, "source": "setting"})
        );
        let never = ProjectListing::builder()
            .name(Some(ProjectName::try_new("blog").unwrap()))
            .root(PathBuf::from("/srv/blog"))
            .processes(Some(1))
            .current(false)
            .idle_stop(Some(IdleStop::Never))
            .source(Some(IdleStopSource::Project))
            .build();
        assert_eq!(
            serde_json::to_value(never).unwrap(),
            serde_json::json!({"name": "blog", "root": "/srv/blog", "processes": 1, "current": false, "idle_stop": null, "source": "project"})
        );
    }

    /// `muster projects` lists a project's own idle stop, and nothing for one
    /// following the setting; its JSON gives each the idle stop in effect
    /// and where it comes from.
    #[test]
    fn projects_lists_the_override() {
        let (store, project, scratch) = shop_store();
        let blog = ProjectRoot::try_new(scratch.path().join("blog")).unwrap();
        store
            .import(&blog, &[spec("web", "true")], ImportMode::Strict)
            .unwrap();
        store
            .set_idle_stop(project.root(), Some(idle("10m")))
            .unwrap();

        let listings = ProjectListing::every(&store, scratch.path()).unwrap();

        let in_effect: Vec<(Option<IdleStop>, Option<IdleStopSource>)> = listings
            .iter()
            .map(|listing| (listing.idle_stop(), listing.source()))
            .collect();
        assert_eq!(in_effect, vec![
            (
                Some(*store.load().unwrap().idle_stop()),
                Some(IdleStopSource::Setting)
            ),
            (Some(idle("10m")), Some(IdleStopSource::Project))
        ]);
        let rows = plain(&ProjectListing::report(&listings));
        assert!(rows.ends_with("1 process  idle-stop 10m"), "{rows}");
        assert!(
            !rows.lines().next().unwrap().contains("idle-stop"),
            "{rows}"
        );
        let json: Vec<serde_json::Value> = listings
            .iter()
            .map(|listing| {
                let json = serde_json::to_value(listing).unwrap();
                serde_json::json!([json["idle_stop"], json["source"]])
            })
            .collect();
        assert_eq!(json, [
            serde_json::json!([1800, "setting"]),
            serde_json::json!([600, "project"])
        ]);
    }

    /// CR-4: a settings row that does not read still lists every project;
    /// one following the setting has its idle stop marked unreadable with
    /// the reason, and one with its own keeps it.
    #[test]
    fn projects_are_listed_when_the_settings_row_does_not_read() {
        let (store, project, scratch) = shop_store();
        let blog = ProjectRoot::try_new(scratch.path().join("blog")).unwrap();
        store
            .import(&blog, &[spec("web", "true")], ImportMode::Strict)
            .unwrap();
        store.set_idle_stop(&blog, Some(idle("10m"))).unwrap();
        Connection::open(database(&scratch))
            .unwrap()
            .execute("UPDATE settings SET detach_key = 'alt-x'", [])
            .unwrap();
        let reason = store.load().unwrap_err().to_string();

        let listings = ProjectListing::every(&store, scratch.path()).unwrap();

        let shop = listings
            .iter()
            .find(|listing| listing.root() == project.root().as_ref())
            .unwrap();
        assert_eq!(
            (shop.idle_stop(), shop.source(), shop.idle_stop_invalid()),
            (None, Some(IdleStopSource::Setting), &Some(reason.clone()))
        );
        let rows = plain(&ProjectListing::report(&listings));
        assert!(
            rows.contains(&format!("idle-stop unreadable: {reason}")),
            "{rows}"
        );
        assert!(rows.contains("idle-stop 10m"), "{rows}");
        let json = serde_json::to_value(shop).unwrap();
        assert_eq!(
            (
                &json["idle_stop"],
                &json["source"],
                &json["idle_stop_invalid"]
            ),
            (
                &serde_json::Value::Null,
                &serde_json::json!("setting"),
                &serde_json::json!(reason)
            )
        );
    }
}
