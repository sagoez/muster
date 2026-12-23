//! The start order: a launch is held while a process its pane starts after
//! is not up, and goes ahead once all of them are.

use muster_domain::{
    process::{ProcessState, Readiness},
    value::{PaneId, ProcessName},
};
use muster_protocol::service::LaunchEnvironment;

use crate::supervisor::{entity::Supervisor, run::waiting_start::WaitingStart};

impl Supervisor {
    /// Holds `pane`'s launch while a process it starts after is not up, and
    /// returns whether it held it. A held pane is waiting and launches once
    /// [`Self::release_waiting`] finds them all up, with `environment` when
    /// given. Only a start a command asked for, which carries `environment`,
    /// starts each target that runs nothing: a policy respawn never brings
    /// back a target the user stopped.
    pub(super) fn hold_for_start_order(
        &mut self,
        pane: PaneId,
        environment: Option<&LaunchEnvironment>,
    ) -> bool {
        let pending = self.not_yet_up(pane);
        if pending.is_empty() {
            return false;
        }
        let held = self.waiting.remove(&pane);
        let restarting = self
            .workspace
            .process(pane)
            .is_some_and(|process| *process.state() == ProcessState::Restarting)
            || held.as_ref().is_some_and(WaitingStart::restarting);
        let kept = environment
            .cloned()
            .or_else(|| held.and_then(WaitingStart::into_environment));
        self.waiting.insert(
            pane,
            WaitingStart::builder()
                .restarting(restarting)
                .environment(kept)
                .build(),
        );
        self.workspace.set_state(pane, ProcessState::Waiting);
        let Some(asked) = environment else {
            return true;
        };
        for target in pending {
            if self.runs_nothing(target) {
                self.restarts.end_streaks(target);
                self.spawn_with(target, Some(asked));
            }
        }
        true
    }

    /// Counts `pane`'s held launch as a restart once it goes ahead, as a
    /// restart the user asked for while it was held.
    pub(super) fn hold_as_restart(&mut self, pane: PaneId) {
        if let Some(held) = self.waiting.remove(&pane) {
            self.waiting.insert(pane, held.into_restart());
        }
    }

    /// Ends `pane`'s hold as its launch is refused, so nothing launches it
    /// later; a pane the refusal left waiting reads as exited.
    pub(super) fn end_hold(&mut self, pane: PaneId) {
        if self.waiting.remove(&pane).is_none() {
            return;
        }
        let still_waiting = self
            .workspace
            .process(pane)
            .is_some_and(|process| *process.state() == ProcessState::Waiting);
        if still_waiting {
            self.workspace.set_state(pane, ProcessState::Exited);
        }
    }

    /// Whether `pane` has a launch or adoption in flight, or a launch held
    /// for the processes it starts after.
    pub(crate) fn is_on_its_way(&self, pane: PaneId) -> bool {
        self.is_starting(pane) || self.waiting.contains_key(&pane)
    }

    /// Launches every held pane whose processes it starts after are all up
    /// now, in stack order.
    pub(crate) fn release_waiting(&mut self) {
        let ready: Vec<PaneId> = self
            .workspace
            .processes()
            .iter()
            .map(|process| *process.id())
            .filter(|pane| self.waiting.contains_key(pane) && self.not_yet_up(*pane).is_empty())
            .collect();
        for pane in ready {
            if self.waiting.contains_key(&pane) {
                self.spawn_with(pane, None);
            }
        }
    }

    /// The processes `pane` starts after that are not up yet, by name, in
    /// the order its definition lists them.
    pub(crate) fn waiting_on(&self, pane: PaneId) -> Vec<ProcessName> {
        self.not_yet_up(pane)
            .into_iter()
            .filter_map(|target| self.workspace.process(target))
            .map(|process| process.name().clone())
            .collect()
    }

    /// The panes of the processes `pane` starts after that are not up yet.
    fn not_yet_up(&self, pane: PaneId) -> Vec<PaneId> {
        let Some(process) = self.workspace.process(pane) else {
            return Vec::new();
        };
        process
            .after()
            .iter()
            .filter_map(|target| self.pane_named(target))
            .filter(|target| *target != pane && !self.is_up(*target))
            .collect()
    }

    /// Whether `pane` counts as up for those that start after it: running
    /// and past its readiness check when it has one, or left running by an
    /// earlier service that cannot be reached.
    fn is_up(&self, pane: PaneId) -> bool {
        if self.running_unsupervised_pid(pane).is_some() {
            return true;
        }
        self.is_live(pane)
            && !self.is_starting(pane)
            && self
                .readiness
                .get(&pane)
                .is_none_or(|readiness| readiness.state() == Readiness::Ready)
    }

