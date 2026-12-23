use std::{io, process};

use serde::Serialize;

use super::{json_text::JsonText, or_end::OrEnd, output::Output, presenter::Presenter};
use crate::cli::{command_line::cli_exit::CliExit, failure::error::CliError};

/// The form a command answers in, its failures included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerForm {
    /// One JSON value on stdout, as `--json` asks.
    Json,
    /// Lines a person reads.
    Lines,
}

impl AnswerForm {
    /// The form of a command asked for JSON when `json` is set.
    pub fn of(json: bool) -> Self {
        if json { Self::Json } else { Self::Lines }
    }

    /// Prints `value` as JSON, or through `human`.
    pub fn print<T: Serialize>(self, value: &T, human: impl FnOnce(&T)) {
        match self {
            Self::Lines => human(value),
            Self::Json => match JsonText::of(value) {
                Ok(text) => Output::Line(text.as_ref()).emit(),
                Err(error) => self.fail(&error),
            },
        }
    }

    /// Prints `value` as [`Self::print`] does and, when the command `failed`,
    /// ends it with a failed action's code. Every command that can fail ends
    /// here: the code is set before anything is written, so a reader that
    /// went away or a full stream cannot turn the failure into success.
    pub fn finish<T: Serialize>(self, failed: bool, value: &T, human: impl FnOnce(&T)) {
        if failed {
            CliExit::ActionFailed.set();
        }
        self.print(value, human);
        if failed {
            process::exit(CliExit::ActionFailed.code());
        }
    }

    /// Reports `error` as JSON on stdout, or in the CLI's voice on stderr,
    /// and exits with the code its kind documents.
    pub fn fail(self, error: &CliError) -> ! {
        self.fail_in(Presenter::Plain, error)
    }

    /// Reports `error` as JSON on stdout, or through `presenter`, which
    /// closes a frame it opened, and exits with the code its kind documents,
    /// set before anything is written.
    pub fn fail_in(self, presenter: Presenter, error: &CliError) -> ! {
        if let CliError::Output(source) = error
            && source.kind() == io::ErrorKind::BrokenPipe
        {
            process::exit(CliExit::current_code());
        }
        let code = CliExit::from(error.kind());
        code.set();
        match self {
            Self::Json => Output::Line(JsonText::of_failure(error).as_ref()).emit(),
            Self::Lines => presenter.fail(error).or_end(),
        }
        process::exit(code.code());
    }
}
