use std::{iter, path::Path};

use getset::CopyGetters;
use muster_application::{Enclosure, MailRoom};
use muster_client::{
    AgentEntry, BROADCAST_WAKE_BUDGET, BroadcastReport, BroadcastWaker, MessagePage, MessageSent,
    PageSize, ProjectTarget,
};
use muster_domain::{
    coordination::{
        AGENT_AROUND_WINDOW, AgentId, Audience, Author, BROADCAST_MAX, Broadcast, BroadcastCopy,
        BroadcastSent, MESSAGE_RETENTION, Message, MessageBody, Outgoing, Reach,
    },
    port::{LocalState, MailFlags, MailImages, MailWaker},
    value::{ONE_DAY, whole},
};
use muster_os::clock::epoch_now;
use muster_protocol::wire::WireForm;
use serde_json::json;
use typed_builder::TypedBuilder;

use crate::cli::{
    coordination::{
        message_command::MessageCommand, message_words::MessageWords, page_cursor::parse_cursor,
    },
    failure::error::CliError,
    rows::{answer::Answer, row::Row, row_kind::RowKind},
};

/// The JSON key of the agents listing.
const AGENTS: &str = "agents";

/// The long help of `muster message`: its summary, then how far messages
/// reach and how long they are kept, from [`MESSAGE_RETENTION`].
pub fn message_long_help() -> String {
    format!(
        "List the messages agents sent each other, or send one.\n\n{} {} {}",
        MessageWords::Reach,
        whole(MESSAGE_RETENTION, ONE_DAY),
        MessageWords::Days
    )
}

/// One `muster message` run: the action, the listing's recipient and page,
/// the state it reads, and the flags it raises and the waker it wakes with.
#[derive(CopyGetters, TypedBuilder)]
pub struct MessageRun<'a> {
    /// The action; none lists the kept messages.
    #[getset(skip)]
    command: Option<MessageCommand>,
    /// The agent a listing is for, every agent when none.
    #[getset(get_copy = "pub")]
    to: Option<&'a str>,
    /// How many messages one page lists, as given; a default page when not.
    #[getset(get_copy = "pub")]
    limit: Option<PageSize>,
    /// The cursor an earlier page printed, to read on after.
    #[getset(get_copy = "pub")]
    cursor: Option<&'a str>,
    /// The state messages are kept in.
    #[getset(get_copy = "pub")]
    state: &'a dyn LocalState,
    /// The flags a send raises.
    #[getset(get_copy = "pub")]
    flags: &'a dyn MailFlags,
    /// The copies of the images messages carry.
    #[getset(get_copy = "pub")]
    images: &'a dyn MailImages,
    /// What wakes the agent a send is for.
    #[getset(get_copy = "pub")]
    waker: &'a dyn MailWaker,
    /// Whether the global --project was given, which only a broadcast takes.
    #[getset(get_copy = "pub")]
    project_named: bool,
    /// The project the command acts on, or why none resolves, which only a
    /// broadcast minds.
    #[getset(skip)]
    target: Result<ProjectTarget, CliError>,
}