    /// Whether `pane` runs nothing and has nothing on its way, so a process
    /// that starts after it starts it.
    fn runs_nothing(&self, pane: PaneId) -> bool {
        !self.is_starting(pane)
            && self
                .workspace
                .process(pane)
                .is_some_and(|process| !process.state().may_be_running())
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashMap,
        time::{Duration, Instant},
    };

    use crossbeam_channel::unbounded;
    use muster_domain::{
        config::{DeclaredPorts, ProcessSpec, StartAfter},
        process::{ReadyCheck, ReadyProbe, RestartPolicy},
        pty::{ExitOutcome, ProcessOutput},
        value::{LocalPort, PositiveDuration, ProjectName},
    };
    use muster_protocol::service::{
        PortHolder, ServiceResponse, StateGoal, WaitCondition, WaitSpec, WaitStatus,
    };

    use super::*;
    use crate::supervisor::testing::*;

    /// The port a test dependent declares.
    const DECLARED_PORT: u16 = 3000;

    /// How long a test readiness check waits before it times out.
    const READY_TIMEOUT: Duration = Duration::from_secs(30);
    /// The line a test readiness check waits for.
    const READY_LINE: &str = "listening";

    /// An autostarting `raw` that never restarts, starting after `after`.
    fn after(raw: &str, after: &[&str]) -> ProcessSpec {
        spec(raw, "true", RestartPolicy::Never)
            .with_after(StartAfter::listed(after.iter().map(|target| name(target))).unwrap())
    }

    /// `raw` as [`after`] makes it, ready once it prints [`READY_LINE`].
    fn checked(raw: &str, waits_on: &[&str]) -> ProcessSpec {
        after(raw, waits_on).with_ready(Some(
            ReadyCheck::builder()
                .probe(ReadyProbe::from_stored("log", READY_LINE).unwrap())
                .timeout(PositiveDuration::try_new(READY_TIMEOUT).unwrap())
                .build(),
        ))
    }

    /// The state of the process named `raw`.
    fn state_of(harness: &Harness, raw: &str) -> ProcessState {
        let pane = harness.supervisor().pane_named(&name(raw)).unwrap();
        *harness
            .supervisor()
            .workspace()
            .process(pane)
            .unwrap()
            .state()
    }

    /// What `ps` says `raw` waits on.
    fn shown_waiting_on(harness: &Harness, raw: &str) -> Vec<ProcessName> {
        harness
            .supervisor()
            .snapshot()
            .processes()
            .iter()
            .find(|process| process.name() == &name(raw))
            .unwrap()
            .waiting_on()
            .clone()
    }

    /// Feeds `bytes` as `raw`'s current run's output.
    fn print(harness: &mut Harness, raw: &str, bytes: &[u8]) {
        let pane = harness.supervisor().pane_named(&name(raw)).unwrap();
        let generation = harness.supervisor().current_generation(pane);
        harness.supervisor_mut().handle_output(
            pane,
            generation,
            ProcessOutput::Chunk(bytes.to_vec()),
        );
    }

    /// Ends `raw`'s current run with `outcome`.
    fn end(harness: &mut Harness, raw: &str, outcome: ExitOutcome) {
        let pane = harness.supervisor().pane_named(&name(raw)).unwrap();
        let generation = harness.supervisor().current_generation(pane);
        harness
            .supervisor_mut()
            .handle_output(pane, generation, ProcessOutput::Exited(outcome));
    }

    /// A process listed before the one it starts after waits, and launches
    /// as soon as that one is up, which without a readiness check is when it
    /// runs.
    #[test]
    fn a_process_launches_once_what_it_starts_after_runs() {
        let mut harness = Harness::over(Box::new(FakeRunner), &[
            after("api", &["db"]),
            after("db", &[]),
        ]);

        harness.up();

        assert_eq!(state_of(&harness, "db"), ProcessState::Running);
        assert_eq!(state_of(&harness, "api"), ProcessState::Running);
        assert!(shown_waiting_on(&harness, "api").is_empty());
    }

    /// With a readiness check, running is not enough: the process waits,
    /// shown waiting on it, until the check passes.
    #[test]
    fn a_process_waits_for_the_readiness_check_of_what_it_starts_after() {
        let mut harness = Harness::over(Box::new(FakeRunner), &[
            checked("db", &[]),
            after("api", &["db"]),
        ]);

        harness.up();
        assert_eq!(state_of(&harness, "db"), ProcessState::Running);
        assert_eq!(state_of(&harness, "api"), ProcessState::Waiting);
        assert_eq!(shown_waiting_on(&harness, "api"), [name("db")]);

        print(&mut harness, "db", format!("{READY_LINE}\n").as_bytes());

        assert_eq!(state_of(&harness, "api"), ProcessState::Running);
        assert!(shown_waiting_on(&harness, "api").is_empty());
    }

