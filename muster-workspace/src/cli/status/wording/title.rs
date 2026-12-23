use std::{
    fmt::{self, Display, Formatter},
    path::Path,
};

use muster_client::Action;
use muster_domain::{
    constants::APP_NAME,
    value::{ProjectName, printable},
};

use crate::cli::command_line::CommandName;

/// Between a command and its project in a title, and between the parts of a
/// project's heading.
pub(crate) const TITLE_SEPARATOR: &str = " · ";

/// What a command's report opens with, such as `muster up · shop`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Title(String);

impl Title {
    /// `muster <words> · <project>`, for a command of the words `words`.
    pub fn of_words(words: &str, project: &ProjectName) -> Self {
        Self(format!("{APP_NAME} {words}{TITLE_SEPARATOR}{project}"))
    }

    /// `muster <words> · <folder>`, for a project known only by its folder,
    /// the folder made printable.
    pub fn of_folder(words: &str, root: &Path) -> Self {
        Self(format!(
            "{APP_NAME} {words}{TITLE_SEPARATOR}{}",
            printable(&root.to_string_lossy())
        ))
    }

    /// The title `command` opens with in `project`, such as
    /// `muster attach · shop`.
    pub fn of_command(command: CommandName, project: &ProjectName) -> Self {
        Self::of_words(command.as_ref(), project)
    }

    /// The title a command applying `action` in `project` opens with, such as
    /// `muster up · shop`.
    pub fn of_action(action: Action, project: &ProjectName) -> Self {
        Self::of_words(action.into(), project)
    }

    /// The title `command` opens with when it acts on no one project, such as
    /// `muster service`.
    pub fn without_project(command: CommandName) -> Self {
        Self(command.invocation())
    }
}

impl Display for Title {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for Title {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl From<Title> for String {
    fn from(title: Title) -> Self {
        title.0
    }
}
