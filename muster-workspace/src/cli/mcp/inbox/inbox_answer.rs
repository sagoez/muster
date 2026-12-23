use getset::CopyGetters;
use muster_application::{MailCheck, MailRoom};
use muster_domain::{coordination::MailTrust, value::Pid};
use muster_os::clock::epoch_now;
use typed_builder::TypedBuilder;

use crate::cli::{
    command_line::cli_ports::CliPorts,
    mcp::{
        context::fence::Fence,
        hook_agent::HookAgent,
        hook_event::HookEvent,
        inbox::{
            inbox_input::InboxInput,
            inbox_reply::InboxReply,
            mail_letter::{HOOK_TEXT_MAX_CHARS, MailLetter},
            unread_sent::UnreadSent,
        },
    },
};

/// Between the mail letter and the note of unread mail.
const PARAGRAPH_BREAK: &str = "\n\n";

/// The most messages one hook shows, so the fullest letter fits what an
/// agent reads of a hook's text; the rest wait for the next hook.
pub const DELIVERY_MAX: usize = 3;

/// The answer to an agent's hook: the mail waiting for it, as the event's
/// reply, delivered once that reply is printed.
#[derive(CopyGetters, TypedBuilder)]
#[getset(get_copy = "pub")]
pub struct InboxAnswer<'a> {
    /// The CLI's state, service and agent markers.
    ports: &'a dyn CliPorts,
    /// The hook's environment, which may name the agent.
    env: &'a dyn Fn(&str) -> Option<String>,
    /// The hook's own process, a descendant of the agent's.
    hook: Pid,
}

impl InboxAnswer<'_> {
    /// The reply to the hook input `raw`, none when no mail is shown: an
    /// event the inbox does not answer, a subagent's call, a stop a hook
    /// already blocked, an agent no name is found for, a flag not raised
    /// for a check that needs one, no database yet, or any failure. Nothing
    /// is marked delivered until [`InboxReply::shown`]; a raised flag with
    /// nothing waiting is lowered here. A session start holding another
    /// conversation is recorded first, with the herdr pane it runs in, so
    /// the mail then waiting shows as sent before it and a later send can
    /// wake it there.
    pub fn answer(&self, raw: &str) -> Option<InboxReply> {
        let input: InboxInput = serde_json::from_str(raw).ok()?;
        let event = input.event()?;
        let check = event.mail_check()?;
        if input.in_subagent() || (event == HookEvent::Stop && input.continues_a_stop()) {
            return None;
        }
        let markers = self.ports().agent_markers();
        let occupant = self.ports().pane_occupant();
        let agent = HookAgent::builder()
            .markers(markers.as_ref())
            .occupant(occupant.as_ref())
            .env(self.env())
            .session(input.session())
            .hook(self.hook())
            .wait(input.marker_wait())
            .build();
        let identity = agent.identity()?;
        let me = identity.name().clone();
        let flags = self.ports().mail_flags();
        if check == MailCheck::WhenFlagged && !flags.is_raised(&me) {
            return None;
        }
        self.ports().existing_state().ok()?.current()?;
        let state = self.ports().open_state().ok()?;
        let project = input
            .cwd()
            .and_then(|dir| state.project_containing(dir).ok().flatten())
            .map(|project| project.root().clone());
        let room = MailRoom::builder()
            .mailbox(state.as_ref())
            .flags(flags.as_ref())
            .build();
        if input.changes_the_conversation() {
            let _ = room.start_session(&me, project.as_ref(), identity.pane().as_ref());
        }
        let delivery = room
            .collect(&me, project.as_ref(), DELIVERY_MAX, check)
            .ok()??;
        let unread = input
            .changes_the_conversation()
            .then(|| UnreadSent::found(state.as_ref(), &me, epoch_now()).note())
            .flatten();
        if delivery.messages().is_empty() && unread.is_none() {
            let _ = room.acknowledge(&me, &delivery);
            return None;
        }
        // Settings that cannot be read leave the stricter wording, which
        // never has the agent act without the user.
        let trust = state
            .load()
            .map_or(MailTrust::Information, |settings| *settings.mail_trust());
        let mail = (!delivery.messages().is_empty())
            .then(|| MailLetter::of(&delivery, trust, &Fence::fresh()));
        let text = event.reply(&Self::joined(mail, unread));
        Some(
            InboxReply::builder()
                .text(text)
                .recipient(me)
                .delivery(delivery)
                .state(state)
                .flags(flags)
                .build(),
        )
    }

    /// The mail letter and the note of unread mail, whichever there are,
    /// one after the other; the note is left to a later session when both
    /// would not fit a hook's text, so it never has mail cut.
    fn joined(mail: Option<String>, unread: Option<String>) -> String {
        let Some(mail) = mail else {
            return unread.unwrap_or_default();
        };
        unread
            .map(|unread| format!("{mail}{PARAGRAPH_BREAK}{unread}"))
            .filter(|both| both.chars().count() <= HOOK_TEXT_MAX_CHARS)
            .unwrap_or(mail)
    }
}

