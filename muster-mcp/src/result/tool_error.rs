use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use muster_client::{ClientError, FailureKind, RefusedFolder, ResolveError, open::attach_hint};
use muster_domain::{
    config::{ConfigError, McpStackEdits, SettingKey},
    coordination::{Author, MailImageError, TodoId},
    value::{NameProblem, ProcessName, ProjectRoot, ValueParseError, printable},
};
use muster_protocol::holder::PatternError;
use thiserror::Error;

use crate::runtime::{ToolName, arg_field::ArgField};

/// Most candidate names a refusal lists, so a large project cannot flood the
/// caller.
pub const MAX_CANDIDATES: usize = 20;
/// What a call registers instead of a folder that cannot be a project.
const OWN_FOLDER_HINT: &str = "pass project, a folder inside it that holds no project";

/// Why `dir` is not registered, phrased after its path: a folder inside a
/// project is covered by it already, and any other refused folder cannot be
/// a project, with the folder to pass instead.
fn refused_folder(dir: &Path, why: &RefusedFolder) -> String {
    match why {
        RefusedFolder::InsideProject(project) => ConfigError::InsideProject {
            dir: dir.to_path_buf(),
            project: project.clone(),
        }
        .to_string(),
        RefusedFolder::FilesystemRoot
        | RefusedFolder::Home
        | RefusedFolder::AboveHome
        | RefusedFolder::HoldsProject(_) => format!(
            "{} is {why}, which cannot be a muster project; {OWN_FOLDER_HINT}",
            dir.display()
        ),
    }
}

