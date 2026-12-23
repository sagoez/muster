//! `muster set`: changes to one process's stored definition. A running
//! process keeps running and takes the change at its next start.

use std::path::PathBuf;

use getset::{CopyGetters, Getters};
use muster_client::{DefinitionView, ProcessNames, ProjectIdentityView, WorkingDirPlace};
use muster_domain::{
    config::{ConfigError, DeclaredPorts, FieldEdit, ProcessChange, StartAfter},
    coordination::Author,
    text::{ListForm, ValueList},
    value::{CommandLine, Description, ProjectRoot},
};
use serde::Serialize;
use typed_builder::TypedBuilder;

use crate::cli::{
    command_line::{CommandName, invocation::Invocation},
    failure::error::CliError,
    rows::{report::Report, row::Row, row_kind::RowKind},
    stack::{command_words::CommandWords, process_flags::ProcessFlags, set_args::SetArgs},
    status::Title,
};

/// Opens the line naming the changed process.
const UPDATED: &str = "updated";
/// Follows the name of a process a set left as it was.
const NOTHING_CHANGED: &str = "nothing changed: it already holds these values";
/// Between a name and what changed.
const GAP: &str = "  ";
/// Names each kind of change in the summary.
const COMMAND_CHANGED: &str = "command";
const CWD_CHANGED: &str = "cwd";
const CWD_CLEARED: &str = "cwd cleared";
const DESCRIPTION_CHANGED: &str = "description";
const DESCRIPTION_CLEARED: &str = "description cleared";
const ICON_CHANGED: &str = "icon";
const ICON_CLEARED: &str = "icon cleared";
const ENV_SET: &str = "env";
const ENV_UNSET: &str = "unset env";
const AUTOSTART_ON: &str = "autostart on";
const AUTOSTART_OFF: &str = "autostart off";
const RESTART_CHANGED: &str = "restart";
const STOP_SIGNAL_CHANGED: &str = "stop-signal";
const STOP_GRACE_CHANGED: &str = "stop-grace";
const READY_CHANGED: &str = "ready";
const READY_CLEARED: &str = "ready cleared";
const PORTS_CHANGED: &str = "ports";
const PORTS_CLEARED: &str = "ports cleared";
const AFTER_CHANGED: &str = "after";
const AFTER_CLEARED: &str = "after cleared";
/// Follows a running process's name in the restart hint.
const IS_RUNNING: &str = "is running;";
/// Follows `muster restart` in the hint that applies a change to a running
/// process.
const APPLIES_IT: &str = "applies the change";

/// What `muster set` did, as `--json` shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Getters, CopyGetters, TypedBuilder)]
pub struct SetView {
    /// The process's project.
    #[getset(get = "pub")]
    project: ProjectIdentityView,
    /// The process as stored now.
    #[getset(get = "pub")]
    process: DefinitionView,
    /// Whether the stored definition changed; a set to the values already
    /// stored succeeds and changes nothing.
    #[getset(get_copy = "pub")]
    changed: bool,
    /// Whether a running service reports it running, so the change waits
    /// for its next start.
    #[getset(get_copy = "pub")]
    running: bool,
    /// Whether a running process only takes the change at its next start.
    #[serde(skip)]
    #[getset(get_copy = "pub")]
    needs_restart: bool,
    /// What changed, in words.
    #[serde(skip)]
    #[getset(get = "pub")]
    changes: Vec<String>,
}

