use nutype::nutype;

use crate::value::printable;

/// Most characters an issue's address holds.
const ISSUE_URL_MAX_CHARS: usize = 2_048;
/// What an address people may open starts with.
const HTTPS: &str = "https://";

/// Where people open an issue: an HTTPS address with no blank and no
/// character that could steer a terminal or read as something it is not.
#[nutype(
    validate(len_char_max = ISSUE_URL_MAX_CHARS, predicate = is_plain_https),
    derive(Debug, Clone, PartialEq, Eq, AsRef, Display)
)]
pub struct IssueUrl(String);

/// Whether `url` is an HTTPS address of printable characters alone.
fn is_plain_https(url: &str) -> bool {
    url.strip_prefix(HTTPS).is_some_and(|rest| !rest.is_empty())
        && !url.contains(char::is_whitespace)
        && printable(url) == url
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a plain HTTPS address of a bounded length passes.
    #[test]
    fn an_address_is_plain_https() {
        assert!(IssueUrl::try_new("https://linear.app/x/issue/ENG-1/caf\u{e9}").is_ok());
        let long = format!("{HTTPS}{}", "a".repeat(ISSUE_URL_MAX_CHARS));
        for refused in [
            "",
            HTTPS,
            "http://linear.app/x",
            "javascript:x",
            "https://a b",
            "https://a\nb",
            "https://a\u{202e}b",
            long.as_str(),
        ] {
            assert!(IssueUrl::try_new(refused).is_err(), "{refused:?}");
        }
    }
}