/// Why a tool could not do what it was asked: the agent's mistake, the
/// store's refusal or a failure reaching the service.
#[derive(Debug, Error)]
pub enum ToolError {
    /// Talking to the service failed.
    #[error(transparent)]
    Client(#[from] ClientError),
    /// Stored state refused or could not be used.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// A message cannot carry the image it was given.
    #[error(transparent)]
    Image(#[from] MailImageError),
    /// No registered project contains the folder a call resolved from.
    #[error(
        "no muster project contains {}; pass project, or register this folder with \
         project_register, which needs no process",
        dir.display()
    )]
    NoProjectHere {
        /// The folder.
        dir: PathBuf,
    },
    /// No registered project has the name given as `project`.
    #[error("no muster project is named '{name}'")]
    UnknownProject {
        /// The name as typed.
        name: String,
        /// The registered projects' names.
        valid: Vec<String>,
    },
    /// The `project` given is not a value any project can be found by.
    #[error("{0}")]
    InvalidProject(String),
    /// The folder `process_add` or `project_register` would register cannot
    /// be a project, or for `project_register` lies in one already.
    #[error("{}", refused_folder(dir, why))]
    Unregistrable {
        /// The folder.
        dir: PathBuf,
        /// Why it is refused.
        why: RefusedFolder,
    },
    /// `process_add` or `project_register` named a folder outside the
    /// server's base folder.
    #[error(
        "{} is outside {}; only this server's folder or one inside it is registered",
        dir.display(),
        base.display()
    )]
    OutsideBase {
        /// The folder named.
        dir: PathBuf,
        /// The server's base folder.
        base: PathBuf,
    },
    /// `process_add` or `project_register` without `project` would register
    /// a base folder that cannot be a project, or lies in one already.
    #[error("this server's folder {}", refused_folder(dir, why))]
    ProjectRequired {
        /// The server's base folder.
        dir: PathBuf,
        /// Why it is refused.
        why: RefusedFolder,
    },
    /// A process name was blank or held a control character.
    #[error("'{}' is not a valid process name: it {problem}", printable(name))]
    InvalidName {
        /// The name as typed.
        name: String,
        /// Why it is refused.
        problem: NameProblem,
    },
    /// A command was blank.
    #[error("the command is empty")]
    EmptyCommand,
    /// A field's value was not in the form it accepts: a regex, a
    /// condition, a cursor, a duration or any other argument.
    #[error("invalid {field}: {reason}")]
    InvalidField {
        /// The field.
        field: ArgField,
        /// What it accepts and what it got.
        reason: ValueParseError,
    },
    /// A log pattern was blank, too long, or a regex that does not compile.
    #[error("invalid {field}: {source}")]
    InvalidPattern {
        /// The field.
        field: ArgField,
        /// Why the pattern is refused.
        source: PatternError,
    },
    /// A call that edits fields was given none to change.
    #[error("{0} names nothing to change; pass at least one field to change")]
    NothingToChange(ToolName),
    /// A note key was blank.
    #[error("'{0}' is not a valid note key")]
    InvalidNoteKey(String),
    /// No note is stored under the key.
    #[error("no note '{key}'")]
    UnknownNote {
        /// The key as typed.
        key: String,
        /// The keys the project has.
        valid: Vec<String>,
    },
    /// A todo title was blank.
    #[error("'{0}' is not a valid todo title")]
    InvalidTodoTitle(String),
    /// A todo id was blank.
    #[error("'{0}' is not a valid todo id")]
    InvalidTodoId(String),
    /// No todo has the id.
    #[error("no todo '{id}'")]
    UnknownTodo {
        /// The id as typed.
        id: String,
        /// The ids the project has.
        valid: Vec<String>,
    },
    /// Another agent holds the todo under a live lease.
    #[error(
        "todo '{id}' is held by {owner} for {expires_in_s} more seconds; pass force=true to change it anyway"
    )]
    HeldByOther {
        /// The todo.
        id: String,
        /// Who holds it.
        owner: String,
        /// Until the lease lapses.
        expires_in_s: u64,
    },
    /// The todo is done, so there is nothing to wait for.
    #[error("todo '{0}' is done; there is nothing to wait for")]
    TodoDone(String),
    /// The caller holds the todo itself, so a wait on it could only be told
    /// of its own release.
    #[error("you hold todo '{id}' yourself; release it with {tool} to wait on it, or finish it")]
    HoldingTodo {
        /// The todo the caller holds.
        id: String,
        /// The tool that finishes or releases it.
        tool: ToolName,
    },
    /// The caller already waits on as many todos as it may.
    #[error(
        "you already wait on {most} todos, the most one agent may; cancel one with {tool} \
         {cancel}=true first"
    )]
    TooManyWaits {
        /// The most todos one agent may wait on.
        most: usize,
        /// The tool that waits.
        tool: ToolName,
        /// The argument that stops a wait.
        cancel: ArgField,
    },
    /// A key-value key was blank.
    #[error("'{0}' is not a valid key")]
    InvalidKvKey(String),
    /// No value is stored under the key.
    #[error("no value '{key}'")]
    UnknownValue {
        /// The key as typed.
        key: String,
        /// The keys the project has.
        valid: Vec<String>,
    },
    /// The `mcp-stack-edits` setting keeps agents from editing the stack.
    #[error(
        "{0} is refused: the {key} setting is {value}, so agents cannot add, change or remove \
         processes, type into them or change settings; ask the user to run muster config set {key} {allow} if they want to allow it",
        key = SettingKey::McpStackEdits,
        value = McpStackEdits::ReadOnly,
        allow = McpStackEdits::Allow
    )]
    StackEditsReadOnly(ToolName),
    /// An agent asked to change a setting only the user may change.
    #[error(
        "the {0} setting cannot be changed over MCP, only the default-* settings can; ask the \
         user to change it with muster config set"
    )]
    SettingNotForAgents(SettingKey),
    /// A working directory outside the project root.
    #[error(
        "invalid working_dir: {} is outside the project root {}; an agent's process runs \
         inside its project",
        dir.display(),
        root.display()
    )]
    WorkingDirOutsideProject {
        /// The folder asked for, resolved.
        dir: PathBuf,
        /// The project's root.
        root: PathBuf,
    },
    /// No pane opened beside the agent's: it runs in no terminal workspace,
    /// or the workspace did not open one.
    #[error(
        "{}; ask the user to run {} in their own terminal to see it",
        printable(&source.to_string()),
        attach_hint(root, name, *read_only)
    )]
    NotOpened {
        /// The project's folder.
        root: ProjectRoot,
        /// The running process the agent named.
        name: ProcessName,
        /// Whether the pane was to be watch-only.
        read_only: bool,
        /// Why no pane opened.
        source: Box<ClientError>,
    },
}

impl From<ResolveError> for ToolError {
    fn from(error: ResolveError) -> Self {
        match error {
            ResolveError::UnknownProject { name, valid } => Self::UnknownProject {
                name,
                valid: valid.iter().map(ToString::to_string).collect(),
            },
            ResolveError::NotAProject { dir } => Self::NoProjectHere { dir },
            ResolveError::Unregistrable { dir, why } => Self::Unregistrable { dir, why },
            error @ ResolveError::SpacedPath { .. } => Self::InvalidProject(error.to_string()),
            ResolveError::Config(error) => Self::Config(error),
        }
    }
}

impl ToolError {
    /// The refusal to touch the todo `id`, which `owner` holds for another
    /// `expires_in`.
    pub fn todo_held(id: &TodoId, owner: &Author, expires_in: Duration) -> Self {
        Self::HeldByOther {
            id: id.to_string(),
            owner: owner.label().to_string(),
            expires_in_s: expires_in.as_secs(),
        }
    }

