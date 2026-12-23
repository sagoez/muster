use strum::Display;

/// The words `muster tracker` and the links of `muster todo` print.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display)]
pub(crate) enum TrackerWords {
    /// Shown for a project with no tracker.
    #[strum(
        serialize = "the ledger stays on this machine; `muster tracker connect` sends it to a \
                         tracker"
    )]
    NotConnected,
    /// Shown for a connected project with no linked todo.
    #[strum(serialize = "no todo is linked; `muster todo link <id> <issue>` links one")]
    NoLinks,
    /// Under a paused tracker, before nothing else.
    #[strum(serialize = "`muster tracker resume` sends again once it is fixed")]
    ResumeHint,
    /// Answers a disconnect.
    #[strum(serialize = "disconnected; the ledger stays on this machine")]
    Disconnected,
    /// Answers a disconnect with no tracker.
    #[strum(serialize = "no tracker to disconnect")]
    NothingToDisconnect,
    /// Answers a resume.
    #[strum(serialize = "sending again")]
    Resumed,
    /// Answers a resume of a project that was not paused.
    #[strum(serialize = "the tracker is not paused")]
    NotPaused,
    /// Refuses a site out of form.
    #[strum(serialize = "not a Jira Cloud site, such as acme.atlassian.net:")]
    NotASite,
    /// Refuses a team key out of form.
    #[strum(serialize = "not a team key, such as ENG:")]
    NotATeam,
    /// Refuses an issue key out of form.
    #[strum(serialize = "not an issue key, such as ENG-123:")]
    NotAnIssue,
    /// Refuses a token command that is blank or too long. It never echoes
    /// the command, which may hold a token.
    #[strum(serialize = "the token command must hold 1 to")]
    NotACommand,
    /// Closes that refusal.
    #[strum(serialize = "characters")]
    Characters,
    /// How many entries were sent.
    #[strum(serialize = "sent")]
    Sent,
    /// How many wait.
    #[strum(serialize = "waiting")]
    Waiting,
    /// How many were refused.
    #[strum(serialize = "refused")]
    Refused,
    /// The word of a tracker that sends.
    #[strum(serialize = "connected")]
    Connected,
    /// The word of a paused one.
    #[strum(serialize = "paused")]
    Paused,
}