impl SetView {
    /// What `change` changes, in words: `restart on-failure`, `env PORT`.
    fn change_words(change: &ProcessChange) -> Vec<String> {
        let mut words = Vec::new();
        if change.command().is_some() {
            words.push(COMMAND_CHANGED.to_string());
        }
        match change.working_dir() {
            FieldEdit::Set(_) => words.push(CWD_CHANGED.to_string()),
            FieldEdit::Clear => words.push(CWD_CLEARED.to_string()),
            FieldEdit::Keep => {},
        }
        match change.description() {
            FieldEdit::Set(_) => words.push(DESCRIPTION_CHANGED.to_string()),
            FieldEdit::Clear => words.push(DESCRIPTION_CLEARED.to_string()),
            FieldEdit::Keep => {},
        }
        match change.icon() {
            FieldEdit::Set(_) => words.push(ICON_CHANGED.to_string()),
            FieldEdit::Clear => words.push(ICON_CLEARED.to_string()),
            FieldEdit::Keep => {},
        }
        words.extend(
            change
                .set_env()
                .iter()
                .map(|(name, _)| format!("{ENV_SET} {name}")),
        );
        words.extend(
            change
                .unset_env()
                .iter()
                .map(|name| format!("{ENV_UNSET} {name}")),
        );
        if let Some(autostart) = change.autostart() {
            words.push(
                if *autostart {
                    AUTOSTART_ON
                } else {
                    AUTOSTART_OFF
                }
                .to_string(),
            );
        }
        if let Some(restart) = change.restart() {
            words.push(format!("{RESTART_CHANGED} {restart}"));
        }
        if let Some(signal) = change.stop_signal() {
            words.push(format!("{STOP_SIGNAL_CHANGED} {signal}"));
        }
        if let Some(grace) = change.stop_grace() {
            words.push(format!("{STOP_GRACE_CHANGED} {grace}"));
        }
        match change.ready() {
            FieldEdit::Set(_) => words.push(READY_CHANGED.to_string()),
            FieldEdit::Clear => words.push(READY_CLEARED.to_string()),
            FieldEdit::Keep => {},
        }
        match change.ports() {
            Some(ports) if ports.is_empty() => words.push(PORTS_CLEARED.to_string()),
            Some(ports) => words.push(format!(
                "{PORTS_CHANGED} {}",
                ValueList::of_values(ports).written(ListForm::Commas)
            )),
            None => {},
        }
        match change.after() {
            Some(after) if after.is_empty() => words.push(AFTER_CLEARED.to_string()),
            Some(after) => words.push(format!(
                "{AFTER_CHANGED} {}",
                ValueList::of_values(after.names()).written(ListForm::Commas)
            )),
            None => {},
        }
        words
    }
}

impl SetArgs {
    /// Applies the changes these ask for to one process of the invocation's
    /// project. A running service is asked whether the process runs, never
    /// started for it; one that cannot be asked counts as not running, since the
    /// change is stored by then.
    ///
    /// # Errors
    /// Returns [`CliError::NothingToChange`] when no change was given, the
    /// [`CliError`] of an unknown process or an unusable value, or a stored-state
    /// failure.
    pub fn apply_to(self, invocation: &Invocation<'_>) -> Result<SetView, CliError> {
        if self.asks_nothing() {
            return Err(CliError::NothingToChange);
        }
        let command = self.new_command()?;
        let store = invocation.store()?;
        let project = invocation.editing_project(store.as_ref())?;
        let root = project.root();
        let change = self.change(command, root, invocation)?;
        let stack = store
            .stack(root)?
            .ok_or_else(|| ConfigError::UnknownProject {
                root: root.as_ref().clone(),
            })?;
        let name = ProcessNames::new(&project, stack.names()).resolve(self.name())?;
        let applied =
            invocation
                .editor(store.as_ref())
                .change(root, &name, &change, &Author::human())?;
        let running = invocation.service().runs_now(root, applied.spec().name());
        Ok(SetView::builder()
            .project(ProjectIdentityView::from(&project))
            .process(DefinitionView::from(applied.spec()))
            .changed(applied.changed())
            .running(running)
            .needs_restart(applied.changed() && change.needs_restart())
            .changes(SetView::change_words(&change))
            .build())
    }

    /// The command to store instead, from `--command` or the words after `--`.
    ///
    /// # Errors
    /// Returns the [`CliError`] of a command that is not usable.
    fn new_command(&self) -> Result<Option<CommandLine>, CliError> {
        Ok(match self.command() {
            Some(raw) => Some(
                CommandLine::try_new(raw.as_str())
                    .map_err(|error| CliError::command(raw, &error))?,
            ),
            None if self.words().is_empty() => None,
            None => Some(CommandWords(self.words()).command_line()?),
        })
    }

