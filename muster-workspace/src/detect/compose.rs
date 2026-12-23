use super::{candidate::Candidate, detect_source::DetectSource, source_folder::SourceFolder};

/// The Compose file names `docker compose` looks for.
const COMPOSE_FILES: &[&str] = &[
    "compose.yaml",
    "compose.yml",
    "docker-compose.yml",
    "docker-compose.yaml",
];
/// The name the Compose stack is offered under.
const COMPOSE_NAME: &str = "compose";
/// The command that brings the Compose stack up in the foreground.
const COMPOSE_UP: &str = "docker compose up";

impl SourceFolder<'_> {
    /// One suggested candidate running the Compose stack, when a Compose file
    /// is present.
    pub fn compose_stack(self) -> Vec<Candidate> {
        if !self.any_exists(COMPOSE_FILES) {
            return Vec::new();
        }
        Candidate::offered(DetectSource::Compose, COMPOSE_NAME, COMPOSE_UP)
            .into_iter()
            .collect()
    }
}
