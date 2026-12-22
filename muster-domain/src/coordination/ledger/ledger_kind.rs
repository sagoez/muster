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
