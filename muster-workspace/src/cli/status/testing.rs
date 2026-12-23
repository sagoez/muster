//! The projects, processes and notices the CLI's report tests share.

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::PathBuf,
    time::{Duration, SystemTime},
};

use muster_client::{NoticeView, ProjectIdentityView};
use muster_domain::{
    config::{Environment, ProcessSpec, Stack},
    port::{ListeningSocket, PortOccupant},
    process::{ProcessState, Readiness, RestartPolicy, StopPolicy, StopSignal},
    project::Project,
    pty::{ExitCause, ExitOutcome, SignalName},
    value::{
        CommandLine, IdleStop, LocalPort, Pid, PositiveDuration, ProcessName, ProjectName,
        ProjectRoot, StopGrace,
    },
};
use muster_protocol::service::{
    ExitReason, LastExit, Notice, NoticeLevel, OccupancyStatus, PortBlock, PortHolder, PortOwner,
    ProcessStatus, ProcessUsage, ProjectStatus,
};

/// The folder of the project every fixture belongs to.
pub(crate) const PROJECT: &str = "/home/me/shop";

/// A second project for `ps --all`.
pub(crate) const OTHER_PROJECT: &str = "/home/me/blog";

/// A fixed instant fixtures are timed from.
pub(crate) const EPOCH_OFFSET: Duration = Duration::from_secs(1_800_000_000);

/// A stop grace fixtures run with.
pub(crate) const GRACE: Duration = Duration::from_secs(5);

/// The reason the starter's failed process gives in its log.
pub(crate) const CONFLICT: &str =
    "Conflict. The container name \"/pubsub-emulator\" is already in use by…";

/// The process name `name`.
pub(crate) fn name(name: &str) -> ProcessName {
    ProcessName::try_new(name).unwrap()
}

/// The project called `name` at `root`.
pub(crate) fn project_at(name: &str, root: &str) -> Project {
    Project::builder()
        .root(ProjectRoot::try_new(PathBuf::from(root)).unwrap())
        .name(ProjectName::try_new(name).unwrap())
        .build()
}

/// The shop project.
pub(crate) fn shop_project() -> Project {
    project_at("shop", PROJECT)
}

/// The shop project as `--json` names it.
pub(crate) fn shop_view() -> ProjectIdentityView {
    ProjectIdentityView::from(&shop_project())
}

/// Process `named` in `state`, with usage while it has `pid`, and
/// `last_exit` while it does not.
pub(crate) fn process(
    named: &str,
    state: ProcessState,
    pid: Option<u32>,
    last_exit: Option<ExitOutcome>,
) -> ProcessStatus {
    let pid = pid.map(|raw| Pid::try_new(raw).unwrap());
    ProcessStatus::builder()
        .name(name(named))
        .state(state)
        .pid(pid)
        .uptime(pid.map(|_| Duration::from_millis(3_723_400)))
        .restarts(0)
        .usage(pid.map(|pid| {
            ProcessUsage::builder()
                .pid(pid)
                .cpu_percent(2.25)
                .memory_bytes(128 * 1024 * 1024)
                .build()
        }))
        .attached(0)
        .last_exit(last_exit.map(|outcome| {
            LastExit::builder()
                .reason(ExitReason::of(&outcome, false))
                .outcome(outcome)
                .build()
        }))
        .stop_grace(GRACE)
        .build()
}

/// A socket of `pid` listening on `port` at `address`.
pub(crate) fn listening(port: u16, address: IpAddr, pid: Pid) -> ListeningSocket {
    ListeningSocket::builder()
        .port(port)
        .address(address)
        .pid(pid)
        .build()
}

/// Process `named`, blocked from starting by `holder` on port `port`.
pub(crate) fn blocked(named: &str, port: u16, holder: PortOwner) -> ProcessStatus {
    let idle = process(named, ProcessState::Blocked, None, None);
    ProcessStatus::builder()
        .name(idle.name().clone())
        .state(*idle.state())
        .pid(None)
        .uptime(None)
        .restarts(0)
        .usage(None)
        .attached(0)
        .last_exit(None)
        .stop_grace(GRACE)
        .blocked_on(Some(
            PortBlock::builder()
                .port(LocalPort::try_new(port).unwrap())
                .holder(holder)
                .build(),
        ))
        .build()
}

/// Port `port` held by process `process` of project `project`.
pub(crate) fn held_by(project: &str, process: &str) -> PortOwner {
    PortOwner::Supervised(
        PortHolder::builder()
            .project(ProjectName::try_new(project).unwrap())
            .process(name(process))
            .build(),
    )
}

