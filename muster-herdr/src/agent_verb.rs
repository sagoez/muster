//! The `herdr agent` subcommands muster calls.

use std::ffi::OsString;

use strum::AsRefStr;

/// herdr's command group for the agents in panes.
const AGENT_GROUP: &str = "agent";

/// A `herdr agent` subcommand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, AsRefStr)]
#[strum(serialize_all = "kebab-case")]
pub(crate) enum AgentVerb {
    /// Submits a prompt to the agent in a pane, as one ordered paste and
    /// Enter, refused while the agent is blocked.
    Prompt,
}

impl AgentVerb {
    /// The arguments of this call: `agent <verb>`, then `rest`.
    pub(crate) fn args(self, rest: &[&str]) -> Vec<OsString> {
        [AGENT_GROUP, self.as_ref()]
            .iter()
            .chain(rest)
            .map(OsString::from)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A verb names its group and its subcommand in kebab case.
    #[test]
    fn a_verb_names_its_group_and_subcommand() {
        assert_eq!(
            AgentVerb::Prompt.args(&["w1:p1", "hi"]),
            ["agent", "prompt", "w1:p1", "hi"].map(OsString::from)
        );
    }
}
