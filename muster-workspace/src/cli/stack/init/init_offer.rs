use std::path::Path;

use getset::{CopyGetters, Getters};
use muster_domain::{
    port::StackStore,
    text::{ListForm, ValueList},
    value::ProjectRoot,
};
use muster_os::path::project_root;
use typed_builder::TypedBuilder;

use crate::{
    cli::failure::error::CliError,
    detect::{Candidate, DetectSource, SourceFolder},
};

/// Opens the step naming where candidates were found.
const FOUND_IN: &str = "found processes in";

/// What `muster init` offers to add, and where.
#[derive(Clone, Debug, PartialEq, Eq, Getters, CopyGetters, TypedBuilder)]
pub struct InitOffer {
    /// The folder looked in.
    #[getset(get = "pub")]
    root: ProjectRoot,
    /// What its files offer.
    #[getset(get = "pub")]
    candidates: Vec<Candidate>,
    /// Whether the current folder, not the one looked in, offers processes
    /// of its own.
    #[getset(get_copy = "pub")]
    offered_here: bool,
}

impl InitOffer {
    /// What the files under `root` offer, leaving out names the project
    /// already has, whether as found or as prefixed by their source.
    ///
    /// # Errors
    /// Returns the [`CliError`] of a stack that cannot be read.
    pub fn of(store: &dyn StackStore, root: &ProjectRoot) -> Result<Self, CliError> {
        let stack = store.stack(root)?;
        let candidates = SourceFolder(root.as_ref()).candidates(|name| {
            stack
                .as_ref()
                .is_some_and(|stack| stack.process(name).is_some())
        });
        Ok(Self {
            root: root.clone(),
            candidates,
            offered_here: false,
        })
    }

    /// The offer as made in `cwd`, which is pointed at when it is another
    /// folder whose files offer processes of their own.
    pub fn seen_from(self, cwd: &Path) -> Self {
        let offered_here = project_root(cwd).is_ok_and(|here| {
            here != self.root && !SourceFolder(here.as_ref()).candidates(|_| false).is_empty()
        });
        Self {
            offered_here,
            ..self
        }
    }

    /// The suggested candidates.
    pub fn suggested(&self) -> Vec<Candidate> {
        self.candidates
            .iter()
            .filter(|candidate| candidate.suggested())
            .cloned()
            .collect()
    }

    /// The step naming the sources the candidates came from.
    pub fn found_in(&self) -> String {
        let mut sources: Vec<DetectSource> = Vec::new();
        for candidate in &self.candidates {
            if !sources.contains(&candidate.source()) {
                sources.push(candidate.source());
            }
        }
        format!(
            "{FOUND_IN} {}",
            ValueList::of_values(sources).written(ListForm::Commas)
        )
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    /// Whether an offer of `root`, seen from `cwd`, points at `cwd`.
    fn offers_here(cwd: &Path, root: &ProjectRoot) -> bool {
        InitOffer::builder()
            .root(root.clone())
            .candidates(Vec::new())
            .offered_here(false)
            .build()
            .seen_from(cwd)
            .offered_here()
    }

    /// The current folder is pointed at only when it is not the folder
    /// scanned and its files offer processes.
    #[test]
    fn the_current_folder_is_offered_only_with_files_of_its_own() {
        let scratch = TempDir::new().unwrap();
        let shop = scratch.path().canonicalize().unwrap();
        let web = shop.join("web");
        fs::create_dir(&web).unwrap();
        let root = ProjectRoot::try_new(shop.clone()).unwrap();

        assert!(!offers_here(&web, &root));
        fs::write(web.join("Procfile"), "web: puma\n").unwrap();
        assert!(offers_here(&web, &root));
        fs::write(shop.join("Procfile"), "api: rails s\n").unwrap();
        assert!(!offers_here(&shop, &root));
    }
}
