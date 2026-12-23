use std::io;

use getset::Getters;
use serde::Serialize;
use serde_json::Value;
use typed_builder::TypedBuilder;

#[cfg(test)]
use crate::cli::rows::report::{Report, plain};
use crate::cli::{failure::error::CliError, rows::row::Row};

/// What a coordination command answers: the rows a person reads, and the
/// value `--json` prints in their place.
#[derive(Clone, Debug, Getters, TypedBuilder)]
#[getset(get = "pub")]
pub struct Answer {
    /// The lines shown without `--json`.
    rows: Vec<Row>,
    /// The JSON shown with it.
    json: Value,
    /// Whether part of the command failed, so it ends with a failed action's
    /// code after printing.
    failed: bool,
}

impl Answer {
    /// `rows` for a person, `view` for `--json`.
    ///
    /// # Errors
    /// Returns [`CliError::Output`] when `view` cannot be rendered as JSON.
    pub fn of(rows: Vec<Row>, view: &impl Serialize) -> Result<Self, CliError> {
        let json = serde_json::to_value(view)
            .map_err(|error| CliError::Output(io::Error::other(error)))?;
        Ok(Self {
            rows,
            json,
            failed: false,
        })
    }

    /// This answer, ended with a failed action's code once printed.
    #[must_use]
    pub fn failing(mut self) -> Self {
        self.failed = true;
        self
    }

    /// The rows as the plain layout prints them; what the tests compare.
    #[cfg(test)]
    pub fn shown(&self) -> String {
        plain(&Report::new("", self.rows.clone()))
    }
}
