use nutype::nutype;

use crate::coordination::{TEAM_KEY_MAX_CHARS, TeamKey};

/// What parts an issue key's team from its number.
const KEY_SEPARATOR: char = '-';
/// Most digits an issue's number holds.
const NUMBER_MAX_DIGITS: usize = 10;
/// Most characters an issue key holds: its team, the separator, its number.
pub const ISSUE_KEY_MAX_CHARS: usize = TEAM_KEY_MAX_CHARS + 1 + NUMBER_MAX_DIGITS;

/// The key people know an issue by, such as `ENG-123`, in upper case. It
/// changes when the issue moves to another team.
#[nutype(
    sanitize(trim, uppercase),
    validate(len_char_max = ISSUE_KEY_MAX_CHARS, predicate = is_issue_key),
    derive(Debug, Clone, PartialEq, Eq, Hash, AsRef, Display)
)]
pub struct IssueKey(String);

/// Whether `key` is a team key, the separator and a number.
fn is_issue_key(key: &str) -> bool {
    key.split_once(KEY_SEPARATOR).is_some_and(|(team, number)| {
        TeamKey::try_new(team).is_ok()
            && !number.is_empty()
            && number.len() <= NUMBER_MAX_DIGITS
            && number.chars().all(|digit| digit.is_ascii_digit())
    })
}

impl IssueKey {
    /// Whether the key says the issue is one of `team`'s.
    pub fn belongs_to(&self, team: &TeamKey) -> bool {
        self.as_ref()
            .split_once(KEY_SEPARATOR)
            .is_some_and(|(prefix, _)| prefix == team.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key reads in any case, and nothing else passes for one.
    #[test]
    fn a_key_is_a_team_and_a_number() {
        assert_eq!(IssueKey::try_new(" eng-123 ").unwrap().as_ref(), "ENG-123");
        for refused in [
            "",
            "ENG",
            "ENG-",
            "-123",
            "ENG-1a",
            "ENG-1-2",
            "ENG/1",
            "ENG-12345678901",
        ] {
            assert!(IssueKey::try_new(refused).is_err(), "{refused}");
        }
    }

    /// A team that only starts like the issue's is not its team.
    #[test]
    fn an_issue_belongs_to_its_whole_team_key() {
        let issue = IssueKey::try_new("ENG-1").unwrap();
        assert!(issue.belongs_to(&TeamKey::try_new("eng").unwrap()));
        assert!(!issue.belongs_to(&TeamKey::try_new("EN").unwrap()));
        assert!(!issue.belongs_to(&TeamKey::try_new("ENGX").unwrap()));
    }
}
