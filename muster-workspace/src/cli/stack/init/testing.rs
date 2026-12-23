use muster_domain::value::{CommandLine, ProcessName};

use crate::detect::{Candidate, DetectSource};

/// A candidate `name` running `command` from `source`.
pub fn candidate(name: &str, command: &str, source: DetectSource, suggested: bool) -> Candidate {
    Candidate::builder()
        .name(ProcessName::try_new(name).unwrap())
        .command(CommandLine::try_new(command).unwrap())
        .source(source)
        .suggested(suggested)
        .build()
}
