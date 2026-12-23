//! The probes of what the user's shell loads.

use std::{fs, path::Path};

use muster_domain::value::Pid;
use strum::{EnumMessage, IntoEnumIterator};

use crate::{
    cli::{
        command_line::completions::CompletionShell,
        diagnose::{doctor_check::DoctorCheck, probe::Probe, probes::DETAIL_SEPARATOR},
        hook::{hooked_shell::nearest_hooked_shell, shell_init::rc_line},
    },
    shell::HookShell,
};

/// The shell-hook probe when the shell doctor runs in loads the hook.
const HOOK_ACTIVE: &str = "active in this shell";
/// The shell-hook probe when it does not, before the line that loads it.
const HOOK_MISSING: &str = "not loaded in this shell; add to its rc file:";

impl Probe {
    /// Best-effort check that the shell's rc file registers completions; warns
    /// with the exact line to add when it does not.
    pub fn of_completions(shell_path: Option<&str>, home: &Path, xdg_config: &Path) -> Probe {
        let Some(shell) = shell_path.and_then(CompletionShell::of_shell_path) else {
            return Self::warn(
                DoctorCheck::Completions,
                "unknown shell; see `muster completions --help`".to_string(),
            );
        };
        let matched = shell.rc_files(home, xdg_config).into_iter().find(|path| {
            fs::read_to_string(path).is_ok_and(|content| shell.is_registered_in(&content))
        });
        if let Some(matched) = matched {
            Self::ok(
                DoctorCheck::Completions,
                format!("registered in {}", matched.display()),
            )
        } else {
            Self::warn(
                DoctorCheck::Completions,
                format!(
                    "not registered; add: {}",
                    shell.get_message().unwrap_or_default()
                ),
            )
        }
    }

