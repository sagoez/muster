use strum::{Display, EnumIter, EnumMessage, EnumString};

/// Why mail could not be made known to its agent by a prompt, so the user
/// is told instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display, EnumIter, EnumMessage, EnumString)]
#[strum(serialize_all = "kebab-case")]
pub enum NoticeReason {
    /// No usable herdr pane is on record for the agent.
    #[strum(message = "no herdr pane is on record for it")]
    NoPane,
    /// The agent's pane has the user's focus, where they may be typing.
    #[strum(message = "its pane has your focus")]
    Focused,
    /// The agent's prompt holds text a nudge would send.
    #[strum(message = "its prompt holds a draft")]
    Draft,
    /// herdr does not report the agent waiting at its prompt.
    #[strum(message = "herdr does not report it waiting at its prompt")]
    NotWaiting,
    /// herdr's answer about the pane could not be read.
    #[strum(message = "herdr's answer about its pane could not be read")]
    Unreadable,
    /// herdr could not be reached, or refused the prompt.
    #[strum(message = "herdr could not be reached or refused the prompt")]
    HerdrFailed,
}

impl NoticeReason {
    /// The reason in words, for a notice.
    pub fn text(self) -> &'static str {
        self.get_message().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use strum::IntoEnumIterator;

    use super::*;

    /// Every reason says something a notice can show.
    #[test]
    fn every_reason_has_words() {
        for reason in NoticeReason::iter() {
            assert!(!reason.text().is_empty(), "{reason:?}");
        }
    }
}
