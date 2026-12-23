use std::{
    ffi::{OsStr, OsString},
    path::{Component, Path, PathBuf},
};

use crate::cli::mcp::guard::written_path::WrittenPath;

/// The variable that moves Claude Code's config folder from `~/.claude`.
pub const CLAUDE_CONFIG_DIR_ENV: &str = "CLAUDE_CONFIG_DIR";
/// Claude Code's config folder, under the home folder.
const CLAUDE_DIR: &str = ".claude";
/// The folder under the config folder holding one folder per project.
const PROJECTS_DIR: &str = "projects";
/// The folder of a project's memory files.
const MEMORY_DIR: &str = "memory";
/// Opens a path read from the home folder.
const HOME_PREFIX: &str = "~";
/// What Claude Code writes, in a project's folder name, for each character
/// of its path that is not a letter or digit.
const FOLDER_NAME_SEPARATOR: char = '-';

/// Claude Code's config folder, holding its memory files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaudeDir(PathBuf);

impl ClaudeDir {
    /// The one `config_env` names, a leading `~/` read as `home`, else
    /// `.claude` in `home`. A value that is empty or otherwise relative is
    /// ignored, as the hook runs in another folder than Claude Code started
    /// in.
    pub fn of(config_env: Option<PathBuf>, home: Option<&Path>) -> Option<Self> {
        config_env
            .map(|dir| match (dir.strip_prefix(HOME_PREFIX), home) {
                (Ok(rest), Some(home)) => home.join(rest),
                _ => dir,
            })
            .filter(|dir| dir.is_absolute())
            .or_else(|| home.map(|home| home.join(CLAUDE_DIR)))
            .map(Self)
    }

    /// The project folder `path` keeps memory for under this one: matched as
    /// named, else as both resolve, so a symlinked config or memory folder is
    /// matched either way. The disk is read only for a path through a folder
    /// named as a memory folder whose name alone does not match.
    pub fn memory_folder(&self, path: &Path) -> Option<OsString> {
        if !Self::names_a_memory_folder(path) {
            return None;
        }
        if let Some(folder) = self.folder_named(path) {
            return Some(folder.to_owned());
        }
        let resolved = WrittenPath(path).resolved();
        Self(WrittenPath(&self.0).canonical())
            .folder_named(&resolved)
            .map(OsStr::to_owned)
    }

    /// The folder name Claude Code keeps a project's memory under, for a
    /// project at `root`: its path with every character but a letter or digit
    /// as `-`.
    pub fn project_folder(root: &Path) -> String {
        root.to_string_lossy()
            .chars()
            .map(|character| {
                if character.is_ascii_alphanumeric() {
                    character
                } else {
                    FOLDER_NAME_SEPARATOR
                }
            })
            .collect()
    }

    /// Whether `path` passes through a folder named as a memory folder, which
    /// any memory file's path does, as named or as it resolves.
    fn names_a_memory_folder(path: &Path) -> bool {
        path.components()
            .any(|part| part.as_os_str() == OsStr::new(MEMORY_DIR))
    }

    /// The project folder `path` keeps memory for, when it lies anywhere below
    /// `<this folder>/projects/<folder>/memory/`, read by name; none for a path
    /// holding `..`, which only the resolved path can place.
    fn folder_named<'a>(&self, path: &'a Path) -> Option<&'a OsStr> {
        if path.components().any(|part| part == Component::ParentDir) {
            return None;
        }
        let mut parts = path
            .strip_prefix(self.0.join(PROJECTS_DIR))
            .ok()?
            .components();
        let Some(Component::Normal(folder)) = parts.next() else {
            return None;
        };
        (parts.next() == Some(Component::Normal(OsStr::new(MEMORY_DIR))) && parts.next().is_some())
            .then_some(folder)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The config folder every test reads under.
    const CLAUDE: &str = "/home/me/.claude";

    /// The project folder a path keeps memory for, if any.
    fn folder_of(path: &str) -> Option<&OsStr> {
        ClaudeDir(PathBuf::from(CLAUDE)).folder_named(Path::new(path))
    }

    /// A file anywhere below a project's memory folder keeps that project's
    /// memory; nothing else does, nor any path holding `..`.
    #[test]
    fn only_a_project_memory_file_keeps_memory() {
        assert_eq!(
            folder_of("/home/me/.claude/projects/-work-shop/memory/a.md"),
            Some(OsStr::new("-work-shop"))
        );
        assert_eq!(
            folder_of("/home/me/.claude/projects/-work-shop/memory/topics/a.md"),
            Some(OsStr::new("-work-shop"))
        );
        for elsewhere in [
            "/home/me/.claude/projects/-work-shop/a.md",
            "/home/me/.claude/projects/-work-shop/memory",
            "/home/me/.claude/skills/x/memory/a.md",
            "/work/shop/projects/x/memory/a.md",
            "/home/me/.claude/projects/-work-shop/link/../memory/a.md",
        ] {
            assert_eq!(folder_of(elsewhere), None, "{elsewhere}");
        }
        assert!(ClaudeDir::names_a_memory_folder(Path::new(
            "/a/memory/b.md"
        )));
        assert!(!ClaudeDir::names_a_memory_folder(Path::new(
            "/a/memories/b.md"
        )));
    }

    /// A project's folder name is its path with every character but a
    /// letter or digit as `-`, as Claude Code names it.
    #[test]
    fn a_project_folder_is_named_as_claude_code_names_it() {
        assert_eq!(
            ClaudeDir::project_folder(Path::new("/home/me/.muster-worktrees/a_b")),
            "-home-me--muster-worktrees-a-b"
        );
    }

    /// The config folder is the one the variable names, `~/` read as home,
    /// else `.claude` at home, and none without either; an empty or other
    /// relative value falls back to home.
    #[test]
    fn the_config_folder_follows_its_variable() {
        let home = Some(Path::new("/home/me"));
        assert_eq!(
            ClaudeDir::of(Some(PathBuf::from("/etc/claude")), home),
            Some(ClaudeDir(PathBuf::from("/etc/claude")))
        );
        assert_eq!(
            ClaudeDir::of(None, home),
            Some(ClaudeDir(PathBuf::from(CLAUDE)))
        );
        assert_eq!(
            ClaudeDir::of(Some(PathBuf::new()), home),
            Some(ClaudeDir(PathBuf::from(CLAUDE)))
        );
        assert_eq!(
            ClaudeDir::of(Some(PathBuf::from("claude")), home),
            Some(ClaudeDir(PathBuf::from(CLAUDE)))
        );
        assert_eq!(
            ClaudeDir::of(Some(PathBuf::from("~/.claude-work")), home),
            Some(ClaudeDir(PathBuf::from("/home/me/.claude-work")))
        );
        assert_eq!(ClaudeDir::of(None, None), None);
    }
}
