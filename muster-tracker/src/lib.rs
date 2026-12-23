//! The issue tracker port over each tracker's public API, and the shell that
//! prints a tracker's token. Every call is bounded in time and in what it
//! reads, and no failure carries a token.

mod linear;
mod shell_token;

pub use linear::Linear;
pub use shell_token::ShellToken;
