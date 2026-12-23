use strum::EnumString;

/// The type Linear gives an error in `extensions.type`, as its own SDK names
/// each one muster acts on; any other is a refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumString)]
pub(super) enum LinearErrorType {
    /// The token was not accepted.
    #[strum(serialize = "authentication error")]
    Authentication,
    /// Too many requests were made.
    #[strum(serialize = "ratelimited")]
    RateLimited,
    /// Linear failed on its own side.
    #[strum(serialize = "internal error")]
    Internal,
    /// Linear could not reach something it needed.
    #[strum(serialize = "network error")]
    Network,
    /// Linear waited too long on another write.
    #[strum(serialize = "lock timeout")]
    LockTimeout,
}
