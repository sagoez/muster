use std::collections::HashSet;

use getset::Getters;
use typed_builder::TypedBuilder;

use crate::{
    config::{ConfigError, ImportMode, ImportPlan, ProcessSpec, StartAfter, StartOrderError},
    project::Project,
    value::ProcessName,
};

/// Most processes one project holds, so its stack listing stays bounded.
pub const PROCESSES_MAX: usize = 100;

/// A project and the processes defined in it, in insertion order.
#[derive(Clone, Debug, PartialEq, Eq, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct Stack {
    /// The project the processes belong to.
    project: Project,
    /// Its process definitions, unique by NFC key.
    processes: Vec<ProcessSpec>,
}

impl Stack {
    /// The process whose name has the same key as `name`.
    pub fn process(&self, name: &ProcessName) -> Option<&ProcessSpec> {
        let key = name.key();
        self.processes.iter().find(|spec| spec.name().key() == key)
    }

    /// The process named `name`.
    ///
    /// # Errors
    /// Returns [`ConfigError::UnknownProcess`] listing the defined names when
    /// there is none.
    pub fn require(&self, name: &ProcessName) -> Result<&ProcessSpec, ConfigError> {
        self.process(name)
            .ok_or_else(|| ConfigError::UnknownProcess {
                name: name.clone(),
                valid: self.names(),
            })
    }

    /// Whether `up` starts any of its processes.
    pub fn autostarts_any(&self) -> bool {
        self.processes.iter().any(|spec| *spec.autostart())
    }

    /// Every defined name, in stack order.
    pub fn names(&self) -> Vec<ProcessName> {
        self.processes
            .iter()
            .map(|spec| spec.name().clone())
            .collect()
    }

    /// Refuses two specs whose names share a key.
    ///
    /// # Errors
    /// Returns [`ConfigError::DuplicateProcessName`] naming the second of them.
    pub fn check_unique(processes: &[ProcessSpec]) -> Result<(), ConfigError> {
        let mut seen = HashSet::new();
        match processes
            .iter()
            .find(|spec| !seen.insert(spec.name().key()))
        {
            Some(duplicate) => Err(ConfigError::DuplicateProcessName {
                name: duplicate.name().clone(),
            }),
            None => Ok(()),
        }
    }

    /// Refuses a project that would hold `count` processes, past
    /// [`PROCESSES_MAX`].
    ///
    /// # Errors
    /// Returns [`ConfigError::TooManyProcesses`] naming the count.
    pub fn check_count(count: usize) -> Result<(), ConfigError> {
        if count > PROCESSES_MAX {
            return Err(ConfigError::TooManyProcesses { found: count });
        }
        Ok(())
    }

    /// What importing `incoming` under `mode` adds, updates and removes. An
    /// incoming definition equal to the stored one is neither added nor updated.
    ///
    /// # Errors
    /// Returns [`ConfigError::DuplicateProcessName`] when `incoming` repeats a
    /// name, and [`ConfigError::ImportConflict`] listing every already-defined
    /// name under [`ImportMode::Strict`], [`ConfigError::TooManyProcesses`]
    /// when the project would end up past [`PROCESSES_MAX`], and
    /// [`ConfigError::OverCap`] for a definition it writes past a cap; one
    /// equal to the stored definition is not written, so it is never refused.
    pub fn plan_import(
        &self,
        incoming: &[ProcessSpec],
        mode: ImportMode,
    ) -> Result<ImportPlan, ConfigError> {
        Self::check_unique(incoming)?;
        let (existing, added): (Vec<&ProcessSpec>, Vec<&ProcessSpec>) = incoming
            .iter()
            .partition(|spec| self.process(spec.name()).is_some());
        if mode == ImportMode::Strict && !existing.is_empty() {
            return Err(ConfigError::ImportConflict {
                names: names_of(&existing),
            });
        }
        let updated: Vec<&ProcessSpec> = existing
            .into_iter()
            .filter(|spec| self.process(spec.name()) != Some(*spec))
            .collect();
        let removed = match mode {
            ImportMode::Replace => {
                let kept: HashSet<String> = incoming.iter().map(|spec| spec.name().key()).collect();
                self.processes
                    .iter()
                    .filter(|spec| !kept.contains(&spec.name().key()))
                    .map(|spec| spec.name().clone())
                    .collect()
            },
            ImportMode::Strict | ImportMode::Merge => Vec::new(),
        };
        Self::check_count(self.processes.len() + added.len() - removed.len())?;
        for spec in added.iter().chain(&updated) {
            spec.check_caps()?;
        }
        Ok(ImportPlan::builder()
            .added(names_of(&added))
            .updated(names_of(&updated))
            .removed(removed)
            .build())
    }

