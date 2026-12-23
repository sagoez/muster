//! `muster projects`: the registered projects, registering a folder, and
//! their idle stops.

pub(crate) mod idle_stop_override;
mod idle_stop_source;
mod idle_stop_view;
mod project_addition;
pub(crate) mod project_editor;
pub(crate) mod project_listing;
mod project_removal;
pub(crate) mod projects_command;
pub(crate) mod registration;
#[cfg(test)]
mod testing;

pub use idle_stop_override::*;
pub use projects_command::*;
