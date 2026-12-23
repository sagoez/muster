use getset::{CopyGetters, Getters};
use muster_domain::process::PatternKind;
use muster_protocol::holder::{
    ByteLimit, LineFilter, LineLimit, LineMatcher, LogQuery, MAX_LOG_BYTES, MAX_LOG_LINES,
};
use schemars::JsonSchema;
use serde::Deserialize;
use typed_builder::TypedBuilder;

use crate::{result::tool_error::ToolError, runtime::arg_field::ArgField};

/// What `regex` needs beside it.
const REGEX_NEEDS_GREP: &str = "regex only together with grep";
/// What `grep` cannot be combined with.
const GREP_OR_ERRORS: &str = "grep or errors_only, not both";
/// The form a line or byte limit is written in, followed by its maximum.
const LIMIT_FORM: &str = "a number from 1 to ";

/// Which part of a process's log `process_logs` returns.
#[derive(Debug, Deserialize, JsonSchema, Getters, CopyGetters, TypedBuilder)]
#[serde(deny_unknown_fields)]
pub struct ProcessLogsArg {
    /// The process's name, as stack_status shows it.
    #[getset(get = "pub")]
    name: String,
    /// A registered project's name or a folder; defaults to the project
    /// containing the server's working directory.
    #[builder(default)]
    #[getset(get = "pub")]
    project: Option<String>,
    /// Most lines returned, default <default-log-lines>, at most <max-log-lines>.
    #[builder(default)]
    #[getset(get_copy = "pub")]
    lines: Option<usize>,
    /// A cursor from an earlier result; only output after it is returned.
    #[builder(default)]
    #[getset(get = "pub")]
    since: Option<String>,
    /// Keep only lines containing this text; a regex with regex=true.
    #[builder(default)]
    #[getset(get = "pub")]
    grep: Option<String>,
    /// Read grep as a regex.
    #[builder(default)]
    #[getset(get_copy = "pub")]
    regex: Option<bool>,
    /// Keep only error lines, each with its stack trace.
    #[builder(default)]
    #[getset(get_copy = "pub")]
    errors_only: Option<bool>,
    /// Most bytes returned, default <default-log-bytes>, at most <max-log-bytes>.
    #[builder(default)]
    #[getset(get_copy = "pub")]
    max_bytes: Option<usize>,
}

impl ProcessLogsArg {
    /// The log read this call asks for.
    ///
    /// # Errors
    /// Returns the caller's mistake for a malformed cursor, a limit out of
    /// range, or a filter out of form.
    pub fn query(&self) -> Result<LogQuery, ToolError> {
        let lines = self
            .lines()
            .map(|lines| {
                LineLimit::try_new(lines).map_err(|_| {
                    ArgField::Lines
                        .invalid(&format!("{LIMIT_FORM}{MAX_LOG_LINES}"), &lines.to_string())
                })
            })
            .transpose()?
            .unwrap_or_default();
        let max_bytes = self
            .max_bytes()
            .map(|bytes| {
                ByteLimit::try_new(bytes).map_err(|_| {
                    ArgField::MaxBytes
                        .invalid(&format!("{LIMIT_FORM}{MAX_LOG_BYTES}"), &bytes.to_string())
                })
            })
            .transpose()?
            .unwrap_or_default();
        Ok(LogQuery::builder()
            .since(ArgField::Since.output_cursor(self.since().as_deref())?)
            .lines(lines)
            .filter(self.filter()?)
            .max_bytes(max_bytes)
            .build())
    }

    /// The lines this call keeps.
    ///
    /// # Errors
    /// Returns the caller's mistake for a regex without grep, grep together
    /// with errors_only, or a pattern out of form.
    pub fn filter(&self) -> Result<LineFilter, ToolError> {
        let regex = self.regex().unwrap_or(false);
        let errors_only = self.errors_only().unwrap_or(false);
        match self.grep() {
            Some(grep) if errors_only => Err(ArgField::Grep.invalid(GREP_OR_ERRORS, grep)),
            Some(grep) => LineMatcher::of_text(grep, PatternKind::of_regex(regex))
                .map(LineFilter::Grep)
                .map_err(|source| ToolError::InvalidPattern {
                    field: ArgField::Grep,
                    source,
                }),
            None if regex => Err(ArgField::Regex.invalid(REGEX_NEEDS_GREP, "true")),
            None if errors_only => Ok(LineFilter::ErrorsOnly),
            None => Ok(LineFilter::All),
        }
    }
}
