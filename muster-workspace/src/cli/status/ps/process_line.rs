use std::time::Duration;

use bytesize::ByteSize;
use muster_client::listening_ports;
use muster_domain::{
    config::Stack,
    project::Project,
    text::{ListForm, Mark, ValueList},
};
use muster_protocol::service::{LastExit, ProcessStatus};
use typed_builder::TypedBuilder;

use super::ps_context::PsContext;
use crate::cli::{
    rows::{
        health::Health,
        report::{SUMMARY_SEPARATOR, plural},
        row::Row,
    },
    status::{HeldPort, ShortDuration},
};

/// Opens a port among a process's facts.
const PORT_PREFIX: &str = ":";
/// What a starting process's line says until it is ready.
const NOT_READY_YET: &str = "not ready yet";
/// Opens the note naming what a waiting process starts after.
const WAITING_FOR: &str = "waiting for";
/// Opens how long a process has run.
const UP_WORD: &str = "up";
/// Follows the CPU share a process uses.
const PERCENT: &str = "%";
/// Digits after the point of that share.
const CPU_PRECISION: usize = 1;
/// Follows the count of a process's restarts: one.
const RESTART: &str = "restart";
/// Follows the count of a process's restarts: any other number.
const RESTARTS: &str = "restarts";
/// Says a client is attached; follows the count when there are several.
const ATTACHED: &str = "attached";
/// Opens the pid of a child that may still run unsupervised.
const PID_WORD: &str = "pid";
/// Follows how long ago a run ended.
const AGO: &str = "ago";
/// Opens the dimmed line holding a process's command, with `--commands`.
const COMMAND_MARK: &str = "$ ";

/// One process's line in `ps`.
#[derive(Clone, Copy, Debug, TypedBuilder)]
pub(super) struct ProcessLine<'a> {
    /// Its project.
    project: &'a Project,
    /// The process.
    process: &'a ProcessStatus,
    /// How it stands.
    health: Health,
    /// Its project's stored stack, when that reads.
    stack: Option<&'a Stack>,
    /// What to show besides, and how.
    context: &'a PsContext<'a>,
}

impl ProcessLine<'_> {
    /// Its mark, name, state word and facts, with why it failed, what keeps
    /// it from starting and, with `--commands`, its stored command under it.
    pub(super) fn row(&self) -> Row {
        let row = Row::stated(
            self.health.kind(),
            self.process.name().to_string(),
            self.health.to_string(),
            self.facts().join(SUMMARY_SEPARATOR),
        );
        let blocked = self
            .process
            .blocked_on()
            .as_ref()
            .map(|block| HeldPort(block).with_hint(self.project.name()));
        [self.reason(), blocked, self.waiting(), self.command()]
            .into_iter()
            .flatten()
            .fold(row, Row::with_note)
    }

    /// Why it failed, when that was read.
    fn reason(&self) -> Option<String> {
        self.context
            .reasons()
            .iter()
            .find(|reason| {
                reason.root() == self.project.root() && reason.name() == self.process.name()
            })
            .map(|reason| reason.text().clone())
    }

    /// What it waits for before it starts.
    fn waiting(&self) -> Option<String> {
        let waiting_on = self.process.waiting_on();
        (!waiting_on.is_empty()).then(|| {
            format!(
                "{WAITING_FOR} {}",
                ValueList::of_values(waiting_on)
                    .marked(Mark::Quote)
                    .written(ListForm::Commas)
            )
        })
    }

    /// Its stored command, when commands are shown.
    fn command(&self) -> Option<String> {
        self.stack
            .filter(|_| self.context.commands())
            .and_then(|stack| stack.process(self.process.name()))
            .map(|spec| format!("{COMMAND_MARK}{}", spec.command().as_ref()))
    }

    /// The facts its line carries, only those with a value.
    fn facts(&self) -> Vec<String> {
        let process = self.process;
        let mut facts = Vec::new();
        let ports = listening_ports(process);
        if !ports.is_empty() {
            facts.push(
                ValueList::of_values(ports.iter().map(|port| format!("{PORT_PREFIX}{port}")))
                    .written(ListForm::Spaces),
            );
        }
        if self.health == Health::Starting {
            facts.push(NOT_READY_YET.to_string());
        }
        if self.health == Health::Unsupervised
            && let Some(pid) = process.pid()
        {
            facts.push(format!("{PID_WORD} {pid}"));
        }
        if let Some(uptime) = process.uptime() {
            facts.push(format!("{UP_WORD} {}", ShortDuration(*uptime)));
        }
        if let Some(usage) = process.usage() {
            facts.push(format!("{:.CPU_PRECISION$}{PERCENT}", usage.cpu_percent()));
            facts.push(ByteSize::b(*usage.memory_bytes()).to_string());
        }
        let restarts = *process.restarts();
        if restarts > 0 {
            facts.push(format!(
                "{restarts} {}",
                plural(restarts as usize, RESTART, RESTARTS)
            ));
        }
        match *process.attached() {
            0 => {},
            1 => facts.push(ATTACHED.to_string()),
            many => facts.push(format!("{many} {ATTACHED}")),
        }
        if let Some(exit) = process.last_exit() {
            facts.push(exit.outcome().to_string());
            facts.extend(self.ended_ago(exit));
        }
        facts
    }

    /// How long ago the run `exit` ended, when that is known.
    fn ended_ago(&self, exit: &LastExit) -> Option<String> {
        let at = (*exit.at())?;
        let since = self
            .context
            .now()
            .duration_since(at)
            .unwrap_or(Duration::ZERO);
        Some(format!("{} {AGO}", ShortDuration(since)))
    }
}
