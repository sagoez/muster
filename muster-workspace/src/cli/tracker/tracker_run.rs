use std::iter;

use muster_client::{LinkedIssueView, TrackerStatus, TrackerView};
use muster_domain::{
    coordination::{
        JiraSite, TOKEN_COMMAND_MAX_CHARS, TeamKey, TokenCommand, Tracker, TrackerConnection,
        TrackerKind,
    },
    port::TrackerStore,
    text::{ListForm, ValueList},
    value::ProjectRoot,
};
use serde_json::json;
use typed_builder::TypedBuilder;

use crate::cli::{
    failure::error::CliError,
    rows::{answer::Answer, row::Row, row_kind::RowKind},
    tracker::{tracker_command::TrackerCommand, tracker_words::TrackerWords},
};

/// The JSON key of whether a disconnect found a tracker.
const DISCONNECTED: &str = "disconnected";
/// The JSON key of whether a resume found a paused tracker.
const RESUMED: &str = "resumed";

/// Where a project's ledger is sent, as `muster tracker` shows and changes
/// it.
#[derive(Clone, Copy, TypedBuilder)]
pub struct TrackerRun<'a> {
    /// Where it is kept.
    store: &'a dyn TrackerStore,
    /// The project.
    project: &'a ProjectRoot,
}

