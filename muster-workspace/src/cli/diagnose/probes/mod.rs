//! The probes, each beside what it reads.

mod legacy_files;
mod legacy_noun;
mod legacy_sockets;
mod reach;
mod shell;
mod stored;
mod workspace;

pub(crate) use legacy_files::*;

/// Between the parts of a probe's detail.
const DETAIL_SEPARATOR: &str = "; ";
