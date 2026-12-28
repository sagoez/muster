//! The probe of what an older muster left behind.

use std::{
    fs,
    path::{Path, PathBuf},
};

use getset::CopyGetters;
use muster_domain::text::{ListForm, ValueList};
use muster_os::bounded_read::read_bounded;
use typed_builder::TypedBuilder;

use super::legacy_sockets::LegacySockets;
use crate::cli::diagnose::{doctor_check::DoctorCheck, probe::Probe, probes::DETAIL_SEPARATOR};

/// The legacy probe with nothing left over.
const NO_LEGACY_FILES: &str = "none left over";
/// What to do about legacy files.
const LEGACY_HINT: &str = "muster no longer reads them; delete them";
/// Between the separate findings of the legacy probe, whose own texts use
/// every other separator.
const ITEM_SEPARATOR: &str = " | ";
/// Files an older muster kept in the state directory.
const LEGACY_STATE_FILES: &[&str] = &["coordination.db", "agent-sessions.yml"];
/// Files an older muster kept in the config directory.
const LEGACY_CONFIG_FILES: &[&str] = &["settings.yml", "projects.yml"];

/// The plugin an older muster wrote under the XDG config root, also on macOS.
const OPENCODE_PLUGIN: &str = "opencode/plugins/muster.js";
/// The generated script was about 3 KiB plus the encoded executable path.
const PLUGIN_MAX_BYTES: u64 = 32 * 1024;
/// The old hook's export and the command it invoked identify it even if the binary moved.
const SESSION_EXPORT: &str = "export const MusterSession = async ({ client }) => {";
const CAPTURE_ARGS: &str = r#"["hook","capture","--provider","opencode"]"#;
const DEFAULT_EXPORT: &str = "export default";
/// OpenCode still loads this file even though muster dropped the capture command.
const OPENCODE_HINT: &str = "obsolete OpenCode hook. Move this file out of plugins/ and use \
    `muster mcp add opencode` for a replacement";

/// Where an older muster kept its files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, CopyGetters, TypedBuilder)]
#[getset(get_copy = "pub")]
pub struct LegacyFiles<'a> {
    /// The state directory, when there is one.
    state_dir: Option<&'a Path>,
    /// The config directory, when there is one.
    #[builder(default)]
    config_dir: Option<&'a Path>,
    /// The XDG root used by OpenCode, independent of muster's config directory.
    #[builder(default)]
    xdg_config: Option<&'a Path>,
}