    /// The change to store for a process of the project at `root`, running
    /// `command` when one is given.
    ///
    /// # Errors
    /// Returns the [`CliError`] of the first value that is not usable.
    fn change(
        &self,
        command: Option<CommandLine>,
        root: &ProjectRoot,
        invocation: &Invocation<'_>,
    ) -> Result<ProcessChange, CliError> {
        let icon = match (self.icon(), self.no_icon()) {
            (Some(icon), _) => FieldEdit::Set(icon),
            (None, true) => FieldEdit::Clear,
            (None, false) => FieldEdit::Keep,
        };
        Ok(ProcessChange::builder()
            .command(command)
            .working_dir(self.working_dir_edit(root, invocation)?)
            .description(self.description_edit()?)
            .icon(icon)
            .set_env(self.flags().environment()?)
            .unset_env(
                self.unset_env()
                    .iter()
                    .map(|raw| ProcessFlags::env_name(raw))
                    .collect::<Result<_, _>>()?,
            )
            .autostart(self.flags().autostart())
            .restart(self.flags().restart())
            .stop_signal(self.flags().stop_signal())
            .stop_grace(self.flags().stop_grace())
            .ready(match (self.flags().ready()?, self.no_ready()) {
                (Some(check), _) => FieldEdit::Set(check),
                (None, true) => FieldEdit::Clear,
                (None, false) => FieldEdit::Keep,
            })
            .ports(match (self.flags().ports()?, self.no_ports()) {
                (Some(ports), _) => Some(ports),
                (None, true) => Some(DeclaredPorts::default()),
                (None, false) => None,
            })
            .after(match (self.flags().after()?, self.no_after()) {
                (Some(after), _) => Some(after),
                (None, true) => Some(StartAfter::default()),
                (None, false) => None,
            })
            .build())
    }

    /// What `--cwd` or `--no-cwd` does to the folder it runs in, kept relative
    /// to `root`.
    ///
    /// # Errors
    /// Returns the [`CliError`] of a folder that is not usable.
    fn working_dir_edit(
        &self,
        root: &ProjectRoot,
        invocation: &Invocation<'_>,
    ) -> Result<FieldEdit<PathBuf>, CliError> {
        Ok(match (self.cwd().clone(), self.no_cwd()) {
            (Some(dir), _) => {
                match WorkingDirPlace::of(root, &invocation.in_cwd(&dir)?)?.stored() {
                    Some(dir) => FieldEdit::Set(dir),
                    None => FieldEdit::Clear,
                }
            },
            (None, true) => FieldEdit::Clear,
            (None, false) => FieldEdit::Keep,
        })
    }

    /// What `--description` or `--no-description` does to its description.
    ///
    /// # Errors
    /// Returns the [`CliError`] of a description that is not usable.
    fn description_edit(&self) -> Result<FieldEdit<Description>, CliError> {
        Ok(match (self.description().clone(), self.no_description()) {
            (Some(text), _) => FieldEdit::Set(
                Description::try_new(text.as_str())
                    .map_err(|error| CliError::description(&text, &error))?,
            ),
            (None, true) => FieldEdit::Clear,
            (None, false) => FieldEdit::Keep,
        })
    }

    /// Whether these ask for no change at all, which is refused before any
    /// state is read.
    fn asks_nothing(&self) -> bool {
        self.command().is_none()
            && self.words().is_empty()
            && self.cwd().is_none()
            && !self.no_cwd()
            && self.description().is_none()
            && !self.no_description()
            && self.icon().is_none()
            && !self.no_icon()
            && self.unset_env().is_empty()
            && !self.no_ready()
            && !self.no_ports()
            && !self.no_after()
            && self.flags().is_empty()
    }
}

