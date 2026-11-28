use std::ops::Deref;

use tempfile::TempDir;

use crate::agents::AgentMarkerFiles;

/// The runtime folder under the scratch directory, left for the first
/// write to create owner-only, as a real runtime folder is.
const RUNTIME_DIR: &str = "run";

/// Agent markers under a fresh scratch runtime directory, removed on drop.
pub struct ScratchMarkers {
    /// The scratch runtime directory, kept for the markers' lifetime.
    _scratch: TempDir,
    /// The markers under it.
    files: AgentMarkerFiles,
}

impl ScratchMarkers {
    /// Markers under a new scratch runtime directory.
    pub fn new() -> Self {
        let scratch = TempDir::new().unwrap();
        let files = AgentMarkerFiles::under(&scratch.path().join(RUNTIME_DIR));
        Self {
            _scratch: scratch,
            files,
        }
    }
}

impl Deref for ScratchMarkers {
    type Target = AgentMarkerFiles;

    /// The markers, used as the adapter itself.
    fn deref(&self) -> &AgentMarkerFiles {
        &self.files
    }
}
