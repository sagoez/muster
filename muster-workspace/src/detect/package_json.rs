use serde_json::Value;

use super::{
    candidate::Candidate, detect_source::DetectSource, shell_word::ShellWord,
    source_folder::SourceFolder, suggested_names::SuggestedNames,
};

/// The file the scripts are read from.
const PACKAGE_JSON: &str = "package.json";
/// The key holding the scripts.
const SCRIPTS_KEY: &str = "scripts";
/// Scripts suggested by name or prefix.
const SUGGESTED: SuggestedNames = SuggestedNames {
    words: &["dev", "start", "serve", "watch"],
    prefixes: &["dev:", "watch:"],
};
/// Each package manager, after the lockfiles that mark it; npm when none.
const LOCKFILES: &[(&[&str], &str)] = &[
    (&["pnpm-lock.yaml"], "pnpm"),
    (&["yarn.lock"], "yarn"),
    (&["bun.lock", "bun.lockb"], "bun"),
];
/// The package manager when no lockfile names another.
const DEFAULT_MANAGER: &str = "npm";
/// The package manager's subcommand that runs a script.
const RUN_WORD: &str = "run";

impl SourceFolder<'_> {
    /// One candidate per `scripts` entry of `package.json`, run through the
    /// package manager its lockfile names.
    pub fn package_scripts(self) -> Vec<Candidate> {
        let Some(text) = self.read_first(&[PACKAGE_JSON]) else {
            return Vec::new();
        };
        let Ok(Value::Object(package)) = serde_json::from_str::<Value>(&text) else {
            return Vec::new();
        };
        let Some(Value::Object(scripts)) = package.get(SCRIPTS_KEY) else {
            return Vec::new();
        };
        let manager = LOCKFILES
            .iter()
            .find(|(files, _)| self.any_exists(files))
            .map_or(DEFAULT_MANAGER, |(_, manager)| manager);
        scripts
            .keys()
            .filter_map(|script| {
                Candidate::offered(
                    DetectSource::PackageJson,
                    script,
                    &format!("{manager} {RUN_WORD} {}", ShellWord(script)),
                )
                .map(|candidate| candidate.with_suggested(SUGGESTED.suggest(script)))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    /// The (name, command, suggested) of each candidate.
    fn summary(candidates: &[Candidate]) -> Vec<(String, String, bool)> {
        candidates
            .iter()
            .map(|candidate| {
                (
                    candidate.name().to_string(),
                    candidate.command().to_string(),
                    candidate.suggested(),
                )
            })
            .collect()
    }

    /// Each script runs through the manager the lockfile names; the dev
    /// ones are suggested.
    #[test]
    fn scripts_run_through_the_locked_manager() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join(PACKAGE_JSON),
            r#"{"scripts": {"dev": "vite", "build": "vite build", "dev:api": "node api"}}"#,
        )
        .unwrap();
        fs::write(dir.path().join("pnpm-lock.yaml"), "").unwrap();

        let mut found = summary(&SourceFolder(dir.path()).package_scripts());
        found.sort();
        assert_eq!(found, vec![
            ("build".to_string(), "pnpm run build".to_string(), false),
            ("dev".to_string(), "pnpm run dev".to_string(), true),
            ("dev:api".to_string(), "pnpm run dev:api".to_string(), true),
        ]);
    }

    /// Without a lockfile npm runs them; a file that is not JSON offers
    /// nothing.
    #[test]
    fn npm_without_a_lockfile_and_nothing_from_garbage() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join(PACKAGE_JSON),
            r#"{"scripts": {"start": "node ."}}"#,
        )
        .unwrap();
        assert_eq!(summary(&SourceFolder(dir.path()).package_scripts()), vec![
            ("start".to_string(), "npm run start".to_string(), true)
        ]);
        fs::write(dir.path().join(PACKAGE_JSON), "not json").unwrap();
        assert!(SourceFolder(dir.path()).package_scripts().is_empty());
    }
}
