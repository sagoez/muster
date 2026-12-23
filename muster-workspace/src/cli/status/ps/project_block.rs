use muster_domain::{
    config::{ProcessSpec, Stack},
    value::printable,
};
use muster_os::path::home_relative;
use muster_protocol::service::{ProcessStatus, ProjectStatus};
use strum::IntoEnumIterator;

use super::{
    occupancy_note::OccupancyNote,
    process_line::ProcessLine,
    ps_context::{PsContext, UNREAD_STACK},
};
use crate::cli::{
    present::next_step::NextSteps,
    rows::{
        columns::Columns,
        health::Health,
        report::{LABEL_GAP, SUMMARY_SEPARATOR, plain_line},
        row::Row,
        row_kind::{RowKind, dimmed},
    },
};

/// `ps` of a project with no processes.
const NO_PROCESSES: &str = "no processes";

/// One project's block in `ps`.
#[derive(Clone, Debug)]
pub(super) struct ProjectBlock<'a> {
    /// What the service runs of it.
    status: &'a ProjectStatus,
    /// How each of its processes stands, in order.
    healths: Vec<Health>,
    /// Its stored stack, when that reads.
    stack: Option<&'a Stack>,
    /// What to show besides, and how.
    context: &'a PsContext<'a>,
}

impl<'a> ProjectBlock<'a> {
    /// The block of `status`, shown as `context` asks.
    pub(super) fn new(status: &'a ProjectStatus, context: &'a PsContext<'a>) -> Self {
        Self {
            status,
            healths: status.processes().iter().map(Health::of_process).collect(),
            stack: context
                .stacks()
                .iter()
                .find(|stack| stack.project().root() == status.project().root()),
            context,
        }
    }

    /// Its heading, its processes, its problems, then the count by state and
    /// what to run next.
    pub(super) fn render(&self) -> String {
        let steps = self.context.next_steps(self.status.project());
        let mut lines = vec![self.heading(), String::new()];
        if self.status.processes().is_empty() {
            let empty = Row::unlabeled(RowKind::Idle, NO_PROCESSES);
            lines.push(plain_line(&empty, Columns::default()));
            lines.extend(steps.add_one());
            return lines.join("\n");
        }
        let rows = self.rows();
        let columns = Columns::of(&rows);
        lines.extend(rows.iter().map(|row| plain_line(row, columns)));
        lines.push(String::new());
        lines.push(self.summary());
        lines.extend(self.next_step(steps).map(|step| printable(&step)));
        lines.join("\n")
    }

    /// The project's name, its folder with `~` for the home folder, and who
    /// is in it.
    fn heading(&self) -> String {
        let project = self.status.project();
        let shown = home_relative(project.root().as_ref(), self.context.home().as_deref());
        let folder = format!("{shown}{}", OccupancyNote(self.status));
        format!(
            "{}{LABEL_GAP}{}",
            printable(project.name().as_ref()),
            dimmed(&printable(&folder))
        )
    }

    /// A row per process, then one saying why the stack could not be read and
    /// one per stored problem.
    fn rows(&self) -> Vec<Row> {
        let processes = self.listed().map(|(process, health)| {
            ProcessLine::builder()
                .project(self.status.project())
                .process(process)
                .health(health)
                .stack(self.stack)
                .context(self.context)
                .build()
                .row()
        });
        let unread = self
            .context
            .unread()
            .iter()
            .filter(|(root, _)| root == self.status.project().root())
            .map(|(_, why)| format!("{UNREAD_STACK}{why}"));
        let problems = self
            .stack
            .into_iter()
            .flat_map(|stack| stack.processes())
            .filter_map(ProcessSpec::stored_problem)
            .map(|problem| problem.to_string());
        processes
            .chain(
                unread
                    .chain(problems)
                    .map(|line| Row::unlabeled(RowKind::Hint, line)),
            )
            .collect()
    }

    /// Each process with how it stands.
    fn listed(&self) -> impl Iterator<Item = (&'a ProcessStatus, Health)> {
        self.status
            .processes()
            .iter()
            .zip(self.healths.iter().copied())
    }

    /// What to run next, from `steps`: the log of the first failed process
    /// that launched; the notices when every failed one never launched and so
    /// logged nothing; or, with every process down, `up` when one of them
    /// autostarts, else a start of the first.
    fn next_step(&self, steps: NextSteps<'_>) -> Option<String> {
        let failed: Vec<&ProcessStatus> = self
            .listed()
            .filter(|(_, health)| *health == Health::Failed)
            .map(|(process, _)| process)
            .collect();
        if let Some(first) = failed.iter().find(|process| !process.never_launched()) {
            return steps.see_why(first.name());
        }
        if !failed.is_empty() {
            return steps.see_why_not_launched();
        }
        if !self.healths.iter().all(|health| health.is_down()) {
            return None;
        }
        if self.autostarts_any() {
            steps.start_them()
        } else {
            steps.start_it(self.status.processes().first()?.name())
        }
    }

    /// Whether one of its processes is stored to autostart.
    fn autostarts_any(&self) -> bool {
        self.status.processes().iter().any(|process| {
            self.stack
                .and_then(|stack| stack.process(process.name()))
                .is_some_and(|spec| *spec.autostart())
        })
    }

    /// The count of its processes by state, in [`Health`]'s order, zero
    /// counts left out.
    fn summary(&self) -> String {
        Health::iter()
            .filter_map(|health| {
                let count = self.healths.iter().filter(|&&each| each == health).count();
                (count > 0).then(|| format!("{count} {health}"))
            })
            .collect::<Vec<_>>()
            .join(SUMMARY_SEPARATOR)
    }
}
