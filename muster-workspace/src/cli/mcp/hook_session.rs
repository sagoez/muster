use getset::Getters;
use serde::Deserialize;
use serde_json::Value;
use typed_builder::TypedBuilder;

/// The `session_id` every hook of an agent is handed, which names it. Kept
/// as any JSON value, so one that is no string only leaves the agent
/// unnamed and never fails the hook's whole input.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Getters, TypedBuilder)]
#[serde(transparent)]
pub struct HookSession {
    /// The value as the hook was handed it. Read through [`Self::id`].
    #[getset(skip)]
    value: Value,
}

impl HookSession {
    /// The session id, none when it is no string.
    pub fn id(&self) -> Option<&str> {
        self.value.as_str()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The session `raw`, a JSON value, holds.
    fn read(raw: &str) -> HookSession {
        serde_json::from_str(raw).unwrap()
    }

    /// A string reads as the id; any other JSON value as none.
    #[test]
    fn only_a_string_is_an_id() {
        assert_eq!(read(r#""abc""#).id(), Some("abc"));
        assert_eq!(read("12345").id(), None);
        assert_eq!(read("null").id(), None);
    }
}
