//! `cli::run`: every command, routed from its parsed arguments onto the
//! ports the composition root wired. Each command finds its project through
//! [`Invocation`](super::Invocation), so there is one resolution rule for
//! all of them.

mod agent;
mod control;
mod ending;
mod logs;
mod machine_wide;
pub(super) mod parsing;
mod projects;
mod route;
mod session;
mod settings;
mod stack;
mod status;
mod transfer;
mod view;

pub use parsing::parse_args;
pub use route::run;
