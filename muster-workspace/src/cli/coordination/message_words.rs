use strum::Display;

/// The words `muster message` prints around what it lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display)]
pub(crate) enum MessageWords {
    /// Leads the line saying how far a send got, before its reach.
    #[strum(serialize = "reached:")]
    Reached,
    /// Joins a reach to the reason the user was told instead of the agent.
    #[strum(serialize = "because")]
    Because,
    /// Printed when no message is kept.
    #[strum(
        serialize = "no messages; agents send them with message_send, or run `muster message send <agent> <text>`"
    )]
    NoMessages,
    /// Printed when no agent was seen lately.
    #[strum(serialize = "no agent seen lately")]
    NoAgents,
    /// Under a page more messages follow, before the options that read on.
    #[strum(serialize = "more follow; read on with `muster message")]
    MoreFollow,
    /// The option naming the recipient a listing is for.
    #[strum(serialize = "--to")]
    ToOption,
    /// The option naming how many messages a page lists.
    #[strum(serialize = "--limit")]
    LimitOption,
    /// The option naming where a listing reads on from.
    #[strum(serialize = "--cursor")]
    CursorOption,
    /// Between a message's sender and its recipient.
    #[strum(serialize = "->")]
    To,
    /// Credits a message sent through the CLI.
    #[strum(serialize = "muster CLI")]
    ViaCli,
    /// Reports a send.
    #[strum(serialize = "sent to")]
    SentTo,
    /// Marks an agent whose copy of a broadcast was refused.
    #[strum(serialize = "not sent")]
    NotSent,
    /// Printed when a broadcast found no agent to reach.
    #[strum(serialize = "no agent seen lately in this project")]
    NoAgentsHere,
    /// Said when agents past the most a broadcast reaches were left out,
    /// before that most.
    #[strum(serialize = "more agents were seen here; a broadcast reaches the newest")]
    LeftOut,
    /// Refuses a broadcast outside every project.
    #[strum(serialize = "a broadcast is for one project's agents; name it with --project")]
    NeedsProject,
    /// Warns that a recipient was never seen.
    #[strum(serialize = "no agent by that name was ever seen; check `muster message agents`")]
    NeverSeen,
    /// The long help's account of reach and retention, before the days.
    #[strum(
        serialize = "Messages reach agents of any project on this machine, which their hooks show \
            them, so only `broadcast` takes --project. They are kept for"
    )]
    Reach,
    /// After the days a message is kept.
    #[strum(serialize = "days.")]
    Days,
    /// Refuses a listing's options given with a subcommand they do not
    /// narrow.
    #[strum(
        serialize = "--to, --limit and --cursor narrow `muster message`'s listing; give them \
            without a subcommand"
    )]
    ListingOnly,
    /// Refuses the global --project, which mail has no use for.
    #[strum(
        serialize = "mail reaches agents of every project on this machine, so only `muster \
            message broadcast` takes --project"
    )]
    MachineWide,
}
