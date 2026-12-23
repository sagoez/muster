use std::fmt::{Debug, Formatter, Result as FmtResult};

use nutype::nutype;

/// Most characters a token command holds.
pub const TOKEN_COMMAND_MAX_CHARS: usize = 1_000;
/// What a token command's debug form shows in its place.
const REDACTED: &str = "TokenCommand([REDACTED])";

/// The shell command that prints a tracker's token. The token itself is
/// never stored; the command is kept out of debug output in case one was
/// written into it.
#[nutype(
    sanitize(trim),
    validate(not_empty, len_char_max = TOKEN_COMMAND_MAX_CHARS),
    derive(Clone, PartialEq, Eq, AsRef)
)]
pub struct TokenCommand(String);

impl Debug for TokenCommand {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        formatter.write_str(REDACTED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A token written into the command never reaches debug output.
    #[test]
    fn debug_output_hides_the_command() {
        let command = TokenCommand::try_new("echo secret").unwrap();
        assert_eq!(format!("{command:?}"), REDACTED);
    }
}