    /// Starting a process starts what it starts after that runs nothing, even
    /// a process `up` leaves alone.
    #[test]
    fn starting_a_process_starts_what_it_starts_after() {
        let mut harness = Harness::over(Box::new(FakeRunner), &[
            after("db", &[]).with_autostart(false),
            checked("cache", &["db"]).with_autostart(false),
            after("api", &["cache"]).with_autostart(false),
        ]);

        harness
            .supervisor_mut()
            .start(&name("api"), &LaunchEnvironment::default());

        assert_eq!(state_of(&harness, "db"), ProcessState::Running);
        assert_eq!(state_of(&harness, "cache"), ProcessState::Running);
        assert_eq!(state_of(&harness, "api"), ProcessState::Waiting);
        print(&mut harness, "cache", format!("{READY_LINE}\n").as_bytes());
        assert_eq!(state_of(&harness, "api"), ProcessState::Running);
    }

    /// A readiness check that times out never counts as up, so the process
    /// waits on.
    #[test]
    fn a_wait_outlasts_a_readiness_timeout() {
        let mut harness = Harness::over(Box::new(FakeRunner), &[
            checked("db", &[]),
            after("api", &["db"]),
        ]);
        harness.up();

        harness
            .supervisor_mut()
            .settle_waits(Instant::now() + READY_TIMEOUT + READY_TIMEOUT);

        assert_eq!(state_of(&harness, "api"), ProcessState::Waiting);
        assert_eq!(shown_waiting_on(&harness, "api"), [name("db")]);
    }

    /// Stopping a waiting process ends its wait, so what it waited on
    /// coming up later starts nothing.
    #[test]
    fn stopping_a_waiting_process_ends_its_wait() {
        let mut harness = Harness::over(Box::new(FakeRunner), &[
            checked("db", &[]),
            after("api", &["db"]),
        ]);
        harness.up();

        harness.supervisor_mut().stop(&name("api"));
        print(&mut harness, "db", format!("{READY_LINE}\n").as_bytes());

        assert_eq!(state_of(&harness, "api"), ProcessState::Exited);
        let api = harness.supervisor().pane_named(&name("api")).unwrap();
        assert!(!harness.supervisor().is_on_its_way(api));
    }

    /// Once running, a process is left alone when what it starts after
    /// crashes: the order only holds its start.
    #[test]
    fn a_crash_of_what_it_starts_after_leaves_a_running_process_alone() {
        let mut harness = Harness::over(Box::new(FakeRunner), &[
            after("db", &[]),
            after("api", &["db"]),
        ]);
        harness.up();

        end(&mut harness, "db", ExitOutcome::FAILED_UNKNOWN);

        assert_eq!(state_of(&harness, "db"), ProcessState::Crashed);
        assert_eq!(state_of(&harness, "api"), ProcessState::Running);
    }

    /// A wait for `running` on a start that is held, pinned past the
    /// generation before it as a `--wait` pins it, keeps waiting and answers
    /// once the held launch runs, never `not running` while it waits.
    #[test]
    fn a_wait_on_a_held_start_answers_once_it_runs() {
        let mut harness = Harness::over(Box::new(FakeRunner), &[
            checked("db", &[]).with_autostart(false),
            after("api", &["db"]).with_autostart(false),
        ]);
        let api = harness.supervisor().pane_named(&name("api")).unwrap();
        let before = harness.supervisor().current_generation(api);
        harness
            .supervisor_mut()
            .start(&name("api"), &LaunchEnvironment::default());
        let (reply, answers) = unbounded();
        let wait = WaitSpec::builder()
            .until(Some(WaitCondition::State(StateGoal::Running)))
            .since(None)
            .timeout(READY_TIMEOUT)
            .build();
        let prepared = harness
            .supervisor_mut()
            .prepare_wait(&name("api"), &wait)
            .unwrap();
        harness
            .supervisor_mut()
            .begin_wait(prepared, Some(before), reply);
        assert!(answers.try_recv().is_err(), "a held start is on its way");

        print(&mut harness, "db", format!("{READY_LINE}\n").as_bytes());
        harness
            .supervisor_mut()
            .settle_waits(Instant::now() + READY_TIMEOUT);

        let Ok(ServiceResponse::Waited(outcome)) = answers.try_recv() else {
            panic!("the wait answers once api runs");
        };
        assert_eq!(outcome.status(), WaitStatus::Matched);
    }