impl MessageRun<'_> {
    /// Runs the action. Absent a subcommand, lists one page of kept
    /// messages, for [`Self::to`] alone when given, after [`Self::cursor`].
    ///
    /// # Errors
    /// Returns [`CliError::Usage`] for --project without a broadcast, or a
    /// listing's option given with a subcommand, and [`CliError`] for a recipient or body out
    /// of form, a cursor no page printed, or a store that cannot be read or
    /// written.
    pub fn run(self) -> Result<Answer, CliError> {
        let broadcasts = matches!(self.command, Some(MessageCommand::Broadcast { .. }));
        if self.project_named && !broadcasts {
            return Err(CliError::Usage(MessageWords::MachineWide.to_string()));
        }
        let narrowed = self.to.is_some() || self.cursor.is_some() || self.limit.is_some();
        if self.command.is_some() && narrowed {
            return Err(CliError::Usage(MessageWords::ListingOnly.to_string()));
        }
        match &self.command {
            None => self.list(),
            Some(MessageCommand::Send { to, body, image }) => {
                let recipient = recipient(to)?;
                let body = message_body(body)?;
                let enclosure = Enclosure::of(self.images(), body, image.as_deref())?;
                self.send(&recipient, enclosure)
            },
            Some(MessageCommand::Broadcast { body, image }) => {
                let body = message_body(body)?;
                let image = image.clone();
                self.broadcast(body, image.as_deref())
            },
            Some(MessageCommand::Agents { limit }) => self.agents(*limit),
        }
    }

    /// Lists a page of the kept messages, oldest first, as `sender ->
    /// recipient` over the body; its JSON is `message_list`'s.
    ///
    /// # Errors
    /// Returns what [`Self::run`] returns for a listing.
    fn list(&self) -> Result<Answer, CliError> {
        let recipient = self.to().map(recipient).transpose()?;
        let after = self.cursor().map(parse_cursor).transpose()?;
        let page = self
            .state()
            .messages(recipient.as_ref(), after, self.page().into_inner())?;
        let mut rows: Vec<Row> = page.entries().iter().flat_map(message_rows).collect();
        if page.entries().is_empty() && after.is_none() {
            rows.push(Row::unlabeled(
                RowKind::Hint,
                MessageWords::NoMessages.to_string(),
            ));
        }
        if let Some(next) = page.next() {
            rows.push(Row::unlabeled(
                RowKind::Hint,
                self.read_on(&next.to_string()),
            ));
        }
        Answer::of(rows, &MessagePage::of(&page))
    }

    /// The hint that reads on from `next`, keeping the listing's recipient
    /// and page size.
    fn read_on(&self, next: &str) -> String {
        let to = self
            .to()
            .map(|to| format!(" {} {to}", MessageWords::ToOption))
            .unwrap_or_default();
        format!(
            "{}{to} {} {} {} {next}`",
            MessageWords::MoreFollow,
            MessageWords::LimitOption,
            self.page(),
            MessageWords::CursorOption
        )
    }

    /// How many messages one page lists: the `--limit` given, else a
    /// default page.
    fn page(&self) -> PageSize {
        self.limit().unwrap_or_default()
    }

    /// Sends `enclosure` to `recipient` from the CLI, raising its flag and
    /// waking it when the agent was seen.
    ///
    /// # Errors
    /// Returns a store write failure.
    fn send(&self, recipient: &AgentId, enclosure: Enclosure<'_>) -> Result<Answer, CliError> {
        let message = Outgoing::builder()
            .sender(Author::human())
            .recipient(recipient.clone())
            .project(None)
            .body(enclosure.body().clone())
            .audience(Audience::One)
            .build();
        let dispatched = MailRoom::builder()
            .mailbox(self.state())
            .flags(self.flags())
            .build()
            .send(&message, self.waker())?;
        enclosure.stored();
        let mut rows = vec![Row::unlabeled(
            RowKind::Ok,
            format!("{} {recipient}", MessageWords::SentTo),
        )];
        rows.push(Row::unlabeled(
            reach_kind(dispatched.reach()),
            reach_text(dispatched.reach()),
        ));
        if !dispatched.sent().recipient_seen() {
            rows.push(Row::unlabeled(
                RowKind::Hint,
                MessageWords::NeverSeen.to_string(),
            ));
        }
        Answer::of(rows, &MessageSent::of(recipient, &dispatched))
    }

    /// Sends `body` with the image at `image`, if any, from the CLI to every
    /// agent seen lately in the project, ending with a failed action's code
    /// when one has no copy.
    ///
    /// # Errors
    /// Returns the [`CliError`] of a project that does not resolve or is not
    /// registered, of an image the message cannot carry, or a store read
    /// failure.
    fn broadcast(self, body: MessageBody, image: Option<&Path>) -> Result<Answer, CliError> {
        let project = self.target?.within(self.state)?;
        let enclosure = Enclosure::of(self.images, body, image)?;
        let broadcast = Broadcast::builder()
            .sender(Author::human())
            .origin(None)
            .target(project.root().clone())
            .body(enclosure.body().clone())
            .build();
        let sent = MailRoom::builder()
            .mailbox(self.state)
            .flags(self.flags)
            .build()
            .broadcast(
                &broadcast,
                epoch_now().before(AGENT_AROUND_WINDOW),
                &BroadcastWaker::new(self.waker, BROADCAST_WAKE_BUDGET),
            )?;
        if sent.stored_any() {
            enclosure.stored();
        }
        let report = BroadcastReport::from(&sent);
        let answer = Answer::of(broadcast_rows(&sent), &report)?;
        Ok(if report.missed_any() {
            answer.failing()
        } else {
            answer
        })
    }

    /// Lists at most `limit` agents seen within [`AGENT_AROUND_WINDOW`], the
    /// most recently seen first, each with where it was seen; its JSON is
    /// `message_agents`'s without `you`, as the CLI is no agent.
    ///
    /// # Errors
    /// Returns a store read failure.
    fn agents(&self, limit: PageSize) -> Result<Answer, CliError> {
        let seen = self
            .state()
            .seen_agents(epoch_now().before(AGENT_AROUND_WINDOW), limit.into_inner())?;
        let mut rows: Vec<Row> = seen
            .iter()
            .map(|agent| {
                Row::labeled(
                    RowKind::Plain,
                    agent.name().to_string(),
                    agent
                        .project()
                        .as_ref()
                        .map(|root| root.as_ref().display().to_string())
                        .unwrap_or_default(),
                )
            })
            .collect();
        if rows.is_empty() {
            rows.push(Row::unlabeled(
                RowKind::Hint,
                MessageWords::NoAgents.to_string(),
            ));
        }
        let entries: Vec<AgentEntry> = seen.iter().map(AgentEntry::from).collect();
        Answer::of(rows, &json!({ AGENTS: entries }))
    }
}

