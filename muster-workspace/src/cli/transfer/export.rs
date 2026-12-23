//! `muster export`: a project's processes written to a stack file.

use std::{fs, io};

use muster_domain::config::ConfigError;
use typed_builder::TypedBuilder;

use crate::{
    cli::{
        command_line::{CommandName, invocation::Invocation},
        failure::error::CliError,
        rows::{report::Report, row::Row, row_kind::RowKind},
        status::Title,
        transfer::{export_view::ExportView, stack_path::StackPath, text_file::TextFile},
    },
    exchange::{EnvExport, ExchangeError, StackFile},
};

/// Opens the line saying what was written.
const EXPORTED: &str = "exported";
/// Between the count and the file.
const TO: &str = "to";
/// One process, counted.
const PROCESS: &str = "process";
/// Several processes, counted.
const PROCESSES: &str = "processes";

/// What `muster export` produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Exported {
    /// The file's text, to print alone on stdout.
    Text(String),
    /// What it wrote to a file.
    Written(ExportView),
}

/// One `muster export`.
#[derive(Clone, Copy, TypedBuilder)]
pub struct ExportRun<'a> {
    /// What was asked, naming the project.
    invocation: &'a Invocation<'a>,
    /// Where it writes: the project's stack file when absent, stdout for `-`.
    file: Option<&'a str>,
    /// Whether it replaces an existing file.
    force: bool,
    /// Whether environment values are written, not only their names.
    with_env: bool,
}

impl ExportRun<'_> {
    /// Writes the invocation's project.
    ///
    /// # Errors
    /// Returns [`CliError::FileExists`] for an existing file it was not told to
    /// replace,
    /// or the [`CliError`] of a project or file that cannot be used.
    pub fn run(self) -> Result<Exported, CliError> {
        let store = self.invocation.store()?;
        let project = self.invocation.project(store.as_ref())?;
        let stack = store
            .stack(project.root())?
            .ok_or_else(|| ConfigError::UnknownProject {
                root: project.root().as_ref().clone(),
            })?;
        let env = if self.with_env {
            EnvExport::Values
        } else {
            EnvExport::Placeholders
        };
        let text =
            StackFile::render(project.root(), stack.processes(), env).map_err(
                |error| match error {
                    ExchangeError::Unexportable { ref name, .. } => CliError::Unexportable {
                        name: name.clone(),
                        source: error,
                    },
                    other @ (ExchangeError::Malformed { .. }
                    | ExchangeError::UnsupportedVersion { .. }
                    | ExchangeError::Entry { .. }
                    | ExchangeError::Render { .. }) => CliError::Output(io::Error::other(other)),
                },
            )?;
        let path = match StackPath::of(self.invocation, project.root().as_ref(), self.file)? {
            StackPath::Stdio => return Ok(Exported::Text(text)),
            StackPath::File(path) => path,
        };
        if !self.force && fs::symlink_metadata(&path).is_ok() {
            return Err(CliError::FileExists(path));
        }
        let written = if self.with_env {
            TextFile(&path).write_privately(&text)
        } else {
            TextFile(&path).write_atomically(&text)
        };
        written.map_err(|source| CliError::WriteFile {
            path: path.clone(),
            source,
        })?;
        Ok(Exported::Written(
            ExportView::builder()
                .path(path)
                .processes(stack.processes().len())
                .project(project.name().clone())
                .build(),
        ))
    }
}

/// How many processes went where.
impl From<&ExportView> for Report {
    fn from(view: &ExportView) -> Self {
        let count = view.processes();
        let noun = if count == 1 { PROCESS } else { PROCESSES };
        let rows = vec![Row::unlabeled(
            RowKind::Ok,
            format!("{EXPORTED} {count} {noun} {TO} {}", view.path().display()),
        )];
        Self::new(Title::of_command(CommandName::Export, view.project()), rows)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use muster_domain::value::ProjectName;

    use super::*;
    use crate::cli::rows::report::plain;

    /// The count and file are named.
    #[test]
    fn an_export_says_what_went_where() {
        let view = ExportView::builder()
            .path(PathBuf::from("/home/me/shop/muster.yml"))
            .processes(1)
            .project(ProjectName::try_new("shop").unwrap())
            .build();

        assert_eq!(
            plain(&Report::from(&view)),
            "◇ exported 1 process to /home/me/shop/muster.yml"
        );
        assert_eq!(
            serde_json::to_value(&view).unwrap(),
            serde_json::json!({"path": "/home/me/shop/muster.yml", "processes": 1})
        );
    }
}