    /// A held launch refused when released, here by a held port, ends its
    /// hold: it is not on its way, and its target coming up again later
    /// launches nothing.
    #[test]
    fn a_launch_refused_on_release_ends_its_hold() {
        let mut harness = Harness::over(Box::new(FakeRunner), &[
            checked("db", &[]),
            after("api", &["db"]).with_ports(
                DeclaredPorts::of([LocalPort::try_new(DECLARED_PORT).unwrap()]).unwrap(),
            ),
        ]);
        harness.up();
        let holder = PortHolder::builder()
            .project(ProjectName::try_new("admin").unwrap())
            .process(name("web"))
            .build();
        harness
            .supervisor_mut()
            .set_held_ports(HashMap::from([(DECLARED_PORT, holder)]));

        print(&mut harness, "db", format!("{READY_LINE}\n").as_bytes());
        assert_eq!(state_of(&harness, "api"), ProcessState::Blocked);
        let api = harness.supervisor().pane_named(&name("api")).unwrap();
        assert!(!harness.supervisor().is_on_its_way(api));

        harness.supervisor_mut().set_held_ports(HashMap::new());
        harness
            .supervisor_mut()
            .restart(&name("db"), &LaunchEnvironment::default());
        print(&mut harness, "db", format!("{READY_LINE}\n").as_bytes());
        assert_eq!(state_of(&harness, "api"), ProcessState::Blocked);
    }

    /// A target left running unsupervised counts as up, so what waits on it
    /// is released then.
    #[test]
    fn a_target_left_unsupervised_releases_what_waits_on_it() {
        let orphan = Orphan::spawn();
        let mut harness = Harness::over(Box::new(FakeRunner), &[
            checked("db", &[]),
            after("api", &["db"]),
        ]);
        harness.up();
        assert_eq!(state_of(&harness, "api"), ProcessState::Waiting);
        let db = harness.supervisor().pane_named(&name("db")).unwrap();

        assert!(
            harness
                .supervisor_mut()
                .leave_unsupervised(db, orphan.pid(), None)
        );

        assert_eq!(state_of(&harness, "api"), ProcessState::Running);
        drop(orphan);
    }

    /// A dependent's policy respawn waits on a target the user stopped, but
    /// never starts it: only a start a command asked for does.
    #[test]
    fn a_policy_respawn_never_starts_a_stopped_target() {
        let mut harness = Harness::over(Box::new(FakeRunner), &[
            after("db", &[]),
            after("api", &["db"]).with_restart(RestartPolicy::Always),
        ]);
        harness.up();
        harness.supervisor_mut().stop(&name("db"));
        end(&mut harness, "db", ExitOutcome::FAILED_UNKNOWN);
        assert_eq!(state_of(&harness, "db"), ProcessState::Exited);

        end(&mut harness, "api", ExitOutcome::FAILED_UNKNOWN);
        let api = harness.supervisor().pane_named(&name("api")).unwrap();
        let respawn = harness.supervisor().current_generation(api);
        harness.supervisor_mut().handle_respawn(api, respawn);

        assert_eq!(state_of(&harness, "db"), ProcessState::Exited);
        assert_eq!(state_of(&harness, "api"), ProcessState::Waiting);
    }

    /// A restart asked for while the target is not up is held, starts the
    /// target, and counts as a restart once it launches.
    #[test]
    fn a_held_restart_counts_once_it_launches() {
        let mut harness = Harness::over(Box::new(FakeRunner), &[
            checked("db", &[]).with_autostart(false),
            after("api", &["db"]).with_autostart(false),
        ]);

        harness
            .supervisor_mut()
            .restart(&name("api"), &LaunchEnvironment::default());
        assert_eq!(state_of(&harness, "api"), ProcessState::Waiting);
        assert_eq!(state_of(&harness, "db"), ProcessState::Running);
        print(&mut harness, "db", format!("{READY_LINE}\n").as_bytes());

        assert_eq!(state_of(&harness, "api"), ProcessState::Running);
        let status = harness.supervisor().snapshot();
        let shown = status
            .processes()
            .iter()
            .find(|process| process.name() == &name("api"))
            .unwrap();
        assert_eq!(*shown.restarts(), 1);
    }

    /// Bringing the project down stops a waiting process, so nothing starts
    /// it once what it waited on comes up.
    #[test]
    fn down_ends_a_wait() {
        let mut harness = Harness::over(Box::new(FakeRunner), &[
            checked("db", &[]),
            after("api", &["db"]),
        ]);
        harness.up();

        let outcome = harness.supervisor_mut().down();
        assert!(outcome.acted().contains(&name("api")), "{outcome:?}");
        assert_eq!(state_of(&harness, "api"), ProcessState::Exited);
    }
}