/// The agent `raw` names, exactly as typed.
///
/// # Errors
/// Returns [`CliError::InvalidRecipient`] for a name no agent could have.
fn recipient(raw: &str) -> Result<AgentId, CliError> {
    AgentId::exactly(raw).ok_or_else(|| CliError::InvalidRecipient(raw.to_string()))
}

/// How far a send got, and why the user was told instead of the agent when
/// that is so.
fn reach_text(reach: Reach) -> String {
    match reach.reason() {
        Some(reason) => format!(
            "{} {reach} {} {}",
            MessageWords::Reached,
            MessageWords::Because,
            reason.text()
        ),
        None => format!("{} {reach}", MessageWords::Reached),
    }
}

/// The kind of row that says a send got as far as `reach`.
fn reach_kind(reach: Reach) -> RowKind {
    match reach {
        Reach::NotifiedUser(_) | Reach::Unreachable => RowKind::Hint,
        Reach::Queued | Reach::Prompted | Reach::MidTurn => RowKind::Ok,
    }
}

/// A broadcast as rows: each agent's copy, the agents not tried, and whether
/// some were left out or none was there.
fn broadcast_rows(sent: &BroadcastSent) -> Vec<Row> {
    let mut rows: Vec<Row> = sent
        .copies()
        .iter()
        .map(copy_row)
        .chain(sent.not_tried().iter().map(not_sent_row))
        .collect();
    if rows.is_empty() {
        rows.push(Row::unlabeled(
            RowKind::Hint,
            MessageWords::NoAgentsHere.to_string(),
        ));
    }
    if sent.more() {
        rows.push(Row::unlabeled(
            RowKind::Hint,
            format!("{} {BROADCAST_MAX}", MessageWords::LeftOut),
        ));
    }
    rows
}

