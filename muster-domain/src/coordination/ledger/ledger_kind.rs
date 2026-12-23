use strum::{Display, EnumIter, EnumString};

/// What a ledger entry records an agent doing or knowing about its work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Display, EnumString, EnumIter)]
#[strum(serialize_all = "kebab-case")]
pub enum LedgerKind {
    /// What the agent set out to do, and why.
    Intent,
    /// Where the work stands now: doing, waiting on, blocked by.
    Status,
    /// A choice made, with what it was chosen over.
    Decision,
    /// What the next agent needs to take the work up where it stopped.
    Handover,
}

impl LedgerKind {
    /// Whether an entry of this kind is sent to the issue its todo is linked
    /// to: a status changes too often to tell people each one.
    pub fn is_sent(self) -> bool {
        match self {
            Self::Intent | Self::Decision | Self::Handover => true,
            Self::Status => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use strum::IntoEnumIterator;

    use super::*;

    /// Every kind round-trips through the text its column stores.
    #[test]
    fn kinds_round_trip_as_kebab_case() {
        let names: Vec<String> = LedgerKind::iter().map(|kind| kind.to_string()).collect();
        assert_eq!(names, ["intent", "status", "decision", "handover"]);
        for kind in LedgerKind::iter() {
            assert_eq!(kind.to_string().parse::<LedgerKind>(), Ok(kind));
        }
    }
}