/// What changed, and how a running process takes a change that needs a
/// restart, or that nothing changed.
impl From<&SetView> for Report {
    fn from(view: &SetView) -> Self {
        let name = view.process().name();
        let title = Title::of_command(CommandName::Set, view.project().name());
        if !view.changed() {
            return Self::new(title, vec![Row::unlabeled(
                RowKind::Ok,
                format!("{name}{GAP}{NOTHING_CHANGED}"),
            )]);
        }
        let mut rows = vec![Row::unlabeled(
            RowKind::Ok,
            format!(
                "{UPDATED} {name}{GAP}{}",
                ValueList::of_values(view.changes()).written(ListForm::Commas)
            ),
        )];
        if view.running() && view.needs_restart() {
            rows.push(Row::unlabeled(
                RowKind::Dim,
                format!(
                    "{name} {IS_RUNNING} `{} {}` {APPLIES_IT}",
                    CommandName::Restart.invocation(),
                    name.shell_quoted()
                ),
            ));
        }
        Self::new(title, rows)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs, iter,
        path::{Path, PathBuf},
        time::Duration,
    };

    use clap::{Parser, error::ErrorKind};
    use muster_domain::{
        config::{DECLARED_PORTS_MAX, Environment, ProcessSpec},
        port::StackReader,
        process::{ProcessIcon, RestartPolicy, StopPolicy, StopSignal},
        value::{
            CommandLine, EnvName, EnvValue, LocalPort, PORT_FORM, ProcessName, ProjectName,
            ProjectRoot, StopGrace,
        },
    };
    use muster_store::test_support::fresh_store;
    use tempfile::TempDir;

    use super::{super::add_args::AddArgs, *};
    use crate::cli::{
        command_line::{args::Args, cli_exit::CliExit, command::Command, fake_ports::FakePorts},
        rows::report::Report,
    };

    /// `muster` run with `words`, parsed.
    fn parse(words: &[&str]) -> Result<Command, clap::Error> {
        Args::try_parse_from(iter::once("muster").chain(words.iter().copied()))
            .map(|args| args.into_command().expect("a command was given"))
    }

    /// `muster add <words>` parsed.
    fn add_args(words: &[&str]) -> AddArgs {
        match parse(&[&["add"], words].concat()).unwrap() {
            Command::Add(args) => args,
            _ => panic!("add parses as add"),
        }
    }

    /// `muster set <words>` parsed.
    fn set_args(words: &[&str]) -> SetArgs {
        match parse(&[&["set"], words].concat()).unwrap() {
            Command::Set(args) => args,
            _ => panic!("set parses as set"),
        }
    }

    /// The ports `raw` names.
    fn ports(raw: &[u16]) -> DeclaredPorts {
        DeclaredPorts::of(raw.iter().map(|port| LocalPort::try_new(*port).unwrap())).unwrap()
    }

    /// Ports over a fresh database, the folder of a project `shop` in it,
    /// and the scratch dir holding both.
    fn shop() -> (FakePorts, PathBuf, TempDir) {
        let (store, scratch) = fresh_store();
        let dir = scratch.path().join("shop");
        fs::create_dir_all(&dir).unwrap();
        (FakePorts::new(store), dir, scratch)
    }

    /// The ports stored for `web` in the project at `dir`.
    fn stored_ports(fakes: &FakePorts, dir: &Path) -> DeclaredPorts {
        let root = ProjectRoot::try_new(dir.canonicalize().unwrap()).unwrap();
        let stack = fakes.store().stack(&root).unwrap().unwrap();
        stack
            .process(&ProcessName::try_new("web").unwrap())
            .unwrap()
            .ports()
            .clone()
    }

