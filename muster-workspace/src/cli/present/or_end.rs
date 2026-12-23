use std::{io, process};

use crate::cli::{
    command_line::cli_exit::CliExit, failure::error::CliError, rows::problem::Problem,
};

/// A write to the person, which ends the command when it failed.
pub trait OrEnd {
    /// Ends the command when the write failed: quietly with the code already
    /// set when the reader closed the pipe, with a failure otherwise.
    fn or_end(self);
}

impl OrEnd for io::Result<()> {
    fn or_end(self) {
        let Err(error) = self else {
            return;
        };
        if error.kind() == io::ErrorKind::BrokenPipe {
            process::exit(CliExit::current_code());
        }
        Problem::of(&CliError::Output(error)).print();
        let set = CliExit::current_code();
        process::exit(if set == CliExit::Success.code() {
            CliExit::ActionFailed.code()
        } else {
            set
        });
    }
}
