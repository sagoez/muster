use strum::Display;

/// Why an agent's session started, as its SessionStart hook input says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Display)]
#[strum(serialize_all = "kebab-case")]
pub enum StartSource {
    /// A new agent process.
    Startup,
    /// A session resumed.
    Resume,
    /// A `/clear` inside a running agent.
    Clear,
    /// A compaction inside a running agent.
    Compact,
}