    /// `add --port` stores the ports ascending, and `set --port` replaces the
    /// whole set, each through the editor into the database.
    #[test]
    fn add_and_set_take_ports() {
        let (fakes, dir, _scratch) = shop();
        let invocation = Invocation::new(Some(dir.to_str().unwrap().to_string()), &fakes);

        let added = add_args(&[
            "web",
            "--port",
            "5173",
            "--port",
            "3000",
            "--",
            "npm run dev",
        ])
        .add_to(&invocation)
        .unwrap();
        assert_eq!(added.process().ports(), &[3000, 5173]);
        assert_eq!(stored_ports(&fakes, &dir), ports(&[3000, 5173]));

        let changed = set_args(&["web", "--port", "8080"])
            .apply_to(&invocation)
            .unwrap();
        assert!(changed.changed());
        assert!(!changed.needs_restart(), "a ports change restarts nothing");
        assert_eq!(changed.process().ports(), &[8080]);
        assert_eq!(changed.changes(), &["ports 8080"]);
        assert_eq!(stored_ports(&fakes, &dir), ports(&[8080]));

        let plain_add = add_args(&["api", "--", "bin/api"])
            .add_to(&invocation)
            .unwrap();
        assert!(plain_add.process().ports().is_empty());
    }

    /// A port given twice is refused as an import refuses it, and more ports
    /// than a process may declare name the limit, each invalid input on
    /// `add` and `set`, and nothing is written.
    #[test]
    fn a_repeated_port_or_one_past_the_limit_is_refused() {
        let (fakes, dir, _scratch) = shop();
        let invocation = Invocation::new(Some(dir.to_str().unwrap().to_string()), &fakes);
        add_args(&["web", "--port", "8080", "--", "npm run dev"])
            .add_to(&invocation)
            .unwrap();
        let repeated = ["--port", "3000", "--port", "5173", "--port", "3000"];
        let past_the_limit: Vec<String> = (1..=DECLARED_PORTS_MAX + 1)
            .flat_map(|port| ["--port".to_string(), port.to_string()])
            .collect();
        let past_the_limit: Vec<&str> = past_the_limit.iter().map(String::as_str).collect();
        let limit = format!("the {DECLARED_PORTS_MAX} a process may declare");

        for (flags, says) in [
            (&repeated[..], "port 3000 is listed twice"),
            (&past_the_limit[..], limit.as_str()),
        ] {
            let added = add_args(&[&["api"], flags, &["--", "bin/api"]].concat())
                .add_to(&invocation)
                .map(|_| ())
                .expect_err("add is refused");
            let changed = set_args(&[&["web"], flags].concat())
                .apply_to(&invocation)
                .map(|_| ())
                .expect_err("set is refused");
            for refused in [added, changed] {
                assert_eq!(
                    CliExit::from(refused.kind()),
                    CliExit::InvalidInput,
                    "{refused}"
                );
                assert!(refused.to_string().contains(says), "{refused}");
            }
        }
        assert_eq!(stored_ports(&fakes, &dir), ports(&[8080]));
        let root = ProjectRoot::try_new(dir.canonicalize().unwrap()).unwrap();
        assert_eq!(
            fakes.store().stack(&root).unwrap().unwrap().names().len(),
            1
        );
    }

    /// `--no-ports` clears the set, and cannot be given with `--port`.
    #[test]
    fn no_ports_clears_and_conflicts_with_port() {
        let (fakes, dir, _scratch) = shop();
        let invocation = Invocation::new(Some(dir.to_str().unwrap().to_string()), &fakes);
        add_args(&["web", "--port", "3000", "--", "npm run dev"])
            .add_to(&invocation)
            .unwrap();

        let cleared = set_args(&["web", "--no-ports"])
            .apply_to(&invocation)
            .unwrap();
        assert!(cleared.changed());
        assert!(cleared.process().ports().is_empty());
        assert_eq!(cleared.changes(), &["ports cleared"]);
        assert!(stored_ports(&fakes, &dir).is_empty());

        let again = set_args(&["web", "--no-ports"])
            .apply_to(&invocation)
            .unwrap();
        assert!(!again.changed(), "clearing no ports changes nothing");

        let both = parse(&["set", "web", "--port", "3000", "--no-ports"]).err();
        assert_eq!(
            both.map(|error| error.kind()),
            Some(ErrorKind::ArgumentConflict)
        );
    }

