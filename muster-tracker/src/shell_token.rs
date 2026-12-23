use std::{process::Command, time::Duration};

use muster_domain::{
    coordination::{TRACKER_TOKEN_MAX_CHARS, TokenCommand, TrackerToken},
    port::TokenSource,
};
use muster_os::bounded_child::ChildBounds;

/// The shell a token command runs in.
const SHELL: &str = "sh";
/// Makes the shell run the command it is given.
const RUN_COMMAND: &str = "-c";
/// How long a token command may run, enough for a password manager that asks
/// the user first.
const TOKEN_TIMEOUT: Duration = Duration::from_secs(60);
/// The most bytes read of what it prints: a token and the blanks around it.
const TOKEN_MAX_BYTES: u64 = 2 * TRACKER_TOKEN_MAX_CHARS as u64;

/// Runs a token command through the shell, with no input.
#[derive(Clone, Copy, Debug, Default)]
pub struct ShellToken;

impl TokenSource for ShellToken {
    fn token(&self, command: &TokenCommand) -> Option<TrackerToken> {
        let (status, stdout, _) = ChildBounds::builder()
            .timeout(TOKEN_TIMEOUT)
            .max_bytes(TOKEN_MAX_BYTES)
            .build()
            .run(Command::new(SHELL).args([RUN_COMMAND, command.as_ref()]))
            .ok()?
            .into_parts();
        status
            .success()
            .then_some(stdout.ok()?)
            .and_then(|printed| TrackerToken::try_new(printed).ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The token `command` prints.
    fn token(command: &str) -> Option<String> {
        ShellToken
            .token(&TokenCommand::try_new(command).unwrap())
            .map(|token| token.as_ref().to_string())
    }

    /// A printed token is trimmed; a failure, silence or text no token could
    /// be gives none.
    #[test]
    fn only_a_command_that_prints_a_token_gives_one() {
        assert_eq!(token("echo abc"), Some("abc".to_string()));
        assert_eq!(token("echo abc; exit 1"), None);
        assert_eq!(token("true"), None);
        assert_eq!(token("echo not a token"), None);
    }
}