impl LegacyFiles<'_> {
    /// Whether files this muster never reads are left over, and what is left
    /// in the folder an earlier muster bound holder sockets in, as
    /// [`LegacySockets`] tells it. Running holders' files are no warning, and
    /// are named whether or not anything else warns.
    pub fn probe(&self) -> Probe {
        let sockets = self
            .state_dir()
            .map(LegacySockets::read)
            .unwrap_or_else(|| Ok(LegacySockets::default()));
        let (sockets_warnings, running) = match sockets {
            Ok(sockets) => (sockets.warnings(), sockets.running_note()),
            Err(warning) => (vec![warning], None),
        };
        let warnings: Vec<String> = self
            .unread_files()
            .into_iter()
            .chain(self.opencode_hook())
            .chain(sockets_warnings)
            .collect();
        if warnings.is_empty() {
            return Probe::ok(
                DoctorCheck::OldFiles,
                running.unwrap_or_else(|| NO_LEGACY_FILES.to_string()),
            );
        }
        let findings: Vec<String> = warnings.into_iter().chain(running).collect();
        Probe::warn(DoctorCheck::OldFiles, findings.join(ITEM_SEPARATOR))
    }

    /// Ignore unrelated plugins with the same name and hooks already adapted to OpenCode.
    fn opencode_hook(&self) -> Option<String> {
        let path = self.xdg_config()?.join(OPENCODE_PLUGIN);
        let script = read_bounded(&path, PLUGIN_MAX_BYTES).ok()?;
        (script.lines().any(|line| line == SESSION_EXPORT)
            && script.contains(CAPTURE_ARGS)
            && !script.contains(DEFAULT_EXPORT))
        .then(|| format!("{}{DETAIL_SEPARATOR}{OPENCODE_HINT}", path.display()))
    }

    /// The files this muster never reads, with what to do about them.
    fn unread_files(&self) -> Option<String> {
        let left: Vec<PathBuf> = [
            (self.state_dir(), LEGACY_STATE_FILES),
            (self.config_dir(), LEGACY_CONFIG_FILES),
        ]
        .into_iter()
        .filter_map(|(dir, files)| dir.map(|dir| (dir, files)))
        .flat_map(|(dir, files)| files.iter().map(move |file| dir.join(file)))
        .filter(|path| fs::symlink_metadata(path).is_ok())
        .collect();
        (!left.is_empty()).then(|| {
            format!(
                "{}{DETAIL_SEPARATOR}{LEGACY_HINT}",
                ValueList::of_values(left.iter().map(|path| path.display()))
                    .written(ListForm::Commas)
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs::Permissions,
        os::unix::{
            fs::PermissionsExt,
            net::{UnixDatagram, UnixListener},
        },
        process,
        time::SystemTime,
    };

    use muster_domain::value::{CommandLine, Pid, ProcessName, ProjectRoot};
    use muster_holder::testing::test_stop;
    use muster_os::{
        private_dir::create_private_dir_all,
        test_scratch::{SHARED_DIR_MODE, short_scratch},
    };
    use muster_protocol::holder::{
        HolderDirs, HolderId, HolderRecord, RECORD_EXTENSION, SOCKET_EXTENSION, SPEC_EXTENSION,
        error_path_beside,
    };
    use tempfile::TempDir;

    use super::*;
    use crate::cli::{
        diagnose::{
            probe_outcome::ProbeOutcome,
            probes::{
                legacy_noun::LegacyNoun,
                legacy_sockets::{
                    LEGACY_RUNNING_NOTE, LEGACY_STRAY_HINT, LEGACY_SWEPT_HINT,
                    LEGACY_UNREADABLE_HINT,
                },
            },
        },
        failure::error_chain::CHAIN_SEPARATOR,
    };

    /// A file named like a socket an earlier muster's holder left, but not
    /// one.
    const LEFT_SOCKET: &str = "0f8e3a1c9b7d4e2f.sock";

    /// Prefix of a legacy test's scratch, short so its sockets fit.
    const SCRATCH_PREFIX: &str = "md-";

    /// The process every test holder record names.
    const RECORDED_PROCESS: &str = "api";

    /// The command every test holder record names.
    const RECORDED_COMMAND: &str = "true";

    /// Text no holder record parses from.
    const CORRUPT_RECORD: &[u8] = b"{not json";

    /// Files an older muster left are named for deletion.
    #[test]
    fn leftover_files_are_named() {
        let state = TempDir::new().unwrap();
        let config = TempDir::new().unwrap();
        let files = LegacyFiles::builder()
            .state_dir(Some(state.path()))
            .config_dir(Some(config.path()))
            .build();
        assert_eq!(files.probe().outcome(), ProbeOutcome::Ok);
        fs::write(state.path().join("coordination.db"), "").unwrap();
        fs::write(config.path().join("settings.yml"), "").unwrap();

        let probe = files.probe();
        assert_eq!(probe.outcome(), ProbeOutcome::Warn);
        assert!(probe.detail().contains("coordination.db"));
        assert!(probe.detail().contains("settings.yml"));
    }

    /// The folder in `state` an earlier muster bound holder sockets in,
    /// made private as that muster made it.
    fn legacy_folder(state: &Path) -> PathBuf {
        let folder = HolderDirs::legacy_sockets_of(state);
        create_private_dir_all(&folder).unwrap();
        folder
    }

    /// The socket in `folder` of holder `id`, as an earlier muster named it.
    fn legacy_socket(folder: &Path, id: &HolderId) -> PathBuf {
        folder.join(id.as_ref()).with_extension(SOCKET_EXTENSION)
    }

    /// Saves in `state` the record of holder `id` at `socket`, the test
    /// process standing in for it, so its pid is alive.
    fn save_own_record(state: &Path, id: HolderId, socket: PathBuf) {
        let own = Pid::try_new(process::id()).unwrap();
        HolderRecord::builder()
            .id(id)
            .project(ProjectRoot::try_new(state.to_path_buf()).unwrap())
            .process(ProcessName::try_new(RECORDED_PROCESS).unwrap())
            .command(CommandLine::try_new(RECORDED_COMMAND).unwrap())
            .stop(test_stop())
            .socket(socket)
            .holder_pid(own)
            .child_pid(own)
            .child_start_token(None)
            .log(state.join(RECORDED_PROCESS))
            .child_started_at(SystemTime::now())
            .build()
            .save(HolderDirs::placed(state).records())
            .unwrap();
    }

    /// An emptied old sockets folder, or one holding only the files of
    /// holders still serving, their socket and handover files alike, is
    /// fine: the service removes it at its first start after they exit, so
    /// nothing is asked of the user, and each is counted as running.
    #[test]
    fn an_old_sockets_folder_of_running_holders_is_no_warning() {
        let state = short_scratch(SCRATCH_PREFIX);
        let files = LegacyFiles::builder().state_dir(Some(state.path())).build();
        let folder = legacy_folder(state.path());
        assert_eq!(
            files.probe().outcome(),
            ProbeOutcome::Ok,
            "an emptied folder is no warning"
        );
        let id = HolderId::generate().unwrap();
        let socket = legacy_socket(&folder, &id);
        let _serving = UnixListener::bind(&socket).unwrap();
        fs::write(socket.with_extension(SPEC_EXTENSION), b"").unwrap();
        save_own_record(state.path(), id, socket);

        let probe = files.probe();

        assert_eq!(probe.outcome(), ProbeOutcome::Ok, "{}", probe.detail());
        assert!(
            probe.detail().contains(&format!(
                "{} {LEGACY_RUNNING_NOTE}",
                LegacyNoun::File.counted(2)
            )) && !probe.detail().contains(LEGACY_SWEPT_HINT),
            "{}",
            probe.detail()
        );
    }

    /// A socket whose record names a live pid that no longer accepts on
    /// it, as a reused pid's does, is an ended holder's, as adoption judges
    /// it; a socket whose record cannot be read is named as that, never as
    /// running. Running holders are still counted beside the warnings, each
    /// finding set apart.
    #[test]
    fn old_sockets_are_judged_by_the_adoption_rule() {
        let state = short_scratch(SCRATCH_PREFIX);
        let folder = legacy_folder(state.path());
        let running = HolderId::generate().unwrap();
        let running_socket = legacy_socket(&folder, &running);
        let _serving = UnixListener::bind(&running_socket).unwrap();
        save_own_record(state.path(), running, running_socket);
        let reused = HolderId::generate().unwrap();
        let reused_socket = legacy_socket(&folder, &reused);
        let _refusing = UnixDatagram::bind(&reused_socket).unwrap();
        save_own_record(state.path(), reused, reused_socket);
        let unreadable = HolderId::generate().unwrap();
        drop(UnixListener::bind(legacy_socket(&folder, &unreadable)).unwrap());
        let records = HolderDirs::placed(state.path()).records().clone();
        fs::write(
            records
                .join(unreadable.as_ref())
                .with_extension(RECORD_EXTENSION),
            CORRUPT_RECORD,
        )
        .unwrap();

        let probe = LegacyFiles::builder()
            .state_dir(Some(state.path()))
            .build()
            .probe();

        assert_eq!(probe.outcome(), ProbeOutcome::Warn);
        let shown = folder.display();
        let (one_file, one_socket) = (LegacyNoun::File.counted(1), LegacyNoun::Socket.counted(1));
        for finding in [
            format!("{shown}{CHAIN_SEPARATOR}{one_file} {LEGACY_SWEPT_HINT}"),
            format!("{shown}{CHAIN_SEPARATOR}{one_socket} {LEGACY_UNREADABLE_HINT}"),
            format!("{shown}{CHAIN_SEPARATOR}{one_file} {LEGACY_RUNNING_NOTE}"),
        ] {
            assert!(
                probe
                    .detail()
                    .split(ITEM_SEPARATOR)
                    .any(|item| item == finding),
                "{finding} in {}",
                probe.detail()
            );
        }
    }

    /// What ended holders left in the old sockets folder is named as what
    /// the next start removes; what no sweep removes is named to delete.
    #[test]
    fn leftovers_in_the_old_sockets_folder_say_who_removes_them() {
        let state = short_scratch(SCRATCH_PREFIX);
        let files = LegacyFiles::builder().state_dir(Some(state.path())).build();
        let folder = legacy_folder(state.path());
        let ended = legacy_socket(&folder, &HolderId::generate().unwrap());
        drop(UnixListener::bind(&ended).unwrap());
        fs::write(error_path_beside(&ended), b"").unwrap();

        let swept = files.probe();

        assert_eq!(swept.outcome(), ProbeOutcome::Warn);
        assert!(
            swept.detail().contains(&format!(
                "{} {LEGACY_SWEPT_HINT}",
                LegacyNoun::File.counted(2)
            )) && !swept.detail().contains(LEGACY_STRAY_HINT),
            "{}",
            swept.detail()
        );
        fs::write(folder.join(LEFT_SOCKET), b"").unwrap();

        let stray = files.probe();

        assert!(
            stray.detail().contains(LEFT_SOCKET) && stray.detail().contains(LEGACY_STRAY_HINT),
            "{}",
            stray.detail()
        );
    }

    /// An old sockets folder the service's sweep will not enter is reported
    /// with the refusal, which says what clears it, never as leftovers the
    /// service removes.
    #[test]
    fn an_old_sockets_folder_the_sweep_refuses_says_why() {
        let state = TempDir::new().unwrap();
        let folder = legacy_folder(state.path());
        fs::set_permissions(&folder, Permissions::from_mode(SHARED_DIR_MODE)).unwrap();

        let probe = LegacyFiles::builder()
            .state_dir(Some(state.path()))
            .build()
            .probe();

        assert_eq!(probe.outcome(), ProbeOutcome::Warn);
        assert!(
            probe
                .detail()
                .contains(&format!("chmod 700 {}", folder.display())),
            "{}",
            probe.detail()
        );
        assert!(
            !probe.detail().contains(LEGACY_SWEPT_HINT),
            "{}",
            probe.detail()
        );
    }
}