    /// `add --after` stores the start order as given, `set --after` replaces
    /// it and `--no-after` clears it; a name the stack lacks, a name given
    /// twice and a loop are each refused as invalid input, storing nothing.
    #[test]
    fn add_and_set_take_a_start_order() {
        let (fakes, dir, _scratch) = shop();
        let invocation = Invocation::new(Some(dir.to_str().unwrap().to_string()), &fakes);
        add_args(&["db", "--", "bin/db"])
            .add_to(&invocation)
            .unwrap();
        add_args(&["cache", "--", "bin/cache"])
            .add_to(&invocation)
            .unwrap();

        let added = add_args(&[
            "web",
            "--after",
            "db",
            "--after",
            "cache",
            "--",
            "npm run dev",
        ])
        .add_to(&invocation)
        .unwrap();
        assert_eq!(added.process().after(), &[name("db"), name("cache")]);

        let changed = set_args(&["web", "--after", "cache"])
            .apply_to(&invocation)
            .unwrap();
        assert!(
            !changed.needs_restart(),
            "a start order change restarts nothing"
        );
        assert_eq!(changed.changes(), &["after cache"]);
        assert_eq!(changed.process().after(), &[name("cache")]);

        let cleared = set_args(&["web", "--no-after"])
            .apply_to(&invocation)
            .unwrap();
        assert_eq!(cleared.changes(), &["after cleared"]);
        assert!(cleared.process().after().is_empty());

        for (words, says) in [
            (
                &["web", "--after", "dbb"][..],
                "'dbb', which is not a process",
            ),
            (
                &["web", "--after", "db", "--after", "db"][..],
                "'db' is listed twice",
            ),
            (&["db", "--after", "db"][..], "in a loop"),
        ] {
            let refused = set_args(words)
                .apply_to(&invocation)
                .map(|_| ())
                .expect_err("set is refused");
            assert_eq!(
                CliExit::from(refused.kind()),
                CliExit::InvalidInput,
                "{refused}"
            );
            assert!(refused.to_string().contains(says), "{refused}");
        }
        let stored = set_args(&["web", "--no-after"])
            .apply_to(&invocation)
            .unwrap();
        assert!(!stored.changed(), "no refused write was stored");

        let both = parse(&["set", "web", "--after", "db", "--no-after"]).err();
        assert_eq!(
            both.map(|error| error.kind()),
            Some(ErrorKind::ArgumentConflict)
        );
    }

    /// The process name `raw`.
    fn name(raw: &str) -> ProcessName {
        ProcessName::try_new(raw).unwrap()
    }

    /// A port outside 1 to 65535 is an invalid value (exit 4) naming the
    /// form a port is written in, for `add` and `set` alike.
    #[test]
    fn a_zero_port_is_refused_by_the_parser_naming_the_form() {
        for words in [
            &["add", "web", "--port", "0", "--", "x"][..],
            &["set", "web", "--port", "0"],
            &["set", "web", "--port", "65536"],
        ] {
            let error = parse(words).err().expect("the port is refused");
            assert_eq!(error.kind(), ErrorKind::ValueValidation, "{words:?}");
            let exit = CliExit::from(CliError::from(&error).kind());
            assert_eq!(exit, CliExit::InvalidInput, "{words:?}");
            assert_eq!(exit.code(), 4, "{words:?}");
            assert!(error.to_string().contains(PORT_FORM), "{error}");
        }
    }

    /// A ports change is summarised by its ports, or as cleared.
    #[test]
    fn set_summarises_a_ports_change() {
        let replaced = ProcessChange::builder()
            .ports(Some(ports(&[5173, 3000])))
            .build();
        assert_eq!(
            Report::from(&running_view(&replaced)).plain(),
            "◇ updated api  ports 3000, 5173"
        );
        let cleared = ProcessChange::builder()
            .ports(Some(DeclaredPorts::default()))
            .build();
        assert_eq!(
            Report::from(&running_view(&cleared)).plain(),
            "◇ updated api  ports cleared"
        );
    }

