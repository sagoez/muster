use std::fmt::Display;

use muster_domain::{
    coordination::AgentProcess,
    value::{Pid, StartToken},
};
use strum::{AsRefStr, Display};

/// The pieces a marker file's name and its one line are built from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, AsRefStr, Display)]
pub enum MarkerText {
    /// Between the pid and the start token in a marker file's name.
    #[strum(serialize = "-")]
    NameSeparator,
    /// What ends a marker file's name, after the agent's pid and start token.
    #[strum(serialize = ".agent")]
    Suffix,
    /// Ends a marker's one line.
    #[strum(serialize = "\n")]
    LineEnd,
}

impl MarkerText {
    /// The marker file name of `agent`: `<pid>-<start>.agent`.
    pub fn file_name(agent: &AgentProcess) -> String {
        format!(
            "{}{}{}{}",
            agent.pid(),
            Self::NameSeparator,
            agent.start(),
            Self::Suffix
        )
    }

    /// The agent a marker file named `name` is for, none unless the name is
    /// exactly [`Self::file_name`] of it, so a write's temporary file or a
    /// name padded with zeros is passed by.
    pub fn file_agent(name: &str) -> Option<AgentProcess> {
        let (pid, start) = name
            .strip_suffix(Self::Suffix.as_ref())?
            .split_once(Self::NameSeparator.as_ref())?;
        let agent = AgentProcess::builder()
            .pid(Pid::try_new(pid.parse().ok()?).ok()?)
            .start(StartToken::try_new(start.parse().ok()?).ok()?)
            .build();
        (Self::file_name(&agent) == name).then_some(agent)
    }

    /// `text` as a marker's one line.
    pub fn line(text: impl Display) -> String {
        format!("{text}{}", Self::LineEnd)
    }

    /// What the marker line `line` holds; none when it is not one line.
    pub fn line_text(line: &str) -> Option<&str> {
        line.strip_suffix(Self::LineEnd.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file name and a line read back as written; a name of another shape
    /// or not written as muster writes it names no agent, so none is found
    /// that prune cannot remove.
    #[test]
    fn names_and_lines_read_back() {
        let agent = AgentProcess::builder()
            .pid(Pid::try_new(42).unwrap())
            .start(StartToken::try_new(7).unwrap())
            .build();
        let name = MarkerText::file_name(&agent);

        assert_eq!(name, "42-7.agent");
        assert_eq!(MarkerText::file_agent(&name), Some(agent));
        assert_eq!(MarkerText::line_text(&MarkerText::line("a")), Some("a"));
        for other in [
            "42.agent",
            "42-7.tmp",
            "42-7.agent.tmp",
            "1-7.agent",
            "042-7.agent",
            "+42-7.agent",
            ".lock",
        ] {
            assert_eq!(MarkerText::file_agent(other), None, "{other}");
        }
    }
}
