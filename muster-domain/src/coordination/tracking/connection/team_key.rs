use nutype::nutype;

/// Most characters a team key holds, well past any a tracker gives.
pub const TEAM_KEY_MAX_CHARS: usize = 32;

/// The key a tracker prefixes a team's issues with, `ENG` in `ENG-123`:
/// ASCII letters and digits, starting with a letter, in upper case.
#[nutype(
    sanitize(trim, uppercase),
    validate(not_empty, len_char_max = TEAM_KEY_MAX_CHARS, predicate = is_team_key),
    derive(Debug, Clone, PartialEq, Eq, Hash, AsRef, Display)
)]
pub struct TeamKey(String);

/// Whether `key` is ASCII letters and digits starting with a letter.
fn is_team_key(key: &str) -> bool {
    key.starts_with(|first: char| first.is_ascii_alphabetic())
        && key.chars().all(|char| char.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key reads in any case; one that could not prefix an issue does not.
    #[test]
    fn a_key_is_letters_and_digits_in_upper_case() {
        assert_eq!(TeamKey::try_new(" eng2 ").unwrap().as_ref(), "ENG2");
        for refused in ["", "2ENG", "EN-G", "EN G", "ÉNG"] {
            assert!(TeamKey::try_new(refused).is_err(), "{refused}");
        }
    }
}
