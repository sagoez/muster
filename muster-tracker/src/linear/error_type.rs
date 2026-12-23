use strum::EnumString;

/// The type Linear gives an error in `extensions.type`, as its own SDK names
/// each one muster acts on. Any other says nothing of whether the request
/// would fail again, so it is tried again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumString)]
pub(super) enum LinearErrorType {
    /// The token was not accepted.
    #[strum(serialize = "authentication error")]
    Authentication,
    /// Too many requests were made.
    #[strum(serialize = "ratelimited")]
    RateLimited,
    /// The token may not do this.
    #[strum(serialize = "forbidden")]
    Forbidden,
    /// The workspace's plan does not include this.
    #[strum(serialize = "feature not accessible")]
    FeatureNotAccessible,
    /// The workspace used up what its plan allows.
    #[strum(serialize = "usage limit exceeded")]
    UsageLimitExceeded,
    /// What was sent does not do, or names nothing there is.
    #[strum(serialize = "invalid input")]
    InvalidInput,
    /// The request does not do for a reason meant for people.
    #[strum(serialize = "user error")]
    UserError,
    /// The query itself does not do.
    #[strum(serialize = "graphql error")]
    GraphQl,
}
