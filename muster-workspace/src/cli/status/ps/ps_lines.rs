//! `muster` and `muster ps`: one marked line per process under a heading
//! naming the project, why each failed process failed, a count by state and
//! what to run next, drawn by the same renderer as every other report.

use muster_protocol::service::ProjectStatus;

use super::{project_block::ProjectBlock, ps_context::PsContext};
use crate::cli::{
    present::next_step::UP_IN_A_PROJECT,
    rows::{columns::Columns, report::plain_line, row::Row, row_kind::RowKind},
};

/// `ps --all` when the service has no project loaded.
const NO_PROJECTS: &str = "no projects are loaded";

/// The `ps` lines of the projects listed.
#[derive(Clone, Copy, Debug)]
pub struct PsLines<'a> {
    /// What the service runs, by project.
    statuses: &'a [ProjectStatus],
    /// What to show besides, and how.
    context: &'a PsContext<'a>,
}

impl<'a> PsLines<'a> {
    /// The lines of `statuses`, shown as `context` asks.
    pub fn new(statuses: &'a [ProjectStatus], context: &'a PsContext<'a>) -> Self {
        Self { statuses, context }
    }

    /// One block per project with a blank line between them, styled for a
    /// terminal; anstream strips the styles where they cannot show.
    pub fn render(&self) -> String {
        if self.statuses.is_empty() {
            let empty = Row::unlabeled(RowKind::Idle, NO_PROJECTS);
            return format!(
                "{}\n{UP_IN_A_PROJECT}",
                plain_line(&empty, Columns::default())
            );
        }
        self.statuses
            .iter()
            .map(|status| ProjectBlock::new(status, self.context).render())
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

#[cfg(test)]
mod tests {
    use std::{
        net::{IpAddr, Ipv4Addr},
        path::PathBuf,
        slice,
        time::{Duration, SystemTime},
    };

    use anstream::adapter::strip_str;
    use muster_domain::{
        config::Stack,
        process::{ProcessState, Readiness},
        pty::{ExitCause, ExitOutcome},
        value::Pid,
    };
    use muster_protocol::service::{ExitReason, LastExit, ProcessStatus};

    use super::*;
    use crate::cli::status::{EMPTY_CELL, FailureReason, testing::*};

    /// The `ps` lines of `statuses`, naming each project in its next step
    /// when `name_project`, with `reasons`, unstyled, measured from the
    /// fixtures' instant and with `/home/me` as home.
    fn ps_lines(
        statuses: &[ProjectStatus],
        name_project: bool,
        reasons: &[FailureReason],
    ) -> String {
        ps_lines_over(statuses, name_project, reasons, &[])
    }

    /// [`ps_lines`] with `stacks` stored for the projects shown.
    fn ps_lines_over(
        statuses: &[ProjectStatus],
        name_project: bool,
        reasons: &[FailureReason],
        stacks: &[Stack],
    ) -> String {
        let context = PsContext::builder()
            .name_project(name_project)
            .stacks(stacks)
            .unread(&[])
            .commands(false)
            .reasons(reasons)
            .home(Some(PathBuf::from("/home/me")))
            .now(SystemTime::UNIX_EPOCH + EPOCH_OFFSET)
            .build();
        strip_str(&PsLines::new(statuses, &context).render()).to_string()
    }

    /// A project with one process failed two minutes ago, one running and
    /// ready, one still waiting on its readiness check after two restarts,
    /// and one never started.
    fn starter() -> ProjectStatus {
        let infra = process(
            "infra",
            ProcessState::Crashed,
            None,
            Some(ExitOutcome::Failed(ExitCause::Status(1))),
        );
        let ended = LastExit::builder()
            .reason(ExitReason::Crashed)
            .outcome(ExitOutcome::Failed(ExitCause::Status(1)))
            .at(Some(
                SystemTime::UNIX_EPOCH + EPOCH_OFFSET - Duration::from_secs(120),
            ))
            .build();
        let infra = ProcessStatus::builder()
            .name(infra.name().clone())
            .state(*infra.state())
            .pid(None)
            .uptime(None)
            .restarts(0)
            .usage(None)
            .attached(0)
            .last_exit(Some(ended))
            .stop_grace(GRACE)
            .build();
        let web = process("web", ProcessState::Running, Some(4200), None);
        let web = ProcessStatus::builder()
            .name(web.name().clone())
            .state(*web.state())
            .ready(Readiness::Ready)
            .pid(*web.pid())
            .uptime(*web.uptime())
            .restarts(0)
            .usage(*web.usage())
            .attached(1)
            .ports(vec![listening(
                3000,
                IpAddr::V4(Ipv4Addr::LOCALHOST),
                Pid::try_new(4200).unwrap(),
            )])
            .last_exit(None)
            .stop_grace(GRACE)
            .build();
        let worker = ProcessStatus::builder()
            .name(name("worker"))
            .state(ProcessState::Running)
            .ready(Readiness::Waiting)
            .pid(None)
            .uptime(None)
            .restarts(2)
            .usage(None)
            .attached(0)
            .last_exit(None)
            .stop_grace(GRACE)
            .build();
        ProjectStatus::builder()
            .project(project_at("starter", "/home/me/Work/starter"))
            .occupancy(occupancy(0, None))
            .processes(vec![
                infra,
                web,
                worker,
                process("analytics", ProcessState::Pending, None, None),
            ])
            .build()
    }

    /// The reason the starter's `infra` failed, as `ps` reads it.
    fn starter_reasons() -> Vec<FailureReason> {
        vec![
            FailureReason::builder()
                .root(starter().project().root().clone())
                .name(name("infra"))
                .text(CONFLICT.to_string())
                .whole(CONFLICT.to_string())
                .never_launched(false)
                .build(),
        ]
    }

    /// `ps` heads with the project and its folder under `~`, marks each
    /// process by how it stands, shows why the failed one failed, counts them
    /// failed first and says what to run next.
    #[test]
    fn ps_lines_snapshot() {
        insta::assert_snapshot!(
            "ps_lines",
            ps_lines(&[starter()], false, &starter_reasons())
        );
        insta::assert_snapshot!(
            "ps_lines_all",
            ps_lines(&[starter(), shop(), blog()], true, &starter_reasons())
        );
        insta::assert_snapshot!("ps_lines_none_loaded", ps_lines(&[], true, &[]));
    }

    /// A waiting process reads `waiting`, with what it waits for under it.
    #[test]
    fn ps_names_what_a_waiting_process_waits_for() {
        let api = process("api", ProcessState::Waiting, None, None);
        let api = ProcessStatus::builder()
            .name(api.name().clone())
            .state(*api.state())
            .pid(None)
            .uptime(None)
            .restarts(0)
            .usage(None)
            .attached(0)
            .last_exit(None)
            .stop_grace(*api.stop_grace())
            .waiting_on(vec![name("db"), name("cache")])
            .build();
        let waiting = ProjectStatus::builder()
            .project(shop_project())
            .occupancy(occupancy(0, None))
            .processes(vec![api, process("db", ProcessState::Starting, None, None)])
            .build();

        let rendered = ps_lines(&[waiting], false, &[]);

        assert!(rendered.contains("api  waiting"), "{rendered}");
        assert!(
            rendered
                .lines()
                .any(|line| line.trim() == "waiting for 'db', 'cache'"),
            "{rendered}"
        );
    }

    /// `ps` never prints an empty `-` cell nor the word `crashed`, and only
    /// facts with a value.
    #[test]
    fn ps_lines_print_no_empty_cell_and_no_crash() {
        let rendered = ps_lines(&[starter(), shop(), blog()], true, &starter_reasons());
        assert!(
            !rendered.split_whitespace().any(|word| word == EMPTY_CELL),
            "{rendered}"
        );
        assert!(!rendered.contains("crashed"), "{rendered}");
        let analytics = rendered
            .lines()
            .find(|line| line.contains("analytics"))
            .unwrap();
        assert_eq!(analytics.trim_end(), "○ analytics  pending");
    }

    /// With every process stopped or never started, `ps` says to bring them
    /// up only when one autostarts, and to start the first otherwise; with
    /// something failed, which log to read; each naming the project when
    /// asked, as `-p`, `--all` or a run outside the project needs.
    #[test]
    fn ps_says_what_to_run_next() {
        let idle = ProjectStatus::builder()
            .project(shop_project())
            .occupancy(occupancy(0, None))
            .processes(vec![
                process("api", ProcessState::Pending, None, None),
                process(
                    "web",
                    ProcessState::Exited,
                    None,
                    Some(ExitOutcome::Succeeded),
                ),
            ])
            .build();
        let up = ps_lines_over(slice::from_ref(&idle), false, &[], &[stack_of("web", true)]);
        assert!(up.ends_with("\nRun muster up to start them."), "{up}");
        let start = ps_lines_over(slice::from_ref(&idle), true, &[], &[stack_of("web", false)]);
        assert!(
            start.ends_with("\nRun muster start -p shop api to start it."),
            "nothing autostarts, so up would start nothing: {start}"
        );
        assert!(
            ps_lines(&[shop()], true, &[])
                .ends_with("\nRun muster logs -p shop 'café' to see why it failed."),
            "{}",
            ps_lines(&[shop()], true, &[])
        );
        assert!(!ps_lines(&[shop()], false, &[]).contains("-p shop"));
        assert!(
            ps_lines(&[blog()], true, &[])
                .ends_with("\nRun muster add -p blog <name> -- <command> to add one."),
            "{}",
            ps_lines(&[blog()], true, &[])
        );
    }

    /// `ps --all` names a project whose name reads as a folder by its own
    /// folder, written from `~`, so the step pasted inside another project
    /// holding a `.github` folder never registers that folder instead.
    #[test]
    fn ps_names_a_folder_like_project_by_its_folder() {
        let github = ProjectStatus::builder()
            .project(project_at(".github", "/home/me/code/.github"))
            .occupancy(occupancy(0, None))
            .processes(vec![process("lint", ProcessState::Pending, None, None)])
            .build();

        let rendered = ps_lines(slice::from_ref(&github), true, &[]);

        assert!(
            rendered.ends_with("\nRun muster start -p '~/code/.github' lint to start it."),
            "{rendered}"
        );
    }
}
