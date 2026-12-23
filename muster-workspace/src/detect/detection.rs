use std::collections::{HashMap, HashSet};

use muster_domain::value::ProcessName;

use super::{candidate::Candidate, source_folder::SourceFolder};

impl SourceFolder<'_> {
    /// Every candidate its files offer, by source in a fixed order, leaving
    /// out each name `taken` says the project already has. A name
    /// offered by two sources is offered as `<source>-<name>` from each, and a
    /// name a source repeats is offered once.
    pub fn candidates(self, taken: impl Fn(&ProcessName) -> bool) -> Vec<Candidate> {
        let found: Vec<Candidate> = [
            self.package_scripts(),
            self.procfile_processes(),
            self.just_recipes(),
            self.make_targets(),
            self.compose_stack(),
        ]
        .into_iter()
        .flat_map(Self::first_of_each_name)
        .filter(|candidate| !taken(candidate.name()))
        .collect();
        let mut sources: HashMap<String, usize> = HashMap::new();
        for candidate in &found {
            *sources.entry(candidate.name().key()).or_default() += 1;
        }
        found
            .into_iter()
            .filter_map(|candidate| {
                if sources
                    .get(&candidate.name().key())
                    .copied()
                    .unwrap_or_default()
                    < 2
                {
                    return Some(candidate);
                }
                let renamed = format!("{}-{}", candidate.source(), candidate.name());
                Candidate::new_name(&renamed)
                    .filter(|name| !taken(name))
                    .map(|name| candidate.with_name(name))
            })
            .collect()
    }

    /// `candidates` of one source with a repeated name kept once, first wins.
    fn first_of_each_name(candidates: Vec<Candidate>) -> Vec<Candidate> {
        let mut seen = HashSet::new();
        candidates
            .into_iter()
            .filter(|candidate| seen.insert(candidate.name().key()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use muster_domain::value::ProjectRoot;
    use tempfile::TempDir;

    use super::*;
    use crate::detect::DetectSource;

    /// The root of `dir`.
    fn root(dir: &TempDir) -> ProjectRoot {
        ProjectRoot::try_new(dir.path().canonicalize().unwrap()).unwrap()
    }

    /// A name two sources offer is prefixed by each source; the others keep
    /// theirs, and a Compose file adds the stack.
    #[test]
    fn colliding_names_are_prefixed_by_source() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("package.json"),
            r#"{"scripts": {"dev": "vite", "lint": "eslint ."}}"#,
        )
        .unwrap();
        fs::write(dir.path().join("justfile"), "dev:\n    cargo run\n").unwrap();
        fs::write(dir.path().join("compose.yaml"), "services: {}\n").unwrap();

        let found: Vec<(String, DetectSource)> = SourceFolder(root(&dir).as_ref())
            .candidates(|_| false)
            .iter()
            .map(|candidate| (candidate.name().to_string(), candidate.source()))
            .collect();
        assert_eq!(found, vec![
            ("package-json-dev".to_string(), DetectSource::PackageJson),
            ("lint".to_string(), DetectSource::PackageJson),
            ("justfile-dev".to_string(), DetectSource::Justfile),
            ("compose".to_string(), DetectSource::Compose),
        ]);
    }

    /// A name the project already has is left out before collisions are
    /// counted, so a second source offering it is never re-added under a
    /// prefixed name, and a prefixed name already taken is left out too.
    #[test]
    fn a_taken_name_is_never_offered_under_a_prefix() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("package.json"),
            r#"{"scripts": {"dev": "vite", "lint": "eslint ."}}"#,
        )
        .unwrap();
        fs::write(dir.path().join("Procfile"), "dev: other\nlint: x\n").unwrap();
        let taken = ["dev", "procfile-lint"];

        let found: Vec<String> = SourceFolder(root(&dir).as_ref())
            .candidates(|name| taken.contains(&name.as_ref()))
            .iter()
            .map(|candidate| candidate.name().to_string())
            .collect();
        assert_eq!(found, vec!["package-json-lint".to_string()]);
    }

    /// A process both Procfiles define is offered once, as `Procfile.dev`
    /// defines it.
    #[test]
    fn a_name_repeated_in_one_source_is_offered_once() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("Procfile"), "web: puma\nworker: sidekiq\n").unwrap();
        fs::write(dir.path().join("Procfile.dev"), "web: rails s\n").unwrap();

        let found: Vec<(String, String)> = SourceFolder(root(&dir).as_ref())
            .candidates(|_| false)
            .iter()
            .map(|candidate| {
                (
                    candidate.name().to_string(),
                    candidate.command().to_string(),
                )
            })
            .collect();
        assert_eq!(found, vec![
            ("web".to_string(), "rails s".to_string()),
            ("worker".to_string(), "sidekiq".to_string()),
        ]);
    }

    /// A `package.json` an editor saved with a byte order mark still offers
    /// its scripts.
    #[test]
    fn a_package_json_with_a_byte_order_mark_is_read() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("package.json"),
            "\u{feff}{\"scripts\": {\"dev\": \"vite\"}}",
        )
        .unwrap();

        let found = SourceFolder(root(&dir).as_ref()).candidates(|_| false);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].command().as_ref(), "npm run dev");
    }

    /// An empty folder offers nothing.
    #[test]
    fn an_empty_folder_offers_nothing() {
        assert!(
            SourceFolder(root(&TempDir::new().unwrap()).as_ref())
                .candidates(|_| false)
                .is_empty()
        );
    }
}