/// A port held by pid 4242, which muster does not run, whose command
/// line carries an escape sequence.
pub(crate) fn held_outside() -> PortOwner {
    PortOwner::Other(
        PortOccupant::builder()
            .pid(Pid::try_new(4242).unwrap())
            .command("python3 -m http.server 8000 \u{1b}[2J".to_string())
            .build(),
    )
}

/// A project two shells are in, with an attached process that restarted
/// and listens on two ports, a crashed one, a starting one, one killed
/// by a signal, and three a held port kept from starting: by another
/// project, by a process of its own, and by a process muster does not
/// run.
pub(crate) fn shop() -> ProjectStatus {
    let dev = process("dev server", ProcessState::Running, Some(4123), None);
    let child = Pid::try_new(4124).unwrap();
    let dev = ProcessStatus::builder()
        .name(dev.name().clone())
        .state(*dev.state())
        .ready(Readiness::Ready)
        .pid(*dev.pid())
        .uptime(*dev.uptime())
        .restarts(2)
        .usage(*dev.usage())
        .attached(1)
        .ports(vec![
            listening(5173, IpAddr::V6(Ipv6Addr::LOCALHOST), child),
            listening(3000, IpAddr::V4(Ipv4Addr::LOCALHOST), child),
            listening(5173, IpAddr::V4(Ipv4Addr::LOCALHOST), child),
        ])
        .last_exit(None)
        .stop_grace(Duration::from_millis(500))
        .build();
    ProjectStatus::builder()
        .project(shop_project())
        .occupancy(occupancy(2, None))
        .processes(vec![
            dev,
            process(
                "café",
                ProcessState::Crashed,
                None,
                Some(ExitOutcome::Failed(ExitCause::Status(127))),
            ),
            process("worker", ProcessState::Starting, None, None),
            process(
                "cron",
                ProcessState::Crashed,
                None,
                Some(ExitOutcome::Failed(ExitCause::Signal(
                    SignalName::try_new("sigkill").unwrap(),
                ))),
            ),
            blocked("web", 5173, held_by("admin site", "web")),
            blocked("api", 3000, held_by("shop", "dev server")),
            blocked("docs", 8000, held_outside()),
        ])
        .build()
}

/// A project with no processes and no shell in it, which stops in
/// 1733.4s.
pub(crate) fn blog() -> ProjectStatus {
    ProjectStatus::builder()
        .project(project_at("blog", OTHER_PROJECT))
        .processes(vec![])
        .occupancy(occupancy(0, Some(Duration::from_millis(1_733_400))))
        .build()
}

/// `shells` in a project that stops after 30m alone, `stops_in` from
/// now when its idle stop is pending.
pub(crate) fn occupancy(shells: u32, stops_in: Option<Duration>) -> OccupancyStatus {
    OccupancyStatus::builder()
        .shells(shells)
        .idle_stop(IdleStop::After(
            PositiveDuration::try_new(Duration::from_secs(1800)).unwrap(),
        ))
        .stops_in(stops_in)
        .build()
}

/// A notice of the shop project about `process`.
pub(crate) fn notice(process: Option<&str>, level: NoticeLevel, message: &str) -> Notice {
    Notice::builder()
        .at(SystemTime::UNIX_EPOCH + EPOCH_OFFSET)
        .project(Some(shop_project().root().clone()))
        .process(process.map(name))
        .level(level)
        .message(message.to_string())
        .build()
}

/// [`notice`] as `--json` shows it.
pub(crate) fn notice_view(process: Option<&str>, level: NoticeLevel, message: &str) -> NoticeView {
    NoticeView::for_project(&notice(process, level, message), &shop_project())
}

/// The shop's stack holding `named`, autostarting when `autostart`.
pub(crate) fn stack_of(named: &str, autostart: bool) -> Stack {
    Stack::builder()
        .project(shop_project())
        .processes(vec![
            ProcessSpec::builder()
                .name(name(named))
                .command(CommandLine::try_new("bin/run").unwrap())
                .environment(Environment::empty())
                .autostart(autostart)
                .restart(RestartPolicy::Never)
                .stop(
                    StopPolicy::builder()
                        .signal(StopSignal::Terminate)
                        .grace_period(StopGrace::try_new(GRACE).unwrap())
                        .build(),
                )
                .build(),
        ])
        .build()
}
