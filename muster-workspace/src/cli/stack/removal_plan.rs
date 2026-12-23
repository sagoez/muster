use std::time::SystemTime;

use getset::Getters;
use muster_application::StackEditor;
use muster_client::{
    Action, ProcessNames, ProjectIdentityView, RemovedView, ServiceClient, SettleWatch, Settling,
};
use muster_domain::{
    config::{ConfigError, Stack, StartOrderError},
    coordination::Author,
    port::StackStore,
    project::Project,
    value::{ProcessName, ProcessRef},
};
use typed_builder::TypedBuilder;

use crate::cli::{failure::error::CliError, stack::rm::RmView};

/// A `muster rm` checked and ready: the processes to remove, each after those
/// among them that start after it. Nothing is removed yet.
#[derive(Debug, Clone, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct RemovalPlan {
    /// The project they are in.
    project: Project,
    /// The processes, in the order they are removed.
    names: Vec<ProcessName>,
}

impl RemovalPlan {
    /// Finds the processes of `project` that `names` mean, checked all together
    /// before anything is removed, in an order that removes each after the
    /// processes among them that start after it.
    ///
    /// # Errors
    /// Returns the [`CliError`] of the first name that matches no single
    /// process, and [`StartOrderError::Needed`] for one a process left in the
    /// stack starts after; nothing is removed then.
    pub fn of(
        store: &dyn StackStore,
        project: &Project,
        names: &[ProcessRef],
    ) -> Result<Self, CliError> {
        let stack = store
            .stack(project.root())?
            .ok_or_else(|| ConfigError::UnknownProject {
                root: project.root().as_ref().clone(),
            })?;
        let mut resolved: Vec<ProcessName> = Vec::new();
        for name in names {
            let found = ProcessNames::new(project, stack.names()).resolve(name)?;
            if !resolved.iter().any(|seen| seen.key() == found.key()) {
                resolved.push(found);
            }
        }
        for name in &resolved {
            let left: Vec<ProcessName> = stack
                .dependents_of(name)
                .into_iter()
                .filter(|dependent| !Self::holds(&resolved, dependent))
                .collect();
            if !left.is_empty() {
                return Err(ConfigError::from(StartOrderError::Needed {
                    name: name.clone(),
                    dependents: left,
                })
                .into());
            }
        }
        Ok(Self::builder()
            .project(project.clone())
            .names(Self::dependents_first(&stack, resolved))
            .build())
    }

    /// `names` reordered so each comes after those among them that start after
    /// it; a loop stored by hand keeps the order given for what it leaves.
    fn dependents_first(stack: &Stack, mut names: Vec<ProcessName>) -> Vec<ProcessName> {
        let mut ordered = Vec::with_capacity(names.len());
        while !names.is_empty() {
            let next = names
                .iter()
                .position(|name| {
                    stack
                        .dependents_of(name)
                        .iter()
                        .all(|dependent| !Self::holds(&names, dependent))
                })
                .unwrap_or_default();
            ordered.push(names.remove(next));
        }
        ordered
    }

    /// Whether `names` holds `name`, by key.
    fn holds(names: &[ProcessName], name: &ProcessName) -> bool {
        names.iter().any(|held| held.key() == name.key())
    }

    /// Removes them from their project, one stored removal each, then waits for
    /// the service to stop the ones that ran and reports what became of them.
    /// `watch` hears what is still stopping.
    ///
    /// # Errors
    /// Returns a [`CliError`] when the service cannot be reached, a removal is
    /// refused, or the wait is interrupted.
    pub fn carry_out(
        &self,
        client: &ServiceClient,
        editor: &StackEditor<'_>,
        watch: &mut dyn SettleWatch,
    ) -> Result<RmView, CliError> {
        let before = client.for_project(&self.project).status()?;
        watch.ready_to_send()?;
        let sent = SystemTime::now();
        for name in &self.names {
            editor.remove(self.project.root(), name, &Author::human())?;
        }
        let report = client.for_project(&self.project).settle(
            Settling::builder()
                .action(Action::Remove)
                .before(&before)
                .names(&self.names)
                .sent(sent)
                .build(),
            watch,
        )?;
        Ok(RmView::builder()
            .project(ProjectIdentityView::from(&self.project))
            .removed(report.processes().iter().map(RemovedView::from).collect())
            .failed(report.failed())
            .report(report)
            .build())
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, iter};

    use clap::Parser;
    use muster_store::test_support::fresh_store;

    use super::{super::add_args::AddArgs, *};
    use crate::cli::command_line::{
        args::Args, command::Command, fake_ports::FakePorts, invocation::Invocation,
    };

    /// `muster add <words>` parsed.
    fn add_args(words: &[&str]) -> AddArgs {
        match Args::try_parse_from(
            iter::once("muster")
                .chain(["add"])
                .chain(words.iter().copied()),
        )
        .unwrap()
        .into_command()
        {
            Some(Command::Add(args)) => args,
            _ => panic!("add parses as add"),
        }
    }

    /// The process name or reference `raw`.
    fn named(raw: &str) -> ProcessRef {
        ProcessRef::try_new(raw).unwrap()
    }

    /// Removing a process with what starts after it, in either order, removes
    /// the dependent first; leaving that dependent behind is refused before
    /// anything is removed.
    #[test]
    fn a_removal_orders_dependents_first_and_refuses_leaving_one() {
        let (store, scratch) = fresh_store();
        let dir = scratch.path().join("shop");
        fs::create_dir_all(&dir).unwrap();
        let fakes = FakePorts::new(store);
        let invocation = Invocation::new(Some(dir.to_str().unwrap().to_string()), &fakes);
        add_args(&["web", "--", "bin/web"])
            .add_to(&invocation)
            .unwrap();
        add_args(&["db", "--", "bin/db"])
            .add_to(&invocation)
            .unwrap();
        add_args(&["api", "--after", "db", "--", "bin/api"])
            .add_to(&invocation)
            .unwrap();
        let store = invocation.store().unwrap();
        let project = invocation.project(store.as_ref()).unwrap();

        let ordered = RemovalPlan::of(store.as_ref(), &project, &[
            named("web"),
            named("db"),
            named("api"),
        ])
        .unwrap();
        assert_eq!(
            ordered
                .names()
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            ["web", "api", "db"]
        );

        let refused = RemovalPlan::of(store.as_ref(), &project, &[named("web"), named("db")])
            .map(|_| ())
            .unwrap_err();
        assert!(
            refused
                .to_string()
                .contains("'db' is in the after of 'api'"),
            "{refused}"
        );
    }
}
