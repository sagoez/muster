//! The CLI's words for freeing a port a start found held.

use muster_client::{PortBlockView, PortOwnerView};
use muster_domain::value::{ProcessName, ProjectName};
use muster_protocol::service::{PortBlock, PortOwner};

use crate::cli::command_line::CommandName;

/// Names the project `muster down` brings down, in the hint that frees a
/// port another project's process holds.
const PROJECT_FLAG: &str = "-p";
/// What follows the quoted command in a hint.
const FREES_IT: &str = "frees it";

/// A process muster runs that holds a port a start needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SupervisedHolder<'a> {
    /// Its project.
    project: &'a ProjectName,
    /// The process.
    process: &'a ProcessName,
}

impl<'a> SupervisedHolder<'a> {
    /// Who holds the port `block` names; none for a process muster does not
    /// run.
    pub fn of_block(block: &'a PortBlock) -> Option<Self> {
        let PortOwner::Supervised(holder) = block.holder() else {
            return None;
        };
        Some(Self {
            project: holder.project(),
            process: holder.process(),
        })
    }

    /// [`Self::of_block`] for the block a report carries as its view.
    pub fn of_view(block: &'a PortBlockView) -> Option<Self> {
        let PortOwnerView::Supervised { project, process } = block.holder() else {
            return None;
        };
        Some(Self { project, process })
    }

    /// How to free the port, for a start in `own_project`: bring down another
    /// project holding it, or stop the process of the same project holding
    /// it. A name is shell-quoted when it needs to be; one no shell word can
    /// carry gives no hint.
    pub fn freeing_hint(self, own_project: &ProjectName) -> Option<String> {
        let (command, target) = if self.project == own_project {
            (CommandName::Stop.invocation(), self.process.as_ref())
        } else {
            (
                format!("{} {PROJECT_FLAG}", CommandName::Down.invocation()),
                self.project.as_ref(),
            )
        };
        let quoted = shlex::try_quote(target).ok()?;
        Some(format!("`{command} {quoted}` {FREES_IT}"))
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::{
        port::PortOccupant,
        value::{LocalPort, Pid},
    };
    use muster_protocol::service::PortHolder;

    use super::*;

    /// The block of port 5173 by `owner`.
    fn block(owner: PortOwner) -> PortBlock {
        PortBlock::builder()
            .port(LocalPort::try_new(5173).unwrap())
            .holder(owner)
            .build()
    }

    /// A port held by process `process` of project `project`.
    fn held_by(project: &str, process: &str) -> PortBlock {
        block(PortOwner::Supervised(
            PortHolder::builder()
                .project(ProjectName::try_new(project).unwrap())
                .process(ProcessName::try_new(process).unwrap())
                .build(),
        ))
    }

    /// What frees the port of `block` for a start in `own_project`.
    fn block_hint(block: &PortBlock, own_project: &ProjectName) -> Option<String> {
        SupervisedHolder::of_block(block)?.freeing_hint(own_project)
    }

    /// The project called `name`.
    fn project(name: &str) -> ProjectName {
        ProjectName::try_new(name).unwrap()
    }

    #[test]
    fn the_hint_is_down_for_another_project_stop_for_this_one_and_none_for_others() {
        assert_eq!(
            block_hint(&held_by("admin", "web"), &project("shop")).as_deref(),
            Some("`muster down -p admin` frees it")
        );
        assert_eq!(
            block_hint(&held_by("shop", "web"), &project("shop")).as_deref(),
            Some("`muster stop web` frees it")
        );
        let outside = block(PortOwner::Other(
            PortOccupant::builder()
                .pid(Pid::try_new(4242).unwrap())
                .command("python3 -m http.server 5173".to_string())
                .build(),
        ));
        assert_eq!(block_hint(&outside, &project("shop")), None);
    }

    /// A report's view of a block gives the same hint as the block itself.
    #[test]
    fn the_view_of_a_block_gives_the_same_hint() {
        let outside = block(PortOwner::Other(
            PortOccupant::builder()
                .pid(Pid::try_new(4242).unwrap())
                .command("python3".to_string())
                .build(),
        ));
        for held in [
            held_by("admin site", "web"),
            held_by("shop", "dev server"),
            outside,
        ] {
            assert_eq!(
                SupervisedHolder::of_view(&PortBlockView::from(&held))
                    .and_then(|holder| holder.freeing_hint(&project("shop"))),
                block_hint(&held, &project("shop")),
                "{held}"
            );
        }
    }

    #[test]
    fn a_project_or_process_name_with_spaces_is_quoted_in_the_hint() {
        assert_eq!(
            block_hint(&held_by("admin site", "web"), &project("shop")).as_deref(),
            Some("`muster down -p 'admin site'` frees it")
        );
        assert_eq!(
            block_hint(&held_by("shop", "dev server"), &project("shop")).as_deref(),
            Some("`muster stop 'dev server'` frees it")
        );
    }
}
