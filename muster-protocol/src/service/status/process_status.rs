use std::time::Duration;

use getset::Getters;
use muster_domain::{
    port::ListeningSocket,
    process::{ProcessState, Readiness},
    value::{OutputCursor, Pid, ProcessName},
};
use serde::{Deserialize, Serialize};
use typed_builder::TypedBuilder;

use crate::service::{
    batch::state_goal::QUICK_EXIT_WINDOW,
    ports::port_block::PortBlock,
    status::{
        exit_reason::ExitReason, last_exit::LastExit, process_usage::ProcessUsage,
        stack_url::StackUrl,
    },
};

/// What `ps` shows for one supervised process.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Getters, TypedBuilder)]
#[getset(get = "pub")]
#[serde(rename_all = "kebab-case")]
pub struct ProcessStatus {
    /// The process's name within its project.
    name: ProcessName,
    /// Lifecycle state.
    #[serde(with = "crate::wire::form")]
    state: ProcessState,
    /// Whether its current run passed its readiness check.
    #[builder(default)]
    #[serde(with = "crate::wire::form")]
    ready: Readiness,
    /// OS process id while a child is live.
    pid: Option<Pid>,
    /// How long the live child has run.
    #[serde(with = "humantime_serde")]
    uptime: Option<Duration>,
    /// Times the process was restarted, by its policy or on request.
    restarts: u32,
    /// Latest sampled resource usage.
    usage: Option<ProcessUsage>,
    /// Writable clients attached to its terminal.
    attached: u32,
    /// The TCP ports its process tree was last seen listening on.
    #[builder(default)]
    #[serde(with = "crate::wire::form_list")]
    ports: Vec<ListeningSocket>,
    /// The URLs it serves: the one its readiness check declares, else one per
    /// detected port.
    #[builder(default)]
    urls: Vec<StackUrl>,
    /// Where its current run began in its output.
    #[builder(default)]
    run_start: Option<OutputCursor>,
    /// How its most recent child ended, while it is not running.
    last_exit: Option<LastExit>,
    /// How long a graceful stop waits before it kills.
    #[serde(with = "humantime_serde")]
    stop_grace: Duration,
    /// Why its last start was refused, while it is not running: another
    /// process holds a port it needs.
    #[builder(default)]
    blocked_on: Option<PortBlock>,
    /// The processes it starts after that are not up yet, while it waits on
    /// them.
    #[builder(default)]
    waiting_on: Vec<ProcessName>,
}

impl ProcessStatus {
    /// Whether it runs a child that started less than [`QUICK_EXIT_WINDOW`]
    /// ago, which may yet exit at once.
    pub fn in_quick_exit_window(&self) -> bool {
        self.state == ProcessState::Running
            && self.uptime.is_some_and(|uptime| uptime < QUICK_EXIT_WINDOW)
    }

    /// Whether its last run never launched, so it logged nothing.
    pub fn never_launched(&self) -> bool {
        self.last_exit
            .as_ref()
            .is_some_and(|exit| exit.reason() == ExitReason::FailedToStart)
    }
}
