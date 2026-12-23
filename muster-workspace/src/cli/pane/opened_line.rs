use std::fmt::{self, Display, Formatter};

use muster_client::OpenView;

/// Opens the line after `muster open` opened a pane.
const OPENED: &str = "opened";
/// Between the process's name and its pane in that line.
const IN_PANE: &str = "in pane";

/// The line after `muster open` opened a pane, such as
/// `opened web in pane w1:p4`.
pub struct OpenedLine<'a>(pub &'a OpenView);

impl Display for OpenedLine<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{OPENED} {} {IN_PANE} {}",
            self.0.process(),
            self.0.pane()
        )
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::value::{ProjectName, WorkspacePaneId};

    use super::*;
    use crate::cli::{
        command_line::CommandName,
        status::{Title, testing::*},
    };

    /// `muster open` is titled for its project and ends naming the process
    /// and the pane it opened in.
    #[test]
    fn open_is_titled_and_names_the_pane_it_opened() {
        let view = OpenView::builder()
            .project(ProjectName::try_new("shop").unwrap())
            .process(name("dev server"))
            .pane(WorkspacePaneId::try_new("w1:p4").unwrap())
            .read_only(false)
            .build();

        assert_eq!(
            Title::of_command(CommandName::Open, &ProjectName::try_new("shop").unwrap()).as_ref(),
            "muster open · shop"
        );
        assert_eq!(
            OpenedLine(&view).to_string(),
            "opened dev server in pane w1:p4"
        );
    }
}