impl TrackerRun<'_> {
    /// Runs a `muster tracker` action, returning what to print. Absent a
    /// subcommand, shows the tracker and every linked todo.
    ///
    /// # Errors
    /// Returns [`CliError`] when a value is out of form, todos are still
    /// linked into another team, or the store cannot be read or written.
    pub fn run(&self, command: Option<TrackerCommand>) -> Result<Answer, CliError> {
        match command {
            None => self.status(),
            Some(TrackerCommand::Connect {
                kind,
                site,
                team,
                token_command,
            }) => self.connect(Self::tracker(kind, site.as_deref())?, &team, &token_command),
            Some(TrackerCommand::Resume) => self.resume(),
            Some(TrackerCommand::Disconnect) => self.disconnect(),
        }
    }

    /// Shows the tracker, then each linked todo and its issue.
    ///
    /// # Errors
    /// Returns [`CliError`] when the store cannot be read.
    fn status(&self) -> Result<Answer, CliError> {
        let status = TrackerStatus::read(self.store, self.project)?;
        let rows = match status.tracker() {
            None => vec![Row::unlabeled(
                RowKind::Hint,
                TrackerWords::NotConnected.to_string(),
            )],
            Some(tracker) if status.links().is_empty() => vec![
                Self::tracker_row(tracker),
                Row::unlabeled(RowKind::Hint, TrackerWords::NoLinks.to_string()),
            ],
            Some(tracker) => iter::once(Self::tracker_row(tracker))
                .chain(status.links().iter().map(Self::link_row))
                .collect(),
        };
        Answer::of(rows, &status)
    }

    /// The row of `tracker`: its team, its site when it has one, and why it is
    /// paused.
    fn tracker_row(tracker: &TrackerView) -> Row {
        let site = tracker
            .site()
            .as_ref()
            .map(|site| format!(" {site}"))
            .unwrap_or_default();
        let label = format!("{} {}{site}", tracker.kind(), tracker.team());
        match tracker.paused() {
            None => Row::stated(
                RowKind::Ok,
                label,
                TrackerWords::Connected.to_string(),
                String::new(),
            ),
            Some(why) => Row::stated(
                RowKind::Fail,
                label,
                TrackerWords::Paused.to_string(),
                why.clone(),
            )
            .with_note(TrackerWords::ResumeHint.to_string()),
        }
    }

    /// The row of a linked todo: its issue, how its entries stand, and why
    /// the newest that failed did.
    pub(crate) fn link_row(link: &LinkedIssueView) -> Row {
        let counted = [
            (link.sent(), TrackerWords::Sent),
            (link.waiting(), TrackerWords::Waiting),
            (link.refused(), TrackerWords::Refused),
        ]
        .into_iter()
        .filter(|(count, word)| *count > 0 || *word == TrackerWords::Sent)
        .map(|(count, word)| format!("{count} {word}"));
        let counts = ValueList::of_values(counted).written(ListForm::Commas);
        let row = Row::stated(
            RowKind::Plain,
            link.issue().clone(),
            link.todo().clone(),
            counts,
        );
        match link.failure() {
            Some(why) => row.with_note(why.clone()),
            None => row,
        }
    }

    /// The tracker `kind` names, at `site`.
    ///
    /// # Errors
    /// Returns [`CliError::InvalidArgument`] for a site out of form, one the
    /// tracker does not take, or none where it needs one.
    fn tracker(kind: TrackerKind, site: Option<&str>) -> Result<Tracker, CliError> {
        let site = site
            .map(|site| {
                JiraSite::try_new(site).map_err(|_| {
                    CliError::InvalidArgument(format!("{} {site}", TrackerWords::NotASite))
                })
            })
            .transpose()?;
        Tracker::at(kind, site).map_err(|refusal| CliError::InvalidArgument(refusal.to_string()))
    }

    /// Connects the project to `team` of `tracker`.
    ///
    /// # Errors
    /// Returns [`CliError::InvalidArgument`] for a team or command out of
    /// form, never echoing the command, or a store failure.
    fn connect(
        &self,
        tracker: Tracker,
        team: &str,
        token_command: &str,
    ) -> Result<Answer, CliError> {
        let team = TeamKey::try_new(team)
            .map_err(|_| CliError::InvalidArgument(format!("{} {team}", TrackerWords::NotATeam)))?;
        let token_command = TokenCommand::try_new(token_command).map_err(|_| {
            CliError::InvalidArgument(format!(
                "{} {TOKEN_COMMAND_MAX_CHARS} {}",
                TrackerWords::NotACommand,
                TrackerWords::Characters
            ))
        })?;
        self.store.connect_tracker(
            self.project,
            &TrackerConnection::builder()
                .tracker(tracker)
                .team(team)
                .token_command(token_command)
                .paused(None)
                .build(),
        )?;
        self.status()
    }

    /// Lets a paused tracker send again.
    ///
    /// # Errors
    /// Returns [`CliError`] when the store cannot be written.
    fn resume(&self) -> Result<Answer, CliError> {
        let resumed = self.store.resume_tracker(self.project)?;
        let row = if resumed {
            Row::unlabeled(RowKind::Ok, TrackerWords::Resumed.to_string())
        } else {
            Row::unlabeled(RowKind::Hint, TrackerWords::NotPaused.to_string())
        };
        Answer::of(vec![row], &json!({ RESUMED: resumed }))
    }

    /// Stops sending the ledger, and unlinks every todo.
    ///
    /// # Errors
    /// Returns [`CliError`] when the store cannot be written.
    fn disconnect(&self) -> Result<Answer, CliError> {
        let disconnected = self.store.disconnect_tracker(self.project)?;
        let row = if disconnected {
            Row::unlabeled(RowKind::Ok, TrackerWords::Disconnected.to_string())
        } else {
            Row::unlabeled(RowKind::Hint, TrackerWords::NothingToDisconnect.to_string())
        };
        Answer::of(vec![row], &json!({ DISCONNECTED: disconnected }))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use muster_domain::{
        coordination::{Author, PauseReason},
        port::{DeliveryQueue, StackStore},
    };
    use muster_store::{
        SqliteStore,
        test_support::{fresh_store, spec},
    };
    use tempfile::TempDir;

    use super::*;

    /// A token no output may hold.
    const SECRET: &str = "lin_api_secret";

    /// A store with one registered project, and the scratch folder holding
    /// both.
    fn fixture() -> (SqliteStore, ProjectRoot, TempDir) {
        let (store, scratch) = fresh_store();
        let dir = scratch.path().join("shop");
        fs::create_dir_all(&dir).unwrap();
        let root = ProjectRoot::try_new(dir.canonicalize().unwrap()).unwrap();
        store
            .add_process(&root, &spec("web", "true"), &Author::human())
            .unwrap();
        (store, root, scratch)
    }

    /// What `command` answers for the project at `root`.
    fn run(
        store: &SqliteStore,
        root: &ProjectRoot,
        command: Option<TrackerCommand>,
    ) -> Result<Answer, CliError> {
        TrackerRun::builder()
            .store(store)
            .project(root)
            .build()
            .run(command)
    }

    /// A connect to `team` whose command prints [`SECRET`].
    fn connect(team: &str) -> TrackerCommand {
        TrackerCommand::Connect {
            kind: TrackerKind::Linear,
            site: None,
            team: team.to_string(),
            token_command: format!("echo {SECRET}"),
        }
    }

    /// A project says where its ledger goes, from connecting to
    /// disconnecting, and never shows the token command.
    #[test]
    fn a_connection_shows_without_its_command() {
        let (store, root, _scratch) = fixture();
        assert!(run(&store, &root, None).unwrap().json()["tracker"].is_null());

        let connected = run(&store, &root, Some(connect("eng"))).unwrap();
        assert_eq!(connected.json()["tracker"]["kind"], "linear");
        assert_eq!(connected.json()["tracker"]["team"], "ENG");
        assert!(!connected.shown().contains(SECRET));
        assert!(!connected.json().to_string().contains(SECRET));

        let gone = run(&store, &root, Some(TrackerCommand::Disconnect)).unwrap();
        assert_eq!(gone.json()["disconnected"], true);
        let again = run(&store, &root, Some(TrackerCommand::Disconnect)).unwrap();
        assert_eq!(again.json()["disconnected"], false);
    }

    /// A connect to `kind` at `site`.
    fn at(kind: TrackerKind, site: Option<&str>) -> TrackerCommand {
        TrackerCommand::Connect {
            kind,
            site: site.map(str::to_string),
            team: "SHOP".to_string(),
            token_command: "print".to_string(),
        }
    }

    /// Jira is connected at its site, which only it takes.
    #[test]
    fn only_jira_takes_a_site() {
        let (store, root, _scratch) = fixture();
        for refused in [
            at(TrackerKind::Jira, None),
            at(TrackerKind::Jira, Some("evil.example")),
            at(TrackerKind::Linear, Some("acme.atlassian.net")),
        ] {
            assert!(matches!(
                run(&store, &root, Some(refused)),
                Err(CliError::InvalidArgument(_))
            ));
        }
        let site = Some("https://acme.atlassian.net/");
        let connected = run(&store, &root, Some(at(TrackerKind::Jira, site))).unwrap();
        assert_eq!(connected.json()["tracker"]["kind"], "jira");
        assert_eq!(connected.json()["tracker"]["site"], "acme.atlassian.net");
        assert!(connected.shown().contains("acme.atlassian.net"));
    }

    /// A pause shows its reason until it is resumed.
    #[test]
    fn a_pause_shows_until_it_is_resumed() {
        let (store, root, _scratch) = fixture();
        run(&store, &root, Some(connect("ENG"))).unwrap();
        let connection = store.tracker(&root).unwrap().unwrap();
        store
            .pause(&root, &connection, PauseReason::TokenRejected)
            .unwrap();

        let paused = run(&store, &root, None).unwrap();
        assert!(
            paused.shown().contains("rejected the token"),
            "{}",
            paused.shown()
        );

        let resumed = run(&store, &root, Some(TrackerCommand::Resume)).unwrap();
        assert_eq!(resumed.json()["resumed"], true);
        assert!(run(&store, &root, None).unwrap().json()["tracker"]["paused"].is_null());
    }

    /// A team out of form is refused, and a token command is refused without
    /// being repeated.
    #[test]
    fn values_out_of_form_are_refused() {
        let (store, root, _scratch) = fixture();
        assert!(matches!(
            run(&store, &root, Some(connect("E N G"))),
            Err(CliError::InvalidArgument(_))
        ));
        let long = TrackerCommand::Connect {
            kind: TrackerKind::Linear,
            site: None,
            team: "ENG".to_string(),
            token_command: SECRET.repeat(TOKEN_COMMAND_MAX_CHARS),
        };
        let refused = run(&store, &root, Some(long)).err().unwrap();
        assert!(!refused.to_string().contains(SECRET));
    }
}
