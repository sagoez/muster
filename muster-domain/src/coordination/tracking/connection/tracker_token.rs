use std::fmt::{Debug, Formatter, Result as FmtResult};

use nutype::nutype;

/// Most characters a token holds, well past any a tracker issues.
pub const TRACKER_TOKEN_MAX_CHARS: usize = 4_096;
/// What a token's debug form shows in its place.
const REDACTED: &str = "TrackerToken([REDACTED])";

/// A tracker's token, held in memory only: visible ASCII with no space, so
/// it can stand in a request header.
#[nutype(
    sanitize(trim),
    validate(not_empty, len_char_max = TRACKER_TOKEN_MAX_CHARS, predicate = is_visible_ascii),
    derive(Clone, PartialEq, Eq, AsRef)
)]
pub struct TrackerToken(String);

/// Whether `token` is visible ASCII with no space.
fn is_visible_ascii(token: &str) -> bool {
    token.chars().all(|char| char.is_ascii_graphic())
}

impl Debug for TrackerToken {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        formatter.write_str(REDACTED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A token never reaches debug output, and one that would break out of
    /// a header is refused.
    #[test]
    fn a_token_is_hidden_and_fits_a_header() {
        let token = TrackerToken::try_new("secret\n").unwrap();
        assert_eq!(format!("{token:?}"), REDACTED);
        assert!(TrackerToken::try_new("a\r\nHost: b").is_err());
    }
}
