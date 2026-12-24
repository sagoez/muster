use strum::{Display, EnumIter, EnumString};

/// What a stored message is: mail a sender wrote, or a notice muster wrote
/// for an agent waiting on a todo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Display, EnumString, EnumIter)]
#[strum(serialize_all = "kebab-case")]
pub enum MessageKind {
    /// A message an agent or the human sent.
    Mail,
    /// A todo the recipient waits on became claimable.
    TodoReady,
    /// A todo the recipient waits on was finished or deleted.
    TodoGone,
}

impl MessageKind {
    /// Whether muster wrote it, as answer to the recipient's own wait.
    #[must_use]
    pub const fn is_notice(self) -> bool {
        !matches!(self, Self::Mail)
    }
}

#[cfg(test)]
mod tests {
    use strum::IntoEnumIterator;

    use super::*;

    /// Every kind round-trips through the text its column stores.
    #[test]
    fn kinds_round_trip_as_kebab_case() {
        let names: Vec<String> = MessageKind::iter().map(|kind| kind.to_string()).collect();
        assert_eq!(names, ["mail", "todo-ready", "todo-gone"]);
        for kind in MessageKind::iter() {
            assert_eq!(kind.to_string().parse::<MessageKind>(), Ok(kind));
        }
    }
}
