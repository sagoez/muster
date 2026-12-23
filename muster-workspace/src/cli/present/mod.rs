//! How a command presents itself: frames, spinners, the line it ends with,
//! and what it writes to stdout.

pub(crate) mod answer_form;
mod interrupt_flags;
mod interrupt_guard;
pub(crate) mod json_text;
pub(crate) mod next_step;
pub(crate) mod or_end;
pub(crate) mod output;
pub(crate) mod presenter;
mod presenter_theme;
mod spinners;
mod surroundings;

pub use presenter::*;
pub use spinners::*;
pub use surroundings::*;