/// The row of one agent's copy: how far it got, or why it was refused.
fn copy_row(copy: &BroadcastCopy) -> Row {
    match copy.outcome() {
        Ok(dispatched) => Row::labeled(
            reach_kind(dispatched.reach()),
            format!("{} {}", MessageWords::SentTo, copy.recipient()),
            reach_text(dispatched.reach()),
        ),
        Err(error) => not_sent_row(copy.recipient()).with_note(error.to_string()),
    }
}

/// The row of an agent that has no copy of a broadcast.
fn not_sent_row(recipient: &AgentId) -> Row {
    Row::labeled(
        RowKind::Fail,
        recipient.to_string(),
        MessageWords::NotSent.to_string(),
    )
}

/// A message as rows: who sent it to whom and when, marked when it is a copy
/// of a broadcast, then each line of its
/// body.
fn message_rows(message: &Message) -> Vec<Row> {
    let from = sender(message.sender());
    let sent_at = message.sent_at().to_wire();
    let head = Row::labeled(
        RowKind::Plain,
        format!("{from} {} {}", MessageWords::To, message.recipient()),
        match message.audience() {
            Audience::One => sent_at,
            Audience::Project => format!("{sent_at} {}", MessageWords::Broadcast),
        },
    );
    iter::once(head)
        .chain(
            message
                .body()
                .lines()
                .map(|line| Row::unlabeled(RowKind::Plain, line.to_string())),
        )
        .collect()
}

/// How a sender is shown: the CLI by name, an agent by its label.
fn sender(author: &Author) -> String {
    if author.is_human() {
        MessageWords::ViaCli.to_string()
    } else {
        author.label().to_string()
    }
}

