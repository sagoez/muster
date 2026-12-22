use strum::Display;

/// The words `muster ledger` prints around what it lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display)]
pub(crate) enum LedgerWords {
    /// Printed when the ledger holds no entry.
    #[strum(serialize = "no ledger entries; agents write them with ledger_note")]
    NoEntries,
    /// Under a page more entries follow, before the options that read on.
    #[strum(serialize = "more follow; read on with `muster ledger")]
    MoreFollow,
    /// The option naming the thread a listing is for.
    #[strum(serialize = "--todo")]
    TodoOption,
    /// The option naming the agent a listing is for.
    #[strum(serialize = "--agent")]
    AgentOption,
    /// The option naming the kind a listing is for.
    #[strum(serialize = "--kind")]
    KindOption,
    /// The option naming how many entries a page lists.
    #[strum(serialize = "--limit")]
    LimitOption,
    /// The option naming where a listing reads on from.
    #[strum(serialize = "--cursor")]
    CursorOption,
    /// Refuses an agent name no agent could have.
    #[strum(serialize = "not an agent name:")]
    NotAnAgent,
    /// Refuses a kind no entry has.
    #[strum(serialize = "not a ledger kind:")]
    NotAKind,
}
