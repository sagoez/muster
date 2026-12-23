//! What a registration from a hooked shell leaves in that shell's record,
//! so `cd x && muster add --autostart` on one line is not an entering.

use std::path::Path;

use muster_domain::value::ProjectRoot;
use typed_builder::TypedBuilder;

use crate::cli::command_line::cli_ports::CliPorts;

/// A project a command just registered.
#[derive(Clone, Copy, Debug, TypedBuilder)]
pub struct ShellRegistration<'a> {
    /// The project's root.
    root: &'a ProjectRoot,
    /// The folder the command ran in.
    cwd: &'a Path,
}

impl ShellRegistration<'_> {
    /// Names the root in the record of the hooked shell that is the command's
    /// direct parent, so that shell's next report there finds it already in,
    /// not entering. Only when the command's folder and that shell's own are
    /// inside the root, the state directory and the record are this user's,
    /// and the record is of the live shell the hook exported; otherwise the
    /// record is left, and the shell's arrival time alone decides. Best
    /// effort.
    pub fn name_in_hooked_shell(self, ports: &dyn CliPorts) {
        if !self.root.contains(self.cwd) || !ports.claim_state_dir() {
            return;
        }
        let Some(pid) = ports.hooked_shell_in(self.root) else {
            return;
        };
        let Ok(shells) = ports.shell_registry() else {
            return;
        };
        let Some(shell) = shells.identify(pid) else {
            return;
        };
        let _ = shells.amend(&shell, &|stored| {
            stored.registered_around(self.root.clone())
        });
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, process};

    use muster_domain::{
        occupancy::{ShellRecord, testing::stamp},
        value::Pid,
    };
    use muster_os::clock::nanos_now;
    use muster_store::test_support::fresh_store;
    use rustix::process::geteuid;

    use super::*;
    use crate::cli::command_line::fake_ports::FakePorts;

    /// This test process, standing for the hooked shell.
    fn this_shell() -> Pid {
        Pid::try_new(process::id()).unwrap()
    }

    /// The record of this test's shell in `ports`' shell files, if any.
    fn stored(ports: &FakePorts) -> Option<ShellRecord> {
        let shells = ports.shell_registry().unwrap();
        shells.record(&shells.identify(this_shell())?)
    }

    /// Only a registration run inside the new project, straight from the
    /// hooked shell working there, by the user owning the state, names the
    /// project in the shell's record; the stamp, folder and arrival stay.
    #[test]
    fn only_a_registration_from_inside_the_project_names_it_in_the_shell_record() {
        let (store, scratch) = fresh_store();
        let home = scratch.path().canonicalize().unwrap();
        let fresh = home.join("fresh");
        fs::create_dir_all(&fresh).unwrap();
        let root = ProjectRoot::try_new(fresh.clone()).unwrap();
        let ports = FakePorts::new(store);
        let shells = ports.shell_registry().unwrap();
        let before = ShellRecord::builder()
            .shell(shells.identify(this_shell()).unwrap())
            .stamp(stamp(1, 1))
            .folder(home.clone())
            .arrived(nanos_now())
            .build();
        shells.save_if_newer(&before).unwrap();

        ShellRegistration::builder()
            .root(&root)
            .cwd(&fresh)
            .build()
            .name_in_hooked_shell(&ports);
        assert_eq!(stored(&ports), Some(before.clone()), "no hooked shell");

        let elsewhere = ports.hooked_from(this_shell(), &home);
        ShellRegistration::builder()
            .root(&root)
            .cwd(&fresh)
            .build()
            .name_in_hooked_shell(&elsewhere);
        assert_eq!(stored(&elsewhere), Some(before.clone()), "shell outside it");

        let hooked = elsewhere.hooked_from(this_shell(), &fresh);
        ShellRegistration::builder()
            .root(&root)
            .cwd(&home)
            .build()
            .name_in_hooked_shell(&hooked);
        assert_eq!(stored(&hooked), Some(before.clone()), "run outside it");

        let other_user = hooked.running_as(geteuid().as_raw() + 1);
        ShellRegistration::builder()
            .root(&root)
            .cwd(&fresh.join("src"))
            .build()
            .name_in_hooked_shell(&other_user);
        assert_eq!(stored(&other_user), Some(before.clone()), "another user");

        let hooked = other_user.running_as(geteuid().as_raw());
        ShellRegistration::builder()
            .root(&root)
            .cwd(&fresh.join("src"))
            .build()
            .name_in_hooked_shell(&hooked);
        assert_eq!(
            stored(&hooked),
            Some(before.registered_around(root)),
            "run inside it"
        );
    }
}
