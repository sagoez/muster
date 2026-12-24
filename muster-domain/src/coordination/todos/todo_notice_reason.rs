use std::str::FromStr;

use strum::{EnumIter, EnumProperty};

use crate::coordination::MessageKind;

/// Opens every notice, before the todo's id.
const LEAD: &str = "muster: the todo you wait on,";
/// The property holding what a reason says happened, before who did it.
const PHRASE: &str = "phrase";
/// The property holding what a reason tells the waiter to do.
const CLOSING: &str = "closing";
/// The property holding the kind a notice for a reason is stored as.
const KIND: &str = "kind";

/// Why a notice tells an agent about the todo it waits on, and the words
/// muster writes for it. A notice names the todo by its id alone: its
/// title is any agent's text, and the notice is shown as muster's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, EnumProperty, EnumIter)]
pub enum TodoNoticeReason {
    /// The todo can be claimed now.
    #[strum(props(
        phrase = "can be claimed now, after a change by",
        closing = "It is not claimed for you: claim it with todo_claim if you still want it; \
            another waiter may take it first.",
        kind = "todo-ready"
    ))]
    Ready,
    /// The todo was finished.
    #[strum(props(
        phrase = "was finished by",
        closing = "Nothing is left to wait for.",
        kind = "todo-gone"
    ))]
    Finished,
    /// The todo was deleted.
    #[strum(props(
        phrase = "was deleted by",
        closing = "Nothing is left to wait for.",
        kind = "todo-gone"
    ))]
    Deleted,
}

impl TodoNoticeReason {
    /// The notice for the todo `id` after a change by `by`.
    #[must_use]
    pub fn body(self, id: &str, by: &str) -> String {
        format!(
            "{LEAD} {id}, {} {by}. {}",
            self.get_str(PHRASE).unwrap_or_default(),
            self.get_str(CLOSING).unwrap_or_default(),
        )
    }

    /// The kind a notice for this reason is stored as.
    #[must_use]
    pub fn kind(self) -> MessageKind {
        self.get_str(KIND)
            .and_then(|kind| MessageKind::from_str(kind).ok())
            .unwrap_or(MessageKind::TodoGone)
    }
}

#[cfg(test)]
mod tests {
    use strum::IntoEnumIterator;

    use super::*;
    use crate::coordination::{MESSAGE_BODY_MAX_BYTES, MessageBody, TODO_ID_MAX_CHARS};

    /// The longest label an agent writes under: a client and an id, each
    /// at most 64 characters, and the separator.
    const LONGEST_LABEL_CHARS: usize = 129;

    /// Every reason names a kind that parses, so none falls back.
    #[test]
    fn every_reason_names_its_kind() {
        for reason in TodoNoticeReason::iter() {
            let named = reason.get_str(KIND).unwrap();
            assert_eq!(reason.kind().to_string(), named);
            assert!(reason.kind().is_notice());
        }
    }

    /// The longest id of four-byte characters and the longest label still
    /// make a body a message holds.
    #[test]
    fn the_longest_notice_fits_a_message() {
        let body = TodoNoticeReason::Ready.body(
            &"\u{1F600}".repeat(TODO_ID_MAX_CHARS),
            &"a".repeat(LONGEST_LABEL_CHARS),
        );
        assert!(body.len() <= MESSAGE_BODY_MAX_BYTES, "{}", body.len());
        assert!(MessageBody::try_new(body).is_ok());
    }
}