    /// Refuses a start order no supervisor could follow, or that an export
    /// could not import again: a list naming a process twice, a process
    /// starting after one the project does not define, or processes starting
    /// after each other in a loop, a process after itself included.
    ///
    /// # Errors
    /// Returns the refusals of [`StartAfter::listed`] for a stored list,
    /// [`StartOrderError::Unknown`] for the first name no process has, then
    /// [`StartOrderError::Cycle`] for the first loop found.
    pub fn check_order(&self) -> Result<(), StartOrderError> {
        for spec in &self.processes {
            StartAfter::listed(spec.after().iter().cloned())?;
            if let Some(target) = spec
                .after()
                .iter()
                .find(|target| self.process(target).is_none())
            {
                return Err(StartOrderError::Unknown {
                    name: spec.name().clone(),
                    target: target.clone(),
                    valid: self.names(),
                });
            }
        }
        let mut done = HashSet::new();
        for start in 0..self.processes.len() {
            if let Some(names) = self.loop_through(start, &mut Vec::new(), &mut done) {
                return Err(StartOrderError::Cycle { names });
            }
        }
        Ok(())
    }

    /// The processes that start after `name`, in stack order, itself left out.
    pub fn dependents_of(&self, name: &ProcessName) -> Vec<ProcessName> {
        let key = name.key();
        self.processes
            .iter()
            .filter(|spec| spec.name().key() != key && spec.after().names_process(name))
            .map(|spec| spec.name().clone())
            .collect()
    }

    /// The loop of processes starting after each other that a walk from the
    /// process at `at` reaches, along `path`; `done` holds those whose every
    /// walk was already followed.
    fn loop_through(
        &self,
        at: usize,
        path: &mut Vec<usize>,
        done: &mut HashSet<usize>,
    ) -> Option<Vec<ProcessName>> {
        if let Some(start) = path.iter().position(|&visited| visited == at) {
            return Some(
                path[start..]
                    .iter()
                    .map(|&index| self.processes[index].name().clone())
                    .collect(),
            );
        }
        if done.contains(&at) {
            return None;
        }
        path.push(at);
        for target in self.processes[at].after() {
            let key = target.key();
            if let Some(next) = self
                .processes
                .iter()
                .position(|spec| spec.name().key() == key)
                && let Some(found) = self.loop_through(next, path, done)
            {
                return Some(found);
            }
        }
        path.pop();
        done.insert(at);
        None
    }
}

