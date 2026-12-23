//! Reading the command line, and how one that does not parse ends.

use std::{env, process::exit};

use clap::error::{Error as ParseError, ErrorKind};
use clap_complete::CompleteEnv;

use crate::cli::{
    command_line::{
        args::{Args, completing_command, parse_from},
        cli_exit::CliExit,
        cli_ports::CliPorts,
    },
    failure::error::CliError,
    present::{json_text::JsonText, output::Output},
};

/// The flag that asks a command for JSON output.
const JSON_FLAG: &str = "--json";

impl Args {
    /// The command line, parsed. A shell's completion hook is answered here from
    /// `ports` and the process exits; a command line that does not parse exits
    /// as a usage error, and one holding a value its argument refuses as an
    /// invalid value, in JSON when `--json` was asked for.
    pub fn from_command_line(ports: &'static dyn CliPorts) -> Self {
        CompleteEnv::with_factory(move || completing_command(ports)).complete();
        match parse_from(env::args_os().collect()) {
            Ok(args) => args,
            Err(error) if !error.use_stderr() => error.exit(),
            Err(error) => {
                let failure = CliError::from(&error);
                if Self::json_requested() {
                    Output::Line(JsonText::of_failure(&failure).as_ref()).emit();
                } else {
                    // Best effort: the exit code still reports the failure.
                    let _ = error.print();
                }
                exit(CliExit::from(failure.kind()).code())
            },
        }
    }

    /// Whether the command line asks for JSON output, read before it is parsed
    /// so a usage error can be answered in JSON too.
    fn json_requested() -> bool {
        env::args_os().any(|arg| arg == JSON_FLAG)
    }
}

impl From<&ParseError> for CliError {
    /// The failure a parse `error` reports: an invalid value when an argument
    /// refused the value given, else a usage error.
    fn from(error: &ParseError) -> Self {
        let message = error.render().to_string();
        match error.kind() {
            ErrorKind::InvalidValue | ErrorKind::ValueValidation => Self::InvalidArgument(message),
            _ => Self::Usage(message),
        }
    }
}