    /// The kind of failure, which decides whether it is the agent's to fix.
    pub fn kind(&self) -> FailureKind {
        match self {
            Self::Client(error) => error.kind(),
            Self::NotOpened { source, .. } => source.kind(),
            Self::Config(error) => FailureKind::from(error),
            Self::NoProjectHere { .. } | Self::UnknownProject { .. } => FailureKind::UnknownProject,
            Self::UnknownNote { .. } => FailureKind::UnknownNote,
            Self::UnknownTodo { .. } => FailureKind::UnknownTodo,
            Self::UnknownValue { .. } => FailureKind::UnknownKey,
            Self::Image(MailImageError::NotKept(_)) => FailureKind::Io,
            Self::Image(_) => FailureKind::InvalidInput,
            Self::NothingToChange(_) => FailureKind::Usage,
            Self::Unregistrable {
                why: RefusedFolder::HoldsProject(_) | RefusedFolder::InsideProject(_),
                ..
            }
            | Self::ProjectRequired {
                why: RefusedFolder::HoldsProject(_) | RefusedFolder::InsideProject(_),
                ..
            }
            | Self::HeldByOther { .. }
            | Self::TodoDone(_)
            | Self::HoldingTodo { .. }
            | Self::TooManyWaits { .. } => FailureKind::Conflict,
            Self::Unregistrable { .. }
            | Self::InvalidProject(_)
            | Self::OutsideBase { .. }
            | Self::ProjectRequired { .. }
            | Self::InvalidName { .. }
            | Self::EmptyCommand
            | Self::InvalidField { .. }
            | Self::InvalidPattern { .. }
            | Self::InvalidNoteKey(_)
            | Self::InvalidTodoTitle(_)
            | Self::InvalidTodoId(_)
            | Self::InvalidKvKey(_)
            | Self::WorkingDirOutsideProject { .. } => FailureKind::InvalidInput,
            Self::StackEditsReadOnly(_) | Self::SettingNotForAgents(_) => FailureKind::NotAllowed,
        }
    }

    /// Whether the agent is answered with a result flagged `isError` rather
    /// than a protocol error: its own mistake, or a pane that cannot open
    /// because it runs in no terminal workspace, which it answers by asking
    /// the user.
    pub fn answers_as_result(&self) -> bool {
        let kind = self.kind();
        kind.is_caller_fault() || kind == FailureKind::NoWorkspace
    }

    /// The names the agent could have meant, at most [`MAX_CANDIDATES`].
    pub fn candidates(&self) -> Vec<String> {
        let names: Vec<String> = match self {
            Self::Client(error) => error.candidates().iter().map(ToString::to_string).collect(),
            Self::Config(ConfigError::UnknownProcess { valid, .. }) => {
                valid.iter().map(ToString::to_string).collect()
            },
            Self::UnknownProject { valid, .. }
            | Self::UnknownNote { valid, .. }
            | Self::UnknownTodo { valid, .. }
            | Self::UnknownValue { valid, .. } => valid.clone(),
            Self::Config(_)
            | Self::Image(_)
            | Self::NoProjectHere { .. }
            | Self::Unregistrable { .. }
            | Self::InvalidProject(_)
            | Self::OutsideBase { .. }
            | Self::ProjectRequired { .. }
            | Self::InvalidName { .. }
            | Self::EmptyCommand
            | Self::InvalidField { .. }
            | Self::InvalidPattern { .. }
            | Self::NothingToChange(_)
            | Self::InvalidNoteKey(_)
            | Self::InvalidTodoTitle(_)
            | Self::InvalidTodoId(_)
            | Self::HeldByOther { .. }
            | Self::TodoDone(_)
            | Self::HoldingTodo { .. }
            | Self::TooManyWaits { .. }
            | Self::InvalidKvKey(_)
            | Self::StackEditsReadOnly(_)
            | Self::SettingNotForAgents(_)
            | Self::WorkingDirOutsideProject { .. }
            | Self::NotOpened { .. } => Vec::new(),
        };
        names.into_iter().take(MAX_CANDIDATES).collect()
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::coordination::TODO_WAITS_MAX;

    use super::*;

    /// A full refusal names the call that ends a wait.
    #[test]
    fn too_many_waits_names_the_cancel_call() {
        let refusal = ToolError::TooManyWaits {
            most: TODO_WAITS_MAX,
            tool: ToolName::TodoWait,
            cancel: ArgField::Cancel,
        };

        assert!(
            refusal
                .to_string()
                .ends_with("cancel one with todo_wait cancel=true first")
        );
    }
}