/// The message `text` makes.
///
/// # Errors
/// Returns [`CliError::InvalidMessage`] for one out of form.
fn message_body(text: &str) -> Result<MessageBody, CliError> {
    MessageBody::try_new(text).map_err(CliError::InvalidMessage)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use muster_domain::{
        coordination::{
            MailArrival,
            testing::{FakeMailFlags, FakeMailImages, RecordingWaker},
        },
        port::{Mailbox, StackStore},
        terminal_workspace::PaneAddress,
        value::{ProjectRoot, WorkspacePaneId},
    };
    use muster_store::{SqliteStore, test_support::fresh_store};
    use serde_json::Value;

    use super::*;

    /// The agent the tests send to.
    const BOB: &str = "bob";
    /// The images of the runs whose copies no test looks at.
    static IMAGES: FakeMailImages = FakeMailImages::new();

    /// A folder in no project.
    fn elsewhere() -> Result<ProjectTarget, CliError> {
        Ok(ProjectTarget::Unregistered(
            ProjectRoot::try_new("/elsewhere".into()).unwrap(),
        ))
    }

    /// The run of `command` over `store` and `flags`, listing a page of
    /// `limit` for `to` when given.
    fn run_of<'a>(
        command: Option<MessageCommand>,
        to: Option<&'a str>,
        limit: Option<usize>,
        store: &'a SqliteStore,
        flags: &'a FakeMailFlags,
        waker: &'a RecordingWaker,
    ) -> MessageRun<'a> {
        MessageRun::builder()
            .command(command)
            .to(to)
            .limit(limit.map(|limit| PageSize::try_new(limit).unwrap()))
            .cursor(None)
            .state(store)
            .flags(flags)
            .images(&IMAGES)
            .waker(waker)
            .project_named(false)
            .target(elsewhere())
            .build()
    }

    /// The JSON `command` answers over `store` and `flags`, listing for
    /// `to` when given.
    fn run(
        command: Option<MessageCommand>,
        to: Option<&str>,
        store: &SqliteStore,
        flags: &FakeMailFlags,
        waker: &RecordingWaker,
    ) -> Result<Value, CliError> {
        run_of(command, to, None, store, flags, waker)
            .run()
            .map(|answer| answer.json().clone())
    }

    /// The JSON a send of `body` to `to` answers over `store` and `flags`.
    fn send(
        to: &str,
        body: &str,
        store: &SqliteStore,
        flags: &FakeMailFlags,
        waker: &RecordingWaker,
    ) -> Result<Value, CliError> {
        let command = MessageCommand::Send {
            to: to.to_string(),
            body: body.to_string(),
            image: None,
        };
        run(Some(command), None, store, flags, waker)
    }

    /// A send from the CLI to a name never seen says so and leaves no flag
    /// for it; once the agent was seen, a send raises its flag. Either
    /// lists from the CLI, for its recipient alone.
    #[test]
    fn a_sent_message_lists_and_flags_only_a_seen_agent() {
        let (store, _scratch) = fresh_store();
        let (flags, waker) = (FakeMailFlags::default(), RecordingWaker::default());
        let bob = AgentId::parse(BOB).unwrap();

        let sent = send(BOB, "deploy is done", &store, &flags, &waker).unwrap();
        assert_eq!(sent["sent_to"], BOB);
        assert_eq!(sent["seen"], false);
        assert!(!flags.is_raised(&bob));
        store.waiting(&bob, None, 0).unwrap();
        assert_eq!(
            send(BOB, "and tested", &store, &flags, &waker).unwrap()["seen"],
            true
        );
        assert!(flags.is_raised(&bob));

        let listed = run(None, None, &store, &flags, &waker).unwrap();
        assert_eq!(listed["messages"][0]["body"], "deploy is done");
        assert_eq!(listed["messages"][0]["to"], BOB);
        let other = run(None, Some("alice"), &store, &flags, &waker).unwrap();
        assert_eq!(other["messages"].as_array().unwrap().len(), 0);
    }

    /// A page with more after it says how to read on, for the same
    /// recipient and page size, and its JSON carries the cursor as
    /// `message_list`'s does.
    #[test]
    fn reading_on_keeps_the_recipient_and_page_size() {
        let (store, _scratch) = fresh_store();
        let (flags, waker) = (FakeMailFlags::default(), RecordingWaker::default());
        send(BOB, "one", &store, &flags, &waker).unwrap();
        send(BOB, "two", &store, &flags, &waker).unwrap();

        let page = run_of(None, Some(BOB), Some(1), &store, &flags, &waker)
            .run()
            .unwrap();

        assert_eq!(page.json()["more"], true);
        let cursor = page.json()["cursor"].as_str().unwrap().to_string();
        let hint = page.rows().last().unwrap().detail().clone();
        assert!(
            hint.ends_with(&format!("--to {BOB} --limit 1 --cursor {cursor}`")),
            "{hint}"
        );
    }

    /// A broadcast from the CLI reaches the agents seen in its project, a
    /// named project included, and is refused outside every project.
    #[test]
    fn a_broadcast_reaches_the_projects_agents() {
        let (store, scratch) = fresh_store();
        let root = ProjectRoot::try_new(scratch.path().canonicalize().unwrap()).unwrap();
        store.register(&root, &Author::human()).unwrap();
        store
            .waiting(&AgentId::parse(BOB).unwrap(), Some(&root), 0)
            .unwrap();
        store
            .waiting(&AgentId::parse("alice").unwrap(), None, 0)
            .unwrap();
        let (flags, waker) = (FakeMailFlags::default(), RecordingWaker::default());
        let command = MessageCommand::Broadcast {
            body: "main is red".to_string(),
            image: None,
        };

        let answer = MessageRun::builder()
            .command(Some(command))
            .to(None)
            .limit(None)
            .cursor(None)
            .state(&store)
            .flags(&flags)
            .images(&IMAGES)
            .waker(&waker)
            .project_named(true)
            .target(Ok(ProjectTarget::Unregistered(root)))
            .build()
            .run()
            .unwrap();

        assert_eq!(answer.json()["sent"].as_array().unwrap().len(), 1);
        assert_eq!(answer.json()["sent"][0]["sent_to"], BOB);
        assert!(!answer.failed());
        let listed = run_of(None, None, None, &store, &flags, &waker)
            .run()
            .unwrap();
        let marker = MessageWords::Broadcast.to_string();
        assert!(listed.shown().contains(&marker), "{}", listed.shown());
        let command = MessageCommand::Broadcast {
            body: "main is red".to_string(),
            image: None,
        };
        let outside = run(Some(command), None, &store, &flags, &waker);
        assert!(outside.is_err(), "{outside:?}");
    }

    /// An image's copy is named at the end of the message, and a file that
    /// is no image sends nothing.
    #[test]
    fn a_send_carries_its_image() {
        let (store, _scratch) = fresh_store();
        let (flags, waker) = (FakeMailFlags::default(), RecordingWaker::default());
        for image in ["/shots/a.png", "/shots/secret.env"] {
            let command = MessageCommand::Send {
                to: BOB.to_string(),
                body: "look".to_string(),
                image: Some(PathBuf::from(image)),
            };
            let sent = run(Some(command), None, &store, &flags, &waker);
            assert_eq!(sent.is_ok(), image.ends_with("png"), "{sent:?}");
        }

        let listed = run(None, None, &store, &flags, &waker).unwrap();
        let messages = listed["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0]["body"], "look\n\n[image: /kept/a.png]");
    }

    /// A broadcast with no project to go to copies no image.
    #[test]
    fn a_broadcast_outside_a_project_copies_no_image() {
        let (store, _scratch) = fresh_store();
        let (flags, waker) = (FakeMailFlags::default(), RecordingWaker::default());
        let images = FakeMailImages::new();

        let refused = MessageRun::builder()
            .command(Some(MessageCommand::Broadcast {
                body: "look".to_string(),
                image: Some(PathBuf::from("/shots/a.png")),
            }))
            .to(None)
            .limit(None)
            .cursor(None)
            .state(&store)
            .flags(&flags)
            .images(&images)
            .waker(&waker)
            .project_named(false)
            .target(elsewhere())
            .build()
            .run();

        assert!(refused.is_err(), "{refused:?}");
        assert!(images.kept().is_empty());
    }

    /// `muster message agents` with a default page.
    fn agents() -> MessageCommand {
        MessageCommand::Agents {
            limit: PageSize::default(),
        }
    }

    /// A listing's options given with a subcommand are refused, never
    /// silently dropped, a `--limit` of the default page size included.
    #[test]
    fn listing_options_with_a_subcommand_are_refused() {
        let (store, _scratch) = fresh_store();
        let (flags, waker) = (FakeMailFlags::default(), RecordingWaker::default());
        let to = run(Some(agents()), Some(BOB), &store, &flags, &waker);
        let default_limit = run_of(
            Some(agents()),
            None,
            Some(PageSize::default().into_inner()),
            &store,
            &flags,
            &waker,
        )
        .run();

        assert!(matches!(to, Err(CliError::Usage(_))), "{to:?}");
        assert!(
            matches!(default_limit, Err(CliError::Usage(_))),
            "{default_limit:?}"
        );
    }

    /// The global --project is refused, as mail reaches every project.
    #[test]
    fn a_named_project_is_refused() {
        let (store, _scratch) = fresh_store();
        let (flags, waker) = (FakeMailFlags::default(), RecordingWaker::default());

        let refused = MessageRun::builder()
            .command(None)
            .to(None)
            .limit(None)
            .cursor(None)
            .state(&store)
            .flags(&flags)
            .images(&IMAGES)
            .waker(&waker)
            .project_named(true)
            .target(elsewhere())
            .build()
            .run();

        assert!(matches!(refused, Err(CliError::Usage(_))), "{refused:?}");
    }

    /// A send from the CLI wakes an agent seen before, in the pane its
    /// session started in, and no name never seen.
    #[test]
    fn a_send_wakes_only_a_seen_agent() {
        let (store, _scratch) = fresh_store();
        let (flags, waker) = (FakeMailFlags::default(), RecordingWaker::default());
        let bob = AgentId::parse(BOB).unwrap();
        let address = PaneAddress::builder()
            .pane(WorkspacePaneId::try_new("w4:p2").unwrap())
            .server("/run/herdr.sock".into())
            .build();

        send("alice", "review is up", &store, &flags, &waker).unwrap();
        store.start_session(&bob, None, Some(&address)).unwrap();
        send(BOB, "review is up", &store, &flags, &waker).unwrap();

        let woken = MailArrival::builder()
            .recipient(bob)
            .address(Some(address))
            .build();
        assert_eq!(waker.woken(), [woken]);
    }

    /// A recipient the id rules would rewrite, and a blank body, are
    /// refused before anything is stored.
    #[test]
    fn a_message_out_of_form_is_refused() {
        let (store, _scratch) = fresh_store();
        let (flags, waker) = (FakeMailFlags::default(), RecordingWaker::default());

        assert!(matches!(
            send("Bob Smith", "hi", &store, &flags, &waker),
            Err(CliError::InvalidRecipient(_))
        ));
        assert!(matches!(
            send(BOB, " ", &store, &flags, &waker),
            Err(CliError::InvalidMessage(_))
        ));
        assert!(matches!(
            run(None, Some("not an agent"), &store, &flags, &waker),
            Err(CliError::InvalidRecipient(_))
        ));
        let listed = run(None, None, &store, &flags, &waker).unwrap();
        assert_eq!(listed["messages"].as_array().unwrap().len(), 0);
    }

    /// The long help derives how long messages are kept, and says the
    /// project option does not narrow them.
    #[test]
    fn the_long_help_names_the_retention() {
        let help = message_long_help();

        assert!(help.contains("kept for 7 days."), "{help}");
        assert!(help.contains("only `broadcast` takes --project"), "{help}");
    }

    /// What stands for a time a run stamped, which changes every run.
    const TIME: &str = "<time>";
    /// The JSON keys holding a time.
    const TIME_KEYS: [&str; 2] = ["sent_at", "seen_at"];

    /// `answer`'s rows as printed, then its JSON, each stamped time shown
    /// as [`TIME`], so a snapshot holds still.
    fn steady(answer: &Answer) -> String {
        let mut text = format!(
            "{}\n---\n{}",
            answer.shown(),
            serde_json::to_string_pretty(answer.json()).unwrap()
        );
        for time in stamped(answer.json()) {
            text = text.replace(&time, TIME);
        }
        text
    }

    /// Every time `value` holds under one of [`TIME_KEYS`].
    fn stamped(value: &Value) -> Vec<String> {
        match value {
            Value::Array(items) => items.iter().flat_map(stamped).collect(),
            Value::Object(fields) => fields
                .iter()
                .flat_map(|(key, field)| match field {
                    Value::String(time) if TIME_KEYS.contains(&key.as_str()) => {
                        vec![time.clone()]
                    },
                    _ => stamped(field),
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    /// A send, a listing and the agents seen print their rows and JSON in
    /// the shape the snapshots hold.
    #[test]
    fn the_message_tables_and_json_hold_their_shape() {
        let (store, _scratch) = fresh_store();
        let (flags, waker) = (FakeMailFlags::default(), RecordingWaker::default());
        let unseen = run_of(
            Some(MessageCommand::Send {
                to: BOB.to_string(),
                body: "deploy is done".to_string(),
                image: None,
            }),
            None,
            None,
            &store,
            &flags,
            &waker,
        )
        .run()
        .unwrap();
        store
            .waiting(&AgentId::parse(BOB).unwrap(), None, 0)
            .unwrap();
        send(BOB, "and tested\nall green", &store, &flags, &waker).unwrap();

        let listed = run_of(None, None, None, &store, &flags, &waker)
            .run()
            .unwrap();
        let agents = run_of(Some(agents()), None, None, &store, &flags, &waker)
            .run()
            .unwrap();

        insta::assert_snapshot!("message_send_unseen", steady(&unseen));
        insta::assert_snapshot!("message_list", steady(&listed));
        insta::assert_snapshot!("message_agents", steady(&agents));
    }
}
