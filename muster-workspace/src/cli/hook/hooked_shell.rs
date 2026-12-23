//! The hooked shell a muster command runs from: the shell its hook exported,
//! found among the command's ancestors as doctor finds it, or as its direct
//! parent for a registration.

use std::env;

use muster_domain::{
    constants::MUSTER_SHELL_ENV,
    value::{Pid, ProjectRoot},
};
use rustix::process::getpid;

use crate::process_tree::{Ancestor, ProcessTable};

/// Most of this process's ancestors searched for the hooked shell: past any
/// chain of wrappers it runs under.
pub(crate) const HOOK_SEARCH_DEPTH: usize = 16;
/// The ancestors a registration looks at: only its direct parent.
const PARENT_ONLY: usize = 1;

/// The pid a shell's hook exported, as the environment holds it, if any.
#[derive(Clone, Copy, Debug)]
pub struct ExportedShell<'a>(pub Option<&'a str>);

impl ExportedShell<'_> {
    /// The hooked shell this process runs straight from, its direct parent
    /// when that is the shell its hook exported, while that shell works in
    /// `root` or a folder inside it.
    pub fn working_in(root: &ProjectRoot) -> Option<Pid> {
        ExportedShell(env::var(MUSTER_SHELL_ENV).ok().as_deref())
            .parent_in(&Self::ancestors(PARENT_ONLY))
            .filter(|shell| {
                ProcessTable::working_dir(*shell).is_some_and(|dir| root.contains(&dir))
            })
    }

    /// At most `limit` of this process's ancestors, nearest first, among
    /// which the shell is looked for.
    pub(crate) fn ancestors(limit: usize) -> Vec<Ancestor> {
        u32::try_from(getpid().as_raw_nonzero().get())
            .ok()
            .and_then(|this| Pid::try_new(this).ok())
            .map(|this| ProcessTable::default().ancestors(this, limit))
            .unwrap_or_default()
    }

    /// The shell, only when it is the first of `ancestors`, the direct
    /// parent: a program such as `npm` or `xargs` that runs muster as its
    /// child passes no hooked shell on.
    fn parent_in(self, ancestors: &[Ancestor]) -> Option<Pid> {
        self.nearest_in(ancestors.get(..PARENT_ONLY).unwrap_or(ancestors))
    }

    /// The shell, when it is the nearest shell among `ancestors`: so under
    /// `env`, `timeout` or `mise exec` it is still found, while a shell
    /// started inside it, which inherits the exported pid, is not taken for
    /// it.
    pub(crate) fn nearest_in(self, ancestors: &[Ancestor]) -> Option<Pid> {
        let nearest = ancestors
            .iter()
            .find(|ancestor| ancestor.is_shell())
            .map(Ancestor::pid)?;
        let exported = self.0?.trim().parse::<u32>().ok()?;
        (nearest.into_inner() == exported).then_some(nearest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The exported shell is found only as the nearest shell, past wrappers;
    /// a shell inside it, a non-shell on its pid, or a pid that does not
    /// parse is not.
    #[test]
    fn the_hooked_shell_is_the_nearest_shell_it_exported() {
        let hooked = Pid::try_new(4242).unwrap();
        for ancestors in [&[(4242, "zsh"), (300, "systemd")][..], &[
            (4301, "timeout"),
            (4300, "mise"),
            (4242, "-bash"),
        ]] {
            assert_eq!(
                ExportedShell(Some("4242")).nearest_in(&Ancestor::listed(ancestors)),
                Some(hooked),
                "{ancestors:?}"
            );
        }
        for (exported, ancestors) in [
            (Some("4242"), &[(5000, "bash"), (4242, "bash")][..]),
            (Some("4242"), &[(4242, "python3"), (300, "systemd")]),
            (None, &[(4242, "zsh")]),
            (Some("not a pid"), &[(4242, "zsh")]),
            (Some("4242"), &[]),
        ] {
            assert_eq!(
                ExportedShell(exported).nearest_in(&Ancestor::listed(ancestors)),
                None,
                "{exported:?} {ancestors:?}"
            );
        }
    }

    /// A registration's hooked shell is only its direct parent: under a
    /// program that runs muster as its child, as `npm`, `xargs` or
    /// `timeout` do, there is none.
    #[test]
    fn a_registration_s_hooked_shell_is_its_direct_parent() {
        let hooked = Pid::try_new(4242).unwrap();
        for ancestors in [&[(4242, "zsh"), (300, "systemd")][..], &[(4242, "-bash")]] {
            assert_eq!(
                ExportedShell(Some("4242")).parent_in(&Ancestor::listed(ancestors)),
                Some(hooked),
                "{ancestors:?}"
            );
        }
        for ancestors in [
            &[(4301, "node"), (4300, "npm"), (4242, "bash")][..],
            &[(4301, "xargs"), (4242, "zsh")],
            &[(4301, "timeout"), (4242, "bash")],
            &[(5000, "bash"), (4242, "bash")],
            &[],
        ] {
            assert_eq!(
                ExportedShell(Some("4242")).parent_in(&Ancestor::listed(ancestors)),
                None,
                "{ancestors:?}"
            );
        }
    }
}