#[cfg(test)]
mod tests {
    use std::process;

    use muster_domain::{
        coordination::{
            AgentId, Audience, Author, HERDR_PANE_ENV, MailArrival, MessageBody, Outgoing,
        },
        terminal_workspace::{HERDR_SOCKET_ENV, PaneAddress},
    };
    use muster_store::test_support::fresh_store;
    use serde_json::{Value, json};

    use super::*;
    use crate::cli::command_line::fake_ports::FakePorts;

    /// The herdr pane the hooks run in, which names the agent.
    const PANE: &str = "3";
    /// The socket of the herdr server [`PANE`] belongs to.
    const SERVER: &str = "/run/herdr.sock";

    /// The environment of a hook in herdr's pane [`PANE`] of [`SERVER`].
    fn in_herdr(key: &str) -> Option<String> {
        match key {
            HERDR_PANE_ENV => Some(PANE.to_owned()),
            HERDR_SOCKET_ENV => Some(SERVER.to_owned()),
            _ => None,
        }
    }

    /// The agent a hook in [`PANE`] is.
    fn agent() -> AgentId {
        AgentId::named(None, &in_herdr).unwrap()
    }

    /// Sends the agent `body` through `ports`, raising its flag and waking
    /// it, the agent seen first as one whose session started is.
    fn send(ports: &FakePorts, body: &str) {
        let state = ports.open_state().unwrap();
        state.waiting(&agent(), None, 0).unwrap();
        MailRoom::builder()
            .mailbox(state.as_ref())
            .flags(ports.mail_flags().as_ref())
            .build()
            .send(
                &Outgoing::builder()
                    .sender(Author::human())
                    .recipient(agent())
                    .project(None)
                    .body(MessageBody::try_new(body).unwrap())
                    .audience(Audience::One)
                    .build(),
                ports.waker(),
            )
            .unwrap();
    }

    /// A new conversation in a herdr pane records the pane, so mail sent
    /// after wakes the agent there.
    #[test]
    fn a_new_conversation_records_its_pane_for_the_wake() {
        let (store, _scratch) = fresh_store();
        let ports = FakePorts::new(store);
        let started = json!({"hook_event_name": "SessionStart", "source": "startup", "cwd": "/"});

        assert_eq!(answer(&ports, &started), None);
        send(&ports, "the api is up");

        let woken = MailArrival::builder()
            .recipient(agent())
            .address(PaneAddress::from_env(in_herdr))
            .build();
        assert!(woken.address().is_some());
        assert_eq!(ports.waker().woken(), [woken]);
    }

    /// A new session learns of its earlier mail only once it went unread for
    /// the wait: mail it sent a moment ago says nothing.
    #[test]
    fn a_new_session_is_told_nothing_of_mail_just_sent() {
        let (store, _scratch) = fresh_store();
        let ports = FakePorts::new(store);
        let state = ports.open_state().unwrap();
        MailRoom::builder()
            .mailbox(state.as_ref())
            .flags(ports.mail_flags().as_ref())
            .build()
            .send(
                &Outgoing::builder()
                    .sender(agent().author())
                    .recipient(AgentId::exactly("claude-2").unwrap())
                    .project(None)
                    .body(MessageBody::try_new("the api is up").unwrap())
                    .audience(Audience::One)
                    .build(),
                ports.waker(),
            )
            .unwrap();
        let started = json!({"hook_event_name": "SessionStart", "source": "startup", "cwd": "/"});

        assert_eq!(answer(&ports, &started), None);
    }

    /// The reply to the hook input `input` run over `ports`, not yet shown.
    fn reply(ports: &FakePorts, input: &Value) -> Option<InboxReply> {
        InboxAnswer::builder()
            .ports(ports)
            .env(&in_herdr)
            .hook(Pid::try_new(process::id()).unwrap())
            .build()
            .answer(&input.to_string())
    }

