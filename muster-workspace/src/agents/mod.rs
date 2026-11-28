//! The agents MCP servers serve: a marker per running agent, through which
//! its hooks name it and its server reads that name back.

mod agent_marker_files;
mod marker_record;
mod marker_state;
mod marker_text;
#[cfg(test)]
mod scratch_markers;

pub use agent_marker_files::*;
#[cfg(test)]
pub(crate) use scratch_markers::ScratchMarkers;
