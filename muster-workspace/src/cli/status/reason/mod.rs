//! Why a process failed, as one line that fits its terminal.

mod failure_reason;
mod line_fit;
mod reason_reader;
mod run_output;

pub(crate) use failure_reason::*;
pub(crate) use line_fit::*;
pub(crate) use reason_reader::*;
