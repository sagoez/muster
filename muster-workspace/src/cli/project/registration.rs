//! The line every registering command prints when it registers a folder,
//! or, in a dry run, would.

use muster_client::ProjectIdentityView;
use strum::EnumMessage;

use crate::cli::{
    rows::{row::Row, row_kind::RowKind},
    status::COLUMN_GAP,
};

/// Whether a folder was registered or only would be, the words opening its
/// line as its message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumMessage)]
pub enum Registration {
    /// A command registered it.
    #[strum(message = "registered project")]
    Done,
    /// A dry run would register it.
    #[strum(message = "would register project")]
    Would,
}

impl Registration {
    /// The line saying so of `project`, with its folder: done, or marked
    /// idle when nothing was.
    pub fn row(self, project: &ProjectIdentityView) -> Row {
        let kind = match self {
            Self::Done => RowKind::Ok,
            Self::Would => RowKind::Idle,
        };
        Row::unlabeled(
            kind,
            format!(
                "{} {}{COLUMN_GAP}{}",
                self.get_message().unwrap_or_default(),
                project.name(),
                project.root().display()
            ),
        )
    }
}
