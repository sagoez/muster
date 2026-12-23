use muster_domain::coordination::MessageKind;
use strum::{Display, EnumProperty};

/// Opens every notice, before the todo's id.
const LEAD: &str = "muster: the todo you wait on,";
/// The most bytes of a todo's title a notice quotes, so the longest title
/// with the longest id and label still fits a message body.
const TITLE_SHOWN_MAX_BYTES: usize = 1_200;
/// Ends a title cut short.
const SHORTENED: &str = "...";
/// The property holding what a reason says happened, before who did it.
const PHRASE: &str = "phrase";
/// The property holding what a reason tells the waiter to do.
const CLOSING: &str = "closing";

/// Why a notice tells an agent about the todo it waits on, and the words
/// muster writes for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumProperty)]
#[strum(serialize_all = "kebab-case")]
pub(super) enum NoticeReason {
    /// The todo can be claimed now.
    #[strum(props(
        phrase = "can be claimed now, after a change by",
        closing = "It is not claimed for you: claim it with todo_claim if you still want it; \
            another waiter may take it first."
    ))]
    Ready,
    /// The todo was finished.
    #[strum(props(phrase = "was finished by", closing = "Nothing is left to wait for."))]
    Finished,
    /// The todo was deleted.
    #[strum(props(phrase = "was deleted by", closing = "Nothing is left to wait for."))]
    Deleted,
}

impl NoticeReason {
    /// The notice for the todo `id` titled `title`, after a write by `by`.
    pub(super) fn body(self, id: &str, title: &str, by: &str) -> String {
        format!(
            "{LEAD} {id} \"{title}\", {} {by}. {}",
            self.get_str(PHRASE).unwrap_or_default(),
            self.get_str(CLOSING).unwrap_or_default(),
            title = Self::shown_title(title),
        )
    }

    /// `title` within [`TITLE_SHOWN_MAX_BYTES`], cut at a character and marked
    /// when longer.
    fn shown_title(title: &str) -> String {
        if title.len() <= TITLE_SHOWN_MAX_BYTES {
            return title.to_owned();
        }
        let room = TITLE_SHOWN_MAX_BYTES - SHORTENED.len();
        let end = (0..=room)
            .rev()
            .find(|&at| title.is_char_boundary(at))
            .unwrap_or_default();
        format!("{}{SHORTENED}", &title[..end])
    }
}

impl From<NoticeReason> for MessageKind {
    /// The kind a notice for `reason` is stored as.
    fn from(reason: NoticeReason) -> Self {
        match reason {
            NoticeReason::Ready => Self::TodoReady,
            NoticeReason::Finished | NoticeReason::Deleted => Self::TodoGone,
        }
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::coordination::{
        MESSAGE_BODY_MAX_BYTES, MessageBody, TODO_ID_MAX_CHARS, TODO_TITLE_MAX_CHARS,
    };

    use super::*;

    /// The longest title, id and label, all of four-byte characters, still
    /// make a body a message holds.
    #[test]
    fn the_longest_notice_fits_a_message() {
        let wide = "\u{1F600}";
        let body = NoticeReason::Ready.body(
            &wide.repeat(TODO_ID_MAX_CHARS),
            &wide.repeat(TODO_TITLE_MAX_CHARS),
            &"a".repeat(130),
        );
        assert!(body.len() <= MESSAGE_BODY_MAX_BYTES, "{}", body.len());
        assert!(MessageBody::try_new(body).is_ok());
    }
}
