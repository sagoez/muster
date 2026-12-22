use muster_domain::{
    coordination::{LEDGER_DETAIL_MAX_BYTES, LedgerKind},
    text::{ListForm, ValueList},
};
use strum::Display;

/// The words a refused ledger argument is told in: the form it must take,
/// and what was found instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display)]
pub(crate) enum LedgerForm {
    /// What a blank detail is found as.
    #[strum(serialize = "a blank entry")]
    Blank,
    /// The form a detail is written in, before its most bytes.
    #[strum(serialize = "a non-blank entry of at most")]
    Detail,
    /// The unit a detail's size is counted in.
    #[strum(serialize = "bytes")]
    Bytes,
    /// The form a kind is written in, before its choices.
    #[strum(serialize = "one of")]
    Kind,
    /// The form an agent's name is written in.
    #[strum(serialize = "an agent's name, as message_agents lists it")]
    Agent,
}

impl LedgerForm {
    /// `count` bytes, as a detail's size is told.
    pub(crate) fn bytes(count: usize) -> String {
        format!("{count} {}", Self::Bytes)
    }

    /// The form a detail must take, naming its most bytes.
    pub(crate) fn detail_form() -> String {
        format!("{} {}", Self::Detail, Self::bytes(LEDGER_DETAIL_MAX_BYTES))
    }

    /// The form a kind must take, naming every kind.
    pub(crate) fn kind_form() -> String {
        format!(
            "{} {}",
            Self::Kind,
            ValueList::of::<LedgerKind>().written(ListForm::Commas)
        )
    }
}
