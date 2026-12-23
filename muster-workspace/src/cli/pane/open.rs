//! `muster open` inside a terminal workspace: the running process chosen or
//! named, shown in a new pane beside this one.

use std::path::Path;

use muster_client::{ClientError, OpenRequest, OpenView, ServiceClient, open::open_beside};
use muster_domain::{port::TerminalWorkspace, project::Project, terminal_workspace::PaneFocus};
use typed_builder::TypedBuilder;

use crate::cli::{
    control::process_choice::ProcessChoice, failure::error::CliError, pane::open_args::OpenArgs,
    present::presenter::Presenter,
};

/// An `open` asked for in one pane of a terminal workspace.
#[derive(Clone, Copy, TypedBuilder)]
pub struct PaneOpening<'a> {
    /// The project whose process is shown.
    project: &'a Project,
    /// Which process, and how to show it.
    args: &'a OpenArgs,
    /// The muster binary the new pane runs to attach.
    binary: &'a Path,
    /// Asks which process when `args` names none.
    presenter: Presenter,
}

impl PaneOpening<'_> {
    /// Opens the running process named, or chosen, in a pane of `workspace`
    /// beside this one that takes the focus.
    ///
    /// # Errors
    /// Returns the [`CliError`] of a process that cannot be found or chosen,
    /// or is not running, before any pane is asked for, or
    /// [`CliError::OpenFailed`] naming the attach hint when the workspace did
    /// not open the pane or the binary is gone.
    pub fn beside(
        self,
        client: &ServiceClient,
        workspace: &dyn TerminalWorkspace,
    ) -> Result<OpenView, CliError> {
        let name = ProcessChoice::builder()
            .project(self.project)
            .name(self.args.name().as_ref())
            .presenter(self.presenter)
            .build()
            .running(client)?;
        let request = OpenRequest::builder()
            .binary(self.binary.to_path_buf())
            .read_only(self.args.read_only())
            .focus(PaneFocus::Take)
            .direction(self.args.direction())
            .build();
        open_beside(client, self.project, &name, workspace, &request).map_err(|error| match error {
            ClientError::Workspace(_) | ClientError::BinaryGone(_) => CliError::OpenFailed {
                root: self.project.root().clone(),
                name,
                read_only: self.args.read_only(),
                source: Box::new(error),
            },
            other => other.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::{iter, path::PathBuf, time::Duration};

    use clap::{CommandFactory, Parser};
    use muster_client::{
        FailureKind, open::attach_command, recording_workspace::RecordingWorkspace,
        served_service::ServedService, this_binary,
    };
    use muster_domain::{
        constants::APP_NAME,
        process::ProcessState,
        terminal_workspace::{MIN_HALF_COLS, PaneRequest, SplitDirection, WorkspaceError},
        value::{IdleStop, PositiveDuration, ProcessName, ProjectName, ProjectRoot},
    };
    use muster_protocol::service::{
        EventSeq, Located, OccupancyStatus, ProcessStatus, ProjectStatus, ServiceErrorBody,
        ServiceErrorKind, ServiceRequest, ServiceResponse, StatusAnswer,
    };

    use super::*;
    use crate::cli::{
        command_line::{args::Args, cli_exit::CliExit, command::Command},
        present::json_text::JsonText,
    };

    /// The project's folder, with a space in it.
    const ROOT: &str = "/home/me/my shop";
    /// The pane the workspace opens.
    const OPENED: &str = "w1:p4";
    /// `café` with a precomposed `é`.
    const CAFE_COMPOSED: &str = "caf\u{e9}";
    /// `café` with `e` and a combining acute accent.
    const CAFE_DECOMPOSED: &str = "cafe\u{301}";

    /// The project `shop` at [`ROOT`].
    fn shop() -> Project {
        Project::builder()
            .root(ProjectRoot::try_new(PathBuf::from(ROOT)).unwrap())
            .name(ProjectName::try_new("shop").unwrap())
            .build()
    }

    /// The process name `raw`.
    fn name(raw: &str) -> ProcessName {
        ProcessName::try_new(raw).unwrap()
    }

    /// The arguments of `muster open` followed by `words`.
    fn open_args(words: &[&str]) -> OpenArgs {
        let args = Args::try_parse_from([APP_NAME, "open"].iter().chain(words)).unwrap();
        match args.into_command() {
            Some(Command::Open(open)) => open,
            _ => panic!("open parses"),
        }
    }

    /// `named` listed in `state`.
    fn listed(named: &str, state: ProcessState) -> ProcessStatus {
        ProcessStatus::builder()
            .name(name(named))
            .state(state)
            .pid(None)
            .uptime(None)
            .restarts(0)
            .usage(None)
            .attached(0)
            .last_exit(None)
            .stop_grace(Duration::from_secs(5))
            .build()
    }

    /// The service's listing of `shop` with `processes`.
    fn listing(processes: Vec<ProcessStatus>) -> ServiceResponse {
        let shop = ProjectStatus::builder()
            .project(shop())
            .occupancy(
                OccupancyStatus::builder()
                    .shells(0)
                    .idle_stop(IdleStop::After(
                        PositiveDuration::try_new(Duration::from_secs(1800)).unwrap(),
                    ))
                    .stops_in(None)
                    .build(),
            )
            .processes(processes)
            .build();
        ServiceResponse::Status(
            StatusAnswer::builder()
                .projects(vec![shop])
                .cursor(EventSeq::builder().epoch(1).seq(0).build())
                .build(),
        )
    }

    /// A service listing `api` running and `web` exited, and answering every
    /// other request with `then`.
    fn serving(then: ServiceResponse) -> ServedService {
        let listing = listing(vec![
            listed("api", ProcessState::Running),
            listed("web", ProcessState::Exited),
        ]);
        ServedService::responding(move |request| match request {
            ServiceRequest::Ps { .. } => listing.clone(),
            _ => then.clone(),
        })
    }

    /// The answer of a service that found the holder.
    fn located() -> ServiceResponse {
        ServiceResponse::Located(
            Located::builder()
                .socket(PathBuf::from("/run/holder.sock"))
                .log(PathBuf::from("/state/api.log"))
                .build(),
        )
    }

    /// Opens what `words` ask for in `workspace` through `served`.
    fn open(
        served: &ServedService,
        workspace: &RecordingWorkspace,
        words: &[&str],
    ) -> Result<OpenView, CliError> {
        PaneOpening::builder()
            .project(&shop())
            .args(&open_args(words))
            .binary(&this_binary())
            .presenter(Presenter::Plain)
            .build()
            .beside(&served.connector()(), workspace)
    }

    /// The workspace's refusal to split a pane.
    fn refusal() -> WorkspaceError {
        WorkspaceError::Refused {
            workspace: "tiles".to_string(),
            action: "split a pane".to_string(),
            code: "pane_not_found".to_string(),
            message: "no such pane".to_string(),
        }
    }

    /// A named, running process opens in one focused pane in the project's
    /// folder, attached to it by name, split as the workspace picks.
    #[test]
    fn open_inside_a_workspace_asks_for_a_focused_pane_attached_to_the_name() {
        let served = serving(located());
        let workspace = RecordingWorkspace::opening(OPENED);

        let view = open(&served, &workspace, &["api"]).unwrap();

        let expected = PaneRequest::builder()
            .cwd(PathBuf::from(ROOT))
            .command(attach_command(
                &this_binary(),
                shop().root(),
                &name("api"),
                false,
            ))
            .focus(PaneFocus::Take)
            .direction(None)
            .build();
        assert_eq!(workspace.requests(), [expected]);
        assert_eq!(view.pane().as_ref(), OPENED);
        assert!(served.asked().iter().any(|asked| matches!(
            asked,
            ServiceRequest::Locate { name, .. } if name.as_ref() == "api"
        )));
    }

    /// `--read-only` and `--direction` reach the pane asked for.
    #[test]
    fn open_read_only_and_direction_reach_the_request() {
        let served = serving(located());
        let workspace = RecordingWorkspace::opening(OPENED);

        let view = open(&served, &workspace, &[
            "api",
            "--read-only",
            "--direction",
            "down",
        ])
        .unwrap();

        let [request] = workspace.requests().try_into().unwrap();
        assert_eq!(request.direction(), Some(SplitDirection::Down));
        assert_eq!(
            request.command(),
            &attach_command(&this_binary(), shop().root(), &name("api"), true)
        );
        assert!(view.read_only());
    }

    /// `--json` prints the project, the process, the pane and whether it
    /// only watches.
    #[test]
    fn open_json_prints_project_process_pane_and_read_only() {
        let served = serving(located());
        let workspace = RecordingWorkspace::opening(OPENED);

        let view = open(&served, &workspace, &["api", "--json"]).unwrap();

        insta::assert_snapshot!("open_json", JsonText::of(&view).unwrap().to_string());
    }

    /// A process that is not running fails as attach fails, and no pane is
    /// asked for.
    #[test]
    fn open_of_a_stopped_process_opens_no_pane_and_exits_like_attach() {
        let served = serving(ServiceResponse::Error(
            ServiceErrorBody::builder()
                .kind(ServiceErrorKind::NotRunning)
                .message("'web' is not running".to_string())
                .build(),
        ));
        let workspace = RecordingWorkspace::opening(OPENED);

        let error = open(&served, &workspace, &["web"]).unwrap_err();

        assert_eq!(error.kind(), FailureKind::NotRunning);
        assert!(matches!(error, CliError::Client(_)), "{error:?}");
        assert!(workspace.requests().is_empty());
    }

    /// A name no process has, or one two processes share but for their
    /// encoding, fails before the holder is looked for, and no pane is
    /// asked for.
    #[test]
    fn an_unknown_or_ambiguous_name_opens_no_pane() {
        for (processes, typed, kind) in [
            (vec!["api"], "worker", FailureKind::UnknownProcess),
            (
                vec![CAFE_DECOMPOSED, CAFE_DECOMPOSED],
                CAFE_COMPOSED,
                FailureKind::Ambiguous,
            ),
        ] {
            let served = ServedService::answering(listing(
                processes
                    .into_iter()
                    .map(|named| listed(named, ProcessState::Running))
                    .collect(),
            ));
            let workspace = RecordingWorkspace::opening(OPENED);

            let error = open(&served, &workspace, &[typed]).unwrap_err();

            assert_eq!(error.kind(), kind, "{typed}");
            assert!(workspace.requests().is_empty());
            assert!(
                !served
                    .asked()
                    .iter()
                    .any(|asked| matches!(asked, ServiceRequest::Locate { .. }))
            );
        }
    }

    /// A workspace that does not open the pane fails the command with exit
    /// 1, in its own words and naming the attach that shows the process
    /// here instead, in plain text and in JSON.
    #[test]
    fn a_workspace_failure_exits_1_naming_the_attach_hint() {
        let served = serving(located());
        let workspace = RecordingWorkspace::failing(refusal());

        let error = open(&served, &workspace, &["api"]).unwrap_err();

        assert_eq!(error.kind(), FailureKind::WorkspaceFailed);
        assert_eq!(CliExit::from(error.kind()), CliExit::ActionFailed);
        insta::assert_snapshot!("open_workspace_failed", error.to_string());
        insta::assert_snapshot!(
            "open_workspace_failed_json",
            JsonText::of_failure(&error).to_string()
        );
    }

    /// A muster binary that is gone fails the command with exit 1 naming it
    /// and the attach that shows the process here instead, as a refusal
    /// does, and no pane is asked for.
    #[test]
    fn a_gone_binary_exits_1_naming_the_attach_hint() {
        let served = serving(located());
        let workspace = RecordingWorkspace::opening(OPENED);
        let gone = Path::new("/opt/muster/bin/muster (deleted)");

        let error = PaneOpening::builder()
            .project(&shop())
            .args(&open_args(&["api"]))
            .binary(gone)
            .presenter(Presenter::Plain)
            .build()
            .beside(&served.connector()(), &workspace)
            .unwrap_err();

        assert_eq!(error.kind(), FailureKind::WorkspaceFailed);
        assert_eq!(CliExit::from(error.kind()), CliExit::ActionFailed);
        let message = error.to_string();
        assert!(message.contains(&gone.display().to_string()), "{message}");
        assert!(
            message
                .ends_with("; `muster --project '/home/me/my shop' attach -- api` shows it here"),
            "{message}"
        );
        assert!(workspace.requests().is_empty());
    }

    /// The hint of a failed open names the project and ends the options, so
    /// pasted anywhere it parses as an attach to that process, read-only
    /// when the open was, even for a name starting with `-`.
    #[test]
    fn a_failed_open_hints_an_attach_that_parses_for_its_project() {
        let listing = listing(vec![listed("-x", ProcessState::Running)]);
        let served = ServedService::responding(move |request| match request {
            ServiceRequest::Ps { .. } => listing.clone(),
            _ => located(),
        });
        let workspace = RecordingWorkspace::failing(refusal());

        let error = open(&served, &workspace, &["--read-only", "--", "-x"]).unwrap_err();

        let message = error.to_string();
        let hint = message
            .strip_suffix("` shows it here")
            .and_then(|head| head.rsplit_once('`'))
            .map(|(_, hint)| hint)
            .unwrap_or_else(|| panic!("no hint in {message}"));
        assert_eq!(
            hint,
            "muster --project '/home/me/my shop' attach --read-only -- -x"
        );
        let args = Args::try_parse_from(shlex::split(hint).unwrap()).unwrap();
        assert_eq!(args.project().as_deref(), Some(ROOT));
        assert!(matches!(
            args.into_command(),
            Some(Command::Attach { name: Some(name), read_only: true, .. }) if name.as_ref() == "-x"
        ));
    }

    /// The argv a pane runs parses, through the real command line, as an
    /// attach to the named process of the project at its root, so a name
    /// starting with `-` is read as the name.
    #[test]
    fn the_pane_command_parses_as_attach() {
        for read_only in [false, true] {
            let command = attach_command(&this_binary(), shop().root(), &name("-x"), read_only);

            let args = Args::try_parse_from(
                iter::once(command.program().as_os_str().to_os_string())
                    .chain(command.args().iter().cloned()),
            )
            .unwrap();

            assert_eq!(args.project().as_deref(), Some(ROOT));
            match args.into_command() {
                Some(Command::Attach {
                    name: Some(name),
                    read_only: parsed,
                    json: false,
                }) => {
                    assert_eq!(name.as_ref(), "-x");
                    assert_eq!(parsed, read_only);
                },
                _ => panic!("the pane command parses as attach"),
            }
        }
    }

    /// The `--direction` help, which a doc comment can only write as a
    /// literal, names the narrowest half the automatic split keeps.
    #[test]
    fn the_direction_help_names_the_narrowest_half() {
        let mut command = Args::command();
        let help = command
            .find_subcommand_mut("open")
            .unwrap()
            .render_help()
            .to_string();

        assert!(
            help.contains(&format!("each half keeps at least {MIN_HALF_COLS} columns")),
            "{help}"
        );
    }

    /// A direction that is not one of the split directions is refused as an
    /// invalid value, listing them.
    #[test]
    fn a_bad_direction_is_a_usage_error() {
        let Err(error) = Args::try_parse_from([APP_NAME, "open", "api", "--direction", "up"])
        else {
            panic!("an unknown direction parses");
        };

        let failure = CliError::from(&error);
        assert_eq!(failure.kind(), FailureKind::InvalidInput);
        for direction in ["right", "down"] {
            assert!(failure.to_string().contains(direction), "{failure}");
        }
    }
}
