use std::time::Duration;

use getset::{CopyGetters, Getters};
use muster_domain::{
    coordination::{Audience, BROADCAST_MAX, Message},
    value::printable,
};
use serde::Serialize;
use typed_builder::TypedBuilder;

use super::shown_body::shown_body;
use crate::AgentMark;

/// The most letters the view shows: the newest, to anyone.
pub(crate) const VIEW_MAIL_MAX: usize = 50;
/// The most messages the letters are read from: a broadcast is a message
/// for each agent, so more are read than letters shown.
pub(crate) const VIEW_MAIL_READ_MAX: usize = 200;
/// The longest one broadcast takes to store its copies, past which the same
/// words are another broadcast.
const BROADCAST_SPAN: Duration = Duration::from_secs(60);

/// What one agent told another, or every agent of a project at once, as the
/// page shows it: who sent it, to whom, from which project, what it says and
/// when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Getters, CopyGetters, TypedBuilder)]
#[getset(get = "pub")]
pub(crate) struct MailView {
    /// Its id, which the page keys it by: a broadcast's first copy's.
    id: i64,
    /// The mark of whoever sent it.
    sender: AgentMark,
    /// The sender's own label.
    label: String,
    /// The agents it is for, in the order it was sent to them.
    to: Vec<String>,
    /// Whether it was sent to every agent of a project at once.
    #[getset(skip)]
    #[get_copy = "pub"]
    broadcast: bool,
    /// The folder of the project it was sent from, if any.
    project: Option<String>,
    /// What it says.
    body: String,
    /// When it was sent, a broadcast's last copy, in seconds since the epoch.
    at: u64,
}

impl MailView {
    /// The letters `messages`, newest first, make up: each message its own,
    /// but the copies of one broadcast a single letter to all who got one.
    pub(crate) fn letters(messages: &[Message]) -> Vec<Self> {
        messages.iter().fold(Vec::new(), |mut letters, message| {
            let copy = Self::from(message);
            match letters.iter_mut().find(|letter| letter.is_sent_with(&copy)) {
                Some(letter) => letter.join(copy),
                None => letters.push(copy),
            }
            letters
        })
    }

    /// Whether this is a broadcast that may have more copies before a
    /// message sent at `sent_at`: one not at the most a broadcast reaches,
    /// whose span goes back that far, whatever was stored between its copies.
    pub(crate) fn may_go_back_past(&self, sent_at: u64) -> bool {
        self.broadcast
            && self.to.len() < BROADCAST_MAX
            && self.at.saturating_sub(sent_at) <= BROADCAST_SPAN.as_secs()
    }

    /// Whether `copy`, no newer than this letter, is another copy of the
    /// same broadcast: the same words from the same sender, close in time,
    /// to an agent this letter does not name yet.
    fn is_sent_with(&self, copy: &Self) -> bool {
        self.broadcast
            && copy.broadcast
            && self.label == copy.label
            && self.project == copy.project
            && self.body == copy.body
            && self.at.abs_diff(copy.at) <= BROADCAST_SPAN.as_secs()
            && !copy.to.iter().any(|agent| self.to.contains(agent))
    }

    /// Takes in `earlier`, a copy stored before every one it holds.
    fn join(&mut self, earlier: Self) {
        self.id = earlier.id;
        self.to.splice(0..0, earlier.to);
    }
}

impl From<&Message> for MailView {
    fn from(message: &Message) -> Self {
        Self::builder()
            .id(message.id().into_inner())
            .sender(AgentMark::of(message.sender()))
            .label(message.sender().label().to_string())
            .to(vec![message.recipient().to_string()])
            .broadcast(*message.audience() == Audience::Project)
            .project(
                message
                    .project()
                    .as_ref()
                    .map(|root| printable(&root.as_ref().display().to_string())),
            )
            .body(shown_body(message.body().as_ref()))
            .at(message.sent_at().into_inner())
            .build()
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::{
        coordination::{AgentId, Author, EntryPosition, MessageBody, MessageKind},
        value::EpochSeconds,
    };

    use super::*;

    /// The message `id` to `to` for `audience`, sent at `at`.
    fn message(id: i64, to: &str, audience: Audience, at: u64) -> Message {
        Message::builder()
            .id(EntryPosition::try_new(id).unwrap())
            .sender(Author::agent("claude@alice"))
            .recipient(AgentId::parse(to).unwrap())
            .project(None)
            .body(MessageBody::try_new("main is broken").unwrap())
            .kind(MessageKind::Mail)
            .sent_at(EpochSeconds::new(at))
            .audience(audience)
            .build()
    }

    /// Each letter's id and who it is for.
    fn sent_to(letters: &[MailView]) -> Vec<(i64, String)> {
        letters
            .iter()
            .map(|letter| (letter.id, letter.to.join(" ")))
            .collect()
    }

    /// A broadcast's copies are one letter, in the order they were sent,
    /// also when another message was stored between them; the same words
    /// sent to one agent stay a letter of their own.
    #[test]
    fn a_broadcast_is_one_letter() {
        let letters = MailView::letters(&[
            message(4, "carol", Audience::Project, 102),
            message(3, "dave", Audience::One, 101),
            message(2, "bob", Audience::Project, 101),
            message(1, "erin", Audience::Project, 100),
        ]);

        assert_eq!(sent_to(&letters), [
            (1, "erin bob carol".to_string()),
            (3, "dave".to_string())
        ]);
        assert!(letters[0].broadcast());
        assert!(!letters[1].broadcast());
    }

    /// The same words broadcast again, at once or later, are another letter.
    #[test]
    fn the_same_words_broadcast_again_are_another_letter() {
        let later = 100 + BROADCAST_SPAN.as_secs() + 1;
        let letters = MailView::letters(&[
            message(4, "carol", Audience::Project, later),
            message(3, "bob", Audience::Project, 100),
            message(2, "carol", Audience::Project, 100),
            message(1, "bob", Audience::Project, 100),
        ]);

        assert_eq!(sent_to(&letters), [
            (4, "carol".to_string()),
            (2, "carol bob".to_string()),
            (1, "bob".to_string())
        ]);
    }

    /// The span runs from a broadcast's last copy, so copies strung out past
    /// it are not all one letter.
    #[test]
    fn copies_past_the_span_are_another_letter() {
        let letters = MailView::letters(&[
            message(3, "carol", Audience::Project, 118),
            message(2, "bob", Audience::Project, 59),
            message(1, "erin", Audience::Project, 0),
        ]);

        assert_eq!(sent_to(&letters), [
            (2, "bob carol".to_string()),
            (1, "erin".to_string())
        ]);
    }
}
