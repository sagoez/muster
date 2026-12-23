//! Reading a shell command line for the git and gh commands that change or
//! publish a checkout.

pub(crate) mod git_command;
pub(crate) mod pr_command;
mod read_only_flag;
mod script;
pub(crate) mod shell_scan;