    /// Whether the shell the hook exported as `exported` is the shell doctor
    /// runs in, as [`nearest_hooked_shell`] finds it among doctor's
    /// `ancestors`. When it is not, warns with the line that loads the hook for
    /// the shell `shell_path` names, or for every shell when it names none the
    /// hook supports.
    pub fn of_shell_hook(
        exported: Option<&str>,
        ancestors: &[(Pid, String)],
        shell_path: Option<&str>,
    ) -> Probe {
        if nearest_hooked_shell(exported, ancestors).is_some() {
            return Self::ok(DoctorCheck::ShellHook, HOOK_ACTIVE);
        }
        let lines: Vec<String> = match shell_path.and_then(HookShell::of_shell_path) {
            Some(shell) => vec![rc_line(shell)],
            None => HookShell::iter().map(rc_line).collect(),
        };
        Self::warn(
            DoctorCheck::ShellHook,
            format!("{HOOK_MISSING} {}", lines.join(DETAIL_SEPARATOR)),
        )
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;
    use crate::cli::diagnose::probe_outcome::ProbeOutcome;

    /// The completions probe warns with the exact line when unregistered.
    #[test]
    fn completions_probe_warns_with_the_hook_line() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join(".zshrc"), "# nothing here\n").unwrap();
        let probe =
            Probe::of_completions(Some("/bin/zsh"), dir.path(), &dir.path().join(".config"));
        assert_eq!(probe.outcome(), ProbeOutcome::Warn);
        assert!(probe.detail().contains("COMPLETE=zsh"));
    }

    /// An rc file that mentions COMPLETE and muster in unrelated contexts must
    /// NOT be reported as registered.
    #[test]
    fn completions_probe_ignores_unrelated_complete_mention() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join(".zshrc"),
            "# COMPLETE list for muster tasks\n",
        )
        .unwrap();
        let probe =
            Probe::of_completions(Some("/bin/zsh"), dir.path(), &dir.path().join(".config"));
        assert_eq!(probe.outcome(), ProbeOutcome::Warn);
    }

    /// When the hook line is in the second fish location (completions file),
    /// the probe reports Ok and names that file.
    #[test]
    fn completions_probe_detects_fish_completions_file() {
        let dir = TempDir::new().unwrap();
        let completions_path = dir
            .path()
            .join(".config")
            .join(CompletionShell::Fish.xdg_drop_in().unwrap());
        fs::create_dir_all(completions_path.parent().unwrap()).unwrap();
        fs::write(
            &completions_path,
            CompletionShell::Fish.get_message().unwrap_or_default(),
        )
        .unwrap();
        let probe = Probe::of_completions(
            Some("/usr/bin/fish"),
            dir.path(),
            &dir.path().join(".config"),
        );
        assert_eq!(probe.outcome(), ProbeOutcome::Ok);
        assert!(probe.detail().contains("completions/muster.fish"));
    }

    /// The completions probe detects a PowerShell profile containing the exact
    /// registration line, including the spaces around `=` that would foil a
    /// `COMPLETE=` needle.
    #[test]
    fn completions_probe_detects_powershell_registration() {
        let dir = TempDir::new().unwrap();
        let rc_path = dir
            .path()
            .join(".config")
            .join(CompletionShell::Powershell.xdg_rc().unwrap());
        fs::create_dir_all(rc_path.parent().unwrap()).unwrap();
        fs::write(
            &rc_path,
            CompletionShell::Powershell
                .get_message()
                .unwrap_or_default(),
        )
        .unwrap();

        let probe = Probe::of_completions(
            Some("/usr/bin/pwsh"),
            dir.path(),
            &dir.path().join(".config"),
        );

        assert_eq!(probe.outcome(), ProbeOutcome::Ok);
    }

    /// A commented-out registration line does not count as registered.
    #[test]
    fn completions_probe_ignores_commented_registrations() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join(".zshrc"),
            format!(
                "# {}\n",
                CompletionShell::Zsh.get_message().unwrap_or_default()
            ),
        )
        .unwrap();

        let probe =
            Probe::of_completions(Some("/bin/zsh"), dir.path(), &dir.path().join(".config"));

        assert_eq!(probe.outcome(), ProbeOutcome::Warn);
    }

    /// The ancestors `raw` names, each a pid and its process name.
    fn pids(raw: &[(u32, &str)]) -> Vec<(Pid, String)> {
        raw.iter()
            .map(|(pid, name)| (Pid::try_new(*pid).unwrap(), (*name).to_string()))
            .collect()
    }

    /// The hook is found only when the shell that exported its pid is the
    /// nearest shell among doctor's ancestors, its parent or past wrappers
    /// such as `env`, `timeout` or `mise exec`; otherwise the probe warns
    /// with the line for `$SHELL`, or every shell's line when `$SHELL` is
    /// none the hook supports.
    #[test]
    fn doctor_finds_the_hook_only_when_the_nearest_shell_is_the_hooked_one() {
        for ancestors in [
            &[(4242, "zsh"), (300, "systemd")][..],
            &[(4300, "env"), (4242, "bash"), (300, "systemd")],
            &[(4301, "timeout"), (4300, "mise"), (4242, "-zsh")],
        ] {
            let active = Probe::of_shell_hook(Some("4242"), &pids(ancestors), Some("/bin/zsh"));
            assert_eq!(active.outcome(), ProbeOutcome::Ok, "{ancestors:?}");
            assert_eq!(active.detail(), HOOK_ACTIVE);
            assert_eq!(active.check(), DoctorCheck::ShellHook);
        }

        for (exported, ancestors) in [
            (Some("4242"), &[(4243, "zsh"), (300, "systemd")][..]),
            (None, &[(4242, "zsh")]),
            (Some("4242"), &[]),
            (Some("4242"), &[(4242, "env")]),
            (Some("not a pid"), &[(4242, "zsh")]),
        ] {
            let probe = Probe::of_shell_hook(exported, &pids(ancestors), Some("/usr/bin/zsh"));
            assert_eq!(
                probe.outcome(),
                ProbeOutcome::Warn,
                "{exported:?} {ancestors:?}"
            );
            assert_eq!(
                probe.detail(),
                &format!("{HOOK_MISSING} {}", rc_line(HookShell::Zsh))
            );
        }

        let fish =
            Probe::of_shell_hook(None, &pids(&[(2, "fish")]), Some("/opt/homebrew/bin/fish"));
        assert!(
            fish.detail().ends_with("muster shell-init fish | source"),
            "{}",
            fish.detail()
        );

        for shell_path in [Some("/bin/tcsh"), None] {
            let unknown = Probe::of_shell_hook(None, &pids(&[(4242, "tcsh")]), shell_path);
            assert_eq!(unknown.outcome(), ProbeOutcome::Warn);
            for shell in HookShell::iter() {
                assert!(
                    unknown.detail().contains(&rc_line(shell)),
                    "{}",
                    unknown.detail()
                );
            }
        }
    }

    /// CR-3: a shell started inside the hooked one without the hook, as
    /// `bash --norc` is, inherits the exported pid but is the nearest
    /// shell, so doctor says the hook is not loaded there, under a wrapper
    /// or not.
    #[test]
    fn an_unhooked_shell_inside_a_hooked_one_is_not_hooked() {
        for ancestors in [
            &[(5000, "bash"), (4242, "bash"), (300, "systemd")][..],
            &[(5001, "env"), (5000, "bash"), (4242, "zsh")],
            &[(5000, "sh"), (4999, "timeout"), (4242, "bash")],
        ] {
            let probe = Probe::of_shell_hook(Some("4242"), &pids(ancestors), Some("/bin/bash"));
            assert_eq!(probe.outcome(), ProbeOutcome::Warn, "{ancestors:?}");
        }
    }
}
