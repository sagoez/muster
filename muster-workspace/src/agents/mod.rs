//! The agents MCP servers serve: a marker per running agent, through which
//! its hooks name it and its server reads that name back, a mail flag
//! per agent telling its hooks a message waits, and the images messages carry.

mod agent_marker_files;
mod mail_flag_files;
mod mail_image_files;
mod marker_record;
mod marker_state;
mod marker_text;
#[cfg(test)]
mod scratch_markers;

pub use agent_marker_files::*;
pub use mail_flag_files::*;
pub use mail_image_files::*;
#[cfg(test)]
pub(crate) use scratch_markers::ScratchMarkers;