/// The names of `specs`, in order.
fn names_of(specs: &[&ProcessSpec]) -> Vec<ProcessName> {
    specs.iter().map(|spec| spec.name().clone()).collect()
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, time::Duration};

    use super::*;
    use crate::{
        config::{Environment, StartAfter},
        process::{ReadyCheck, ReadyProbe, RestartPolicy, StopPolicy, StopSignal},
        value::{CommandLine, PositiveDuration, ProjectName, ProjectRoot, StopGrace},
    };

    /// `café` with a precomposed `é`.
    const CAFE_COMPOSED: &str = "caf\u{e9}";
    /// `café` with `e` and a combining acute accent.
    const CAFE_DECOMPOSED: &str = "cafe\u{301}";

    /// A definition of `name` running `command`.
    fn spec(name: &str, command: &str) -> ProcessSpec {
        ProcessSpec::builder()
            .name(ProcessName::try_new(name).unwrap())
            .command(CommandLine::try_new(command).unwrap())
            .environment(Environment::empty())
            .autostart(false)
            .restart(RestartPolicy::Never)
            .stop(
                StopPolicy::builder()
                    .signal(StopSignal::Terminate)
                    .grace_period(StopGrace::try_new(Duration::from_secs(5)).unwrap())
                    .build(),
            )
            .build()
    }

    /// A stack of `processes`.
    fn stack(processes: Vec<ProcessSpec>) -> Stack {
        let root = ProjectRoot::try_new(PathBuf::from("/home/me/shop")).unwrap();
        Stack::builder()
            .project(
                Project::builder()
                    .root(root)
                    .name(ProjectName::try_new("shop").unwrap())
                    .build(),
            )
            .processes(processes)
            .build()
    }

    /// The process names `raw`.
    fn names(raw: &[&str]) -> Vec<ProcessName> {
        raw.iter()
            .map(|name| ProcessName::try_new(*name).unwrap())
            .collect()
    }

    /// The stack an import is planned against.
    fn current() -> Stack {
        stack(vec![spec("web", "npm run dev"), spec("api", "cargo run")])
    }

    #[test]
    fn finds_a_process_by_nfc_key() {
        let stack = stack(vec![spec(CAFE_COMPOSED, "true")]);

        assert!(
            stack
                .process(&ProcessName::try_new(CAFE_DECOMPOSED).unwrap())
                .is_some()
        );
        assert!(matches!(
            stack.require(&ProcessName::try_new("tea").unwrap()),
            Err(ConfigError::UnknownProcess { valid, .. }) if valid == names(&[CAFE_COMPOSED])
        ));
    }

    #[test]
    fn check_unique_refuses_names_equal_in_normal_form_c() {
        let error =
            Stack::check_unique(&[spec(CAFE_COMPOSED, "true"), spec(CAFE_DECOMPOSED, "true")])
                .unwrap_err();

        assert!(matches!(
            error,
            ConfigError::DuplicateProcessName { name } if name.as_ref() == CAFE_DECOMPOSED
        ));
        assert!(Stack::check_unique(&[spec("web", "true"), spec("api", "true")]).is_ok());
    }

    #[test]
    fn strict_import_adds_new_names() {
        let plan = current()
            .plan_import(&[spec("worker", "bin/worker")], ImportMode::Strict)
            .unwrap();

        assert_eq!(*plan.added(), names(&["worker"]));
        assert!(plan.updated().is_empty());
        assert!(plan.removed().is_empty());
    }

    /// Strict refuses every already-defined name, even an identical definition.
    #[test]
    fn strict_import_refuses_every_defined_name() {
        let error = current()
            .plan_import(
                &[
                    spec("web", "npm run dev"),
                    spec("worker", "bin/worker"),
                    spec("api", "cargo run --release"),
                ],
                ImportMode::Strict,
            )
            .unwrap_err();

        assert!(matches!(
            error,
            ConfigError::ImportConflict { names: conflicts } if conflicts == names(&["web", "api"])
        ));
    }

    #[test]
    fn merge_import_updates_changed_names_and_keeps_the_rest() {
        let plan = current()
            .plan_import(
                &[
                    spec("web", "npm run dev"),
                    spec("api", "cargo run --release"),
                    spec("worker", "bin/worker"),
                ],
                ImportMode::Merge,
            )
            .unwrap();

        assert_eq!(*plan.added(), names(&["worker"]));
        assert_eq!(*plan.updated(), names(&["api"]));
        assert!(plan.removed().is_empty());
    }

    #[test]
    fn replace_import_removes_names_the_file_leaves_out() {
        let plan = current()
            .plan_import(
                &[
                    spec("api", "cargo run --release"),
                    spec("worker", "bin/worker"),
                ],
                ImportMode::Replace,
            )
            .unwrap();

        assert_eq!(*plan.added(), names(&["worker"]));
        assert_eq!(*plan.updated(), names(&["api"]));
        assert_eq!(*plan.removed(), names(&["web"]));
    }

    #[test]
    fn replacing_with_the_same_stack_changes_nothing() {
        let plan = current()
            .plan_import(current().processes(), ImportMode::Replace)
            .unwrap();

        assert!(plan.is_empty());
    }

    /// The file carries readiness, so dropping a stored check is a change.
    #[test]
    fn a_dropped_readiness_check_counts_as_a_change() {
        let check = ReadyCheck::builder()
            .probe(ReadyProbe::from_stored("port", "3000").unwrap())
            .timeout(PositiveDuration::try_new(Duration::from_secs(30)).unwrap())
            .build();
        let stored = stack(vec![spec("web", "npm run dev").with_ready(Some(check))]);

        let plan = stored
            .plan_import(&[spec("web", "npm run dev")], ImportMode::Merge)
            .unwrap();

        assert_eq!(*plan.updated(), names(&["web"]));
    }

    /// `name` running `true`, starting after `after`.
    fn after(name: &str, after: &[&str]) -> ProcessSpec {
        spec(name, "true").with_after(StartAfter::listed(names(after)).unwrap())
    }

    /// A start order naming only defined processes, with no loop, passes;
    /// one naming a process the project lacks is refused naming both and
    /// listing the defined names.
    #[test]
    fn an_order_must_name_defined_processes() {
        let fine = stack(vec![
            after("api", &["db", "cache"]),
            spec("db", "true"),
            after("cache", &["db"]),
        ]);
        assert_eq!(fine.check_order(), Ok(()));

        let refused = stack(vec![after("api", &["dbb"]), spec("db", "true")])
            .check_order()
            .unwrap_err();
        assert_eq!(refused, StartOrderError::Unknown {
            name: names(&["api"])[0].clone(),
            target: names(&["dbb"])[0].clone(),
            valid: names(&["api", "db"]),
        });
        assert_eq!(
            refused.to_string(),
            "'api' starts after 'dbb', which is not a process in this project; processes: 'api', 'db'"
        );
    }

    /// A process after itself, or processes after each other in a longer
    /// loop, are refused naming the loop in the order it waits.
    #[test]
    fn an_order_refuses_a_loop() {
        assert_eq!(
            stack(vec![after("api", &["api"])]).check_order(),
            Err(StartOrderError::Cycle {
                names: names(&["api"])
            })
        );
        let looped = stack(vec![
            spec("web", "true"),
            after("api", &["db"]),
            after("db", &["cache"]),
            after("cache", &["api"]),
        ]);
        let refused = looped.check_order().unwrap_err();
        assert_eq!(refused, StartOrderError::Cycle {
            names: names(&["api", "db", "cache"])
        });
        assert_eq!(
            refused.to_string(),
            "'api', 'db', 'cache' start after each other in a loop, so none would ever start"
        );
    }

    /// A stored list naming a process twice, which no write lets in, is
    /// refused, so an export never writes a file its import refuses.
    #[test]
    fn an_order_refuses_a_stored_repeat() {
        let repeated = spec("api", "true").with_after(StartAfter::stored(names(&["db", "db"])));
        assert_eq!(
            stack(vec![repeated, spec("db", "true")]).check_order(),
            Err(StartOrderError::Repeated {
                target: names(&["db"])[0].clone()
            })
        );
    }

    /// The processes starting after one are listed in stack order, by key.
    #[test]
    fn dependents_are_those_naming_the_process() {
        let stacked = stack(vec![
            after("api", &["db"]),
            spec("db", "true"),
            after("worker", &["db", "api"]),
        ]);

        assert_eq!(
            stacked.dependents_of(&names(&["db"])[0]),
            names(&["api", "worker"])
        );
        assert_eq!(
            stacked.dependents_of(&names(&["api"])[0]),
            names(&["worker"])
        );
        assert!(stacked.dependents_of(&names(&["worker"])[0]).is_empty());
    }

    #[test]
    fn every_mode_refuses_a_repeated_name() {
        for mode in [ImportMode::Strict, ImportMode::Merge, ImportMode::Replace] {
            assert!(matches!(
                current().plan_import(&[spec("x", "true"), spec("x", "false")], mode),
                Err(ConfigError::DuplicateProcessName { .. })
            ));
        }
    }
}
