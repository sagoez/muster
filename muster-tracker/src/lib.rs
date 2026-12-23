//! The issue tracker port over each tracker's public API, and the shell that
//! prints a tracker's token. Every call is bounded in time and in what it
//! reads, and no failure carries a token.

mod described_issue;
#[cfg(test)]
mod fake_server;
mod http;
mod jira;
mod linear;
mod public_trackers;
mod shell_token;

pub use public_trackers::PublicTrackers;
pub use shell_token::ShellToken;
