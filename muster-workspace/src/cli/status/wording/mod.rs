//! The words and shapes several commands print alike: titles, tables,
//! durations and held ports.

mod held_port;
mod short_duration;
mod supervised_holder;
mod text_table;
mod title;

pub(crate) use held_port::*;
pub(crate) use short_duration::*;
pub(crate) use supervised_holder::*;
pub(crate) use text_table::*;
pub(crate) use title::*;