    /// The reply, as JSON, to the hook input `input` run over `ports`, shown
    /// as a hook that printed it does.
    fn answer(ports: &FakePorts, input: &Value) -> Option<Value> {
        let reply = reply(ports, input)?;
        reply.shown();
        Some(serde_json::from_str(reply.text()).unwrap())
    }

    /// A reply never printed, as when the watchdog ends the hook first,
    /// leaves its mail announced, and the next hook shows it.
    #[test]
    fn mail_a_hook_never_printed_shows_again() {
        let (store, _scratch) = fresh_store();
        let ports = FakePorts::new(store);
        send(&ports, "the api is up");
        let call = json!({"hook_event_name": "PostToolUse", "cwd": "/"});

        assert!(reply(&ports, &call).is_some());
        assert!(ports.mail_flags().is_raised(&agent()));
        let shown = answer(&ports, &call).unwrap();
        let context = shown["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap();
        assert!(context.contains("the api is up"), "{context}");
        assert_eq!(answer(&ports, &call), None);
        assert!(!ports.mail_flags().is_raised(&agent()));
    }

    /// A raised flag shows the mail after a tool call, once.
    #[test]
    fn a_flagged_message_shows_after_a_call_once() {
        let (store, _scratch) = fresh_store();
        let ports = FakePorts::new(store);
        send(&ports, "the api is up");
        let call = json!({"hook_event_name": "PostToolUse", "session_id": "s", "cwd": "/"});

        let shown = answer(&ports, &call).unwrap();
        let context = shown["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap();
        assert!(context.contains("the api is up"), "{context}");
        assert_eq!(answer(&ports, &call), None);
    }

    /// A session start holding another conversation records when it
    /// started, even with no mail waiting; a compaction records nothing.
    #[test]
    fn a_new_conversation_records_its_session_start() {
        let (store, _scratch) = fresh_store();
        let ports = FakePorts::new(store);
        let state = ports.open_state().unwrap();
        let compacted = json!({"hook_event_name": "SessionStart", "source": "compact", "cwd": "/"});

        assert_eq!(answer(&ports, &compacted), None);
        let unmarked = state.waiting(&agent(), None, 0).unwrap();
        assert_eq!(*unmarked.session_started(), None);

        let started = json!({"hook_event_name": "SessionStart", "source": "startup", "cwd": "/"});
        assert_eq!(answer(&ports, &started), None);
        let marked = state.waiting(&agent(), None, 0).unwrap();
        assert!(marked.session_started().is_some(), "{marked:?}");
    }

    /// Mail whose flag never rose waits past every call, and a stop shows it
    /// as a block; a stop a hook already blocked shows nothing more.
    #[test]
    fn a_stop_shows_mail_no_flag_announced() {
        let (store, _scratch) = fresh_store();
        let ports = FakePorts::new(store);
        send(&ports, "hello");
        ports.mail_flags().lower(&agent());
        let call = json!({"hook_event_name": "PostToolUse", "cwd": "/"});
        assert_eq!(answer(&ports, &call), None);

        let continued = json!({"hook_event_name": "Stop", "stop_hook_active": true});
        assert_eq!(answer(&ports, &continued), None);

        let stop = answer(&ports, &json!({"hook_event_name": "Stop"})).unwrap();
        assert_eq!(stop["decision"], "block");
        assert!(stop["reason"].as_str().unwrap().contains("hello"));
    }

    /// A subagent's call shows nothing and leaves the mail and its flag for
    /// the agent's own next hook.
    #[test]
    fn a_subagent_leaves_the_mail_waiting() {
        let (store, _scratch) = fresh_store();
        let ports = FakePorts::new(store);
        send(&ports, "for the main agent");

        let sub = json!({"hook_event_name": "PostToolUse", "agent_id": "sub-1"});
        assert_eq!(answer(&ports, &sub), None);
        assert!(ports.mail_flags().is_raised(&agent()));
        assert!(answer(&ports, &json!({"hook_event_name": "PostToolUse"})).is_some());
    }

    /// The unread note follows the mail, stands alone without any, and is
    /// dropped rather than have a full letter cut.
    #[test]
    fn the_unread_note_never_has_mail_cut() {
        let note = Some("unread".to_string());
        let full = "m".repeat(HOOK_TEXT_MAX_CHARS);

        assert_eq!(InboxAnswer::joined(None, note.clone()), "unread");
        assert_eq!(
            InboxAnswer::joined(Some("mail".to_string()), note.clone()),
            format!("mail{PARAGRAPH_BREAK}unread")
        );
        assert_eq!(InboxAnswer::joined(Some(full.clone()), note), full);
    }
}
