use getset::{CopyGetters, Getters};
use muster_domain::{
    config::OverCap,
    value::{CommandLine, ProcessName},
};
use serde::Serialize;
use typed_builder::TypedBuilder;

use super::detect_source::DetectSource;

/// A process `muster init` offers to add, read from a file in the folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Getters, CopyGetters, TypedBuilder)]
pub struct Candidate {
    /// The name it would be added under.
    #[getset(get = "pub")]
    name: ProcessName,
    /// The command it would run.
    #[getset(get = "pub")]
    command: CommandLine,
    /// The file it was found in.
    #[getset(get_copy = "pub")]
    source: DetectSource,
    /// Whether it looks like a dev process worth starting, so it is chosen
    /// unless the person says otherwise.
    #[getset(get_copy = "pub")]
    suggested: bool,
}

impl Candidate {
    /// What `source` offers as `name` running `command`, suggested, or none
    /// when either is not usable as a new process name or command.
    pub fn offered(source: DetectSource, name: &str, command: &str) -> Option<Self> {
        Some(
            Self::builder()
                .name(Self::new_name(name)?)
                .command(CommandLine::try_new(command).ok()?)
                .source(source)
                .suggested(true)
                .build(),
        )
    }

    /// `raw` as the name of a new process, or none when it is not one or runs
    /// past the name cap a write would refuse.
    pub fn new_name(raw: &str) -> Option<ProcessName> {
        ProcessName::try_new(raw)
            .ok()
            .filter(|name| OverCap::of_name(name).is_none())
    }

    /// The candidate renamed `name`, after a collision with another source.
    pub fn with_name(mut self, name: ProcessName) -> Self {
        self.name = name;
        self
    }

    /// The candidate, suggested or not.
    pub fn with_suggested(mut self, suggested: bool) -> Self {
        self.suggested = suggested;
        self
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::value::PROCESS_NAME_MAX_CHARS;

    use super::*;

    /// A script named past the name cap is never offered, since adding it
    /// would be refused; one at the cap is.
    #[test]
    fn a_name_past_the_cap_is_never_a_candidate() {
        let named = |chars: usize| {
            Candidate::offered(DetectSource::PackageJson, &"n".repeat(chars), "true")
        };

        assert!(named(PROCESS_NAME_MAX_CHARS).is_some());
        assert!(named(PROCESS_NAME_MAX_CHARS + 1).is_none());
    }
}