    /// The view of a change to the running `api`, `needs_restart` or not.
    fn running_view(change: &ProcessChange) -> SetView {
        let spec = ProcessSpec::builder()
            .name(ProcessName::try_new("api").unwrap())
            .command(CommandLine::try_new("bin/api").unwrap())
            .environment(Environment::empty())
            .autostart(true)
            .restart(RestartPolicy::Never)
            .stop(
                StopPolicy::builder()
                    .signal(StopSignal::Terminate)
                    .grace_period(StopGrace::try_new(Duration::from_secs(5)).unwrap())
                    .build(),
            )
            .build();
        SetView::builder()
            .project(
                ProjectIdentityView::builder()
                    .name(ProjectName::try_new("shop").unwrap())
                    .root(PathBuf::from("/p"))
                    .build(),
            )
            .process(DefinitionView::from(&spec))
            .changed(true)
            .running(true)
            .needs_restart(change.needs_restart())
            .changes(SetView::change_words(change))
            .build()
    }

    /// A set that changed nothing says so, with no restart hint, and its
    /// JSON says `changed: false`.
    #[test]
    fn a_set_that_changed_nothing_says_so() {
        let command = ProcessChange::builder()
            .command(Some(CommandLine::try_new("bin/api").unwrap()))
            .build();
        let view = SetView::builder()
            .project(running_view(&command).project().clone())
            .process(running_view(&command).process().clone())
            .changed(false)
            .running(true)
            .needs_restart(false)
            .changes(SetView::change_words(&command))
            .build();

        assert_eq!(
            Report::from(&view).plain(),
            format!("◇ api  {NOTHING_CHANGED}")
        );
        assert_eq!(serde_json::to_value(&view).unwrap()["changed"], false);
    }

    /// A running process is told to restart only for a change it reads at
    /// launch, never for its description or autostart.
    #[test]
    fn the_restart_hint_follows_what_changed() {
        let quiet = ProcessChange::builder()
            .description(FieldEdit::Clear)
            .autostart(Some(false))
            .build();
        assert_eq!(
            Report::from(&running_view(&quiet)).plain(),
            "◇ updated api  description cleared, autostart off"
        );

        let command = ProcessChange::builder()
            .command(Some(CommandLine::try_new("bin/api --v2").unwrap()))
            .build();
        assert!(
            Report::from(&running_view(&command))
                .plain()
                .contains("`muster restart 'api'`"),
            "{}",
            Report::from(&running_view(&command)).plain()
        );
    }

    /// An icon change reads `icon` or `icon cleared` and needs no restart.
    #[test]
    fn an_icon_change_is_named_and_needs_no_restart() {
        let set = ProcessChange::builder()
            .icon(FieldEdit::Set(ProcessIcon::Vite))
            .build();
        let cleared = ProcessChange::builder().icon(FieldEdit::Clear).build();

        assert_eq!(SetView::change_words(&set), vec!["icon"]);
        assert_eq!(
            Report::from(&running_view(&cleared)).plain(),
            "◇ updated api  icon cleared"
        );
    }

    /// Each kind of change is named in the summary, variables by name only.
    #[test]
    fn a_change_is_summarised_in_words() {
        let change = ProcessChange::builder()
            .working_dir(FieldEdit::Clear)
            .set_env(vec![(
                EnvName::try_new("PORT").unwrap(),
                EnvValue::try_new("secret").unwrap(),
            )])
            .restart(Some(RestartPolicy::OnFailure))
            .stop_grace(Some(StopGrace::try_new(Duration::from_secs(10)).unwrap()))
            .ready(FieldEdit::Clear)
            .build();

        assert_eq!(SetView::change_words(&change), vec![
            "cwd cleared",
            "env PORT",
            "restart on-failure",
            "stop-grace 10s",
            "ready cleared"
        ]);
    }
}
