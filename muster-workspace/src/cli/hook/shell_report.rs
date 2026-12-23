//! `muster __shell-report`: what a shell's hook runs, detached, at every
//! prompt. It tells the service which project the shell is in, starting the
//! service only when that is a project, and leaves what the service answers
//! for the hook to print at the next prompt.

use std::path::Path;

use muster_client::{Asked, ClientError};
use muster_domain::{
    occupancy::{ReportStamp, ShellRecord},
    value::{EpochNanos, Pid},
};
use muster_os::clock::nanos_now;
use muster_protocol::service::{LaunchEnvironment, ServiceRequest, ServiceResponse};
use typed_builder::TypedBuilder;

use crate::cli::{
    command_line::cli_ports::CliPorts,
    hook::{shell_note_text::NoteText, shell_report_skip::ShellReportSkip},
};

/// What a shell's hook reports at one prompt.
#[derive(Clone, Copy, Debug, TypedBuilder)]
pub struct ShellReport<'a> {
    /// The shell's pid.
    pid: Pid,
    /// The hook load and prompt it reports at.
    stamp: ReportStamp,
    /// When it arrived in its folder, when its hook could read its clock.
    arrived: Option<EpochNanos>,
    /// The folder it is in.
    cwd: &'a Path,
}

impl ShellReport<'_> {
    /// Reports the shell, sending its environment only when it walked into
    /// its project rather than had it registered around it. The record is
    /// written once the service, started when needed, has answered; a report
    /// that fails writes nothing. It never prints.
    ///
    /// # Errors
    /// Returns the [`ShellReportSkip`] saying why nothing was written: the
    /// state directory is another user's or cannot be made, the pid is no
    /// live shell, a report as new is stored, or the database, service or
    /// shell files failed.
    pub fn send(self, ports: &dyn CliPorts) -> Result<(), ShellReportSkip> {
        if !ports.claim_state_dir() {
            return Err(ShellReportSkip::NotOwnState);
        }
        let shells = ports.shell_registry()?;
        let shell = shells
            .identify(self.pid)
            .ok_or(ShellReportSkip::UnknownShell(self.pid))?;
        let previous = shells.record(&shell);
        if previous
            .as_ref()
            .is_some_and(|stored| !self.stamp.supersedes(stored.stamp()))
        {
            return Err(ShellReportSkip::Stale);
        }
        let arrived = self
            .arrived
            .unwrap_or_else(|| self.arrival(previous.as_ref()));
        let (project, around) = match ports.existing_state()?.current() {
            Some(state) => match state.registered_project_containing(self.cwd)? {
                Some(found) => (
                    Some(found.project().root().clone()),
                    found.registered_after(arrived),
                ),
                None => (None, false),
            },
            None => (None, false),
        };
        let in_project = project.is_some();
        let record = ShellRecord::builder()
            .shell(shell)
            .stamp(self.stamp)
            .folder(self.cwd.to_path_buf())
            .arrived(arrived)
            .project(project)
            .build()
            .following(previous.as_ref(), around);
        let request = ServiceRequest::ShellReport {
            environment: record
                .may_enter(previous.as_ref(), around)
                .then(LaunchEnvironment::current),
            record: record.clone(),
        };
        let service = ports.service();
        let answer = match service.ask_if_running(&request)? {
            Asked::Answered(answer) => answer,
            Asked::Absent if !in_project => {
                shells.save_if_newer(&record)?;
                match service.ask_if_running(&request)? {
                    Asked::Answered(answer) => answer,
                    Asked::Absent => return Ok(()),
                    Asked::OtherVersion(_) | Asked::Starting => {
                        service.connect()?.send(&request)?
                    },
                }
            },
            Asked::Absent | Asked::OtherVersion(_) | Asked::Starting => {
                service.connect()?.send(&request)?
            },
        };
        let ServiceResponse::ShellNotes(notes) = answer else {
            return Err(ClientError::UnexpectedAnswer((&answer).into()).into());
        };
        shells.deliver(&shell, self.stamp, &NoteText::lines(&notes))?;
        shells.save_if_newer(&record)?;
        Ok(())
    }

    /// When a shell whose hook could not read its own clock arrived in its
    /// folder: as `previous`, its last stored report, says when that was made
    /// from the same folder, else now.
    fn arrival(self, previous: Option<&ShellRecord>) -> EpochNanos {
        previous
            .filter(|previous| previous.folder() == self.cwd)
            .map_or_else(nanos_now, |previous| *previous.arrived())
    }
}

#[cfg(test)]
mod tests {
    #[cfg(not(target_os = "macos"))]
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt as _};
    use std::{
        fs,
        path::PathBuf,
        process::{self, Command},
    };

    use muster_client::{RunningService, fake_service::FakeService, served_service::ServedService};
    use muster_domain::{
        config::ImportMode,
        occupancy::{ShellId, testing::stamp},
        port::StackStore,
        value::{ProcessName, ProjectName, ProjectRoot},
    };
    use muster_protocol::service::ShellNote;
    use muster_store::test_support::{database, fresh_store, spec};
    use rusqlite::Connection;
    use rustix::process::geteuid;
    use tempfile::TempDir;

    use super::{super::shell_registration::ShellRegistration, *};
    use crate::cli::command_line::fake_ports::FakePorts;

    /// Suffix of a note file.
    const NOTE_SUFFIX: &str = ".note";
    /// The hook load the tests report from.
    const LOAD: u64 = 3;

    /// The pid of this test, a live process to report as a shell.
    fn this_shell() -> Pid {
        Pid::try_new(process::id()).unwrap()
    }

    /// The stamp of prompt `n` of [`LOAD`].
    fn seq(n: u64) -> ReportStamp {
        stamp(LOAD, n)
    }

    /// Ports over a fresh database holding the project `shop` with one
    /// process, reaching `service`; the project's folder, and the scratch
    /// directory holding both.
    fn shop_ports(service: FakeService) -> (FakePorts, PathBuf, TempDir) {
        let (store, scratch) = fresh_store();
        let folder = scratch.path().canonicalize().unwrap().join("shop");
        fs::create_dir_all(&folder).unwrap();
        store
            .import(
                &ProjectRoot::try_new(folder.clone()).unwrap(),
                &[spec("api", "true")],
                ImportMode::Strict,
            )
            .unwrap();
        (FakePorts::with_service(store, service), folder, scratch)
    }

    /// The shell this test runs as, as the ports' shell files identify it.
    fn identified(ports: &FakePorts) -> ShellId {
        ports
            .shell_registry()
            .unwrap()
            .identify(this_shell())
            .unwrap()
    }

    /// The record kept for this test's shell.
    fn record(ports: &FakePorts) -> Option<ShellRecord> {
        let shells = ports.shell_registry().unwrap();
        shells.record(&shells.identify(this_shell()).unwrap())
    }

    /// Whether each report the service was asked sent the environment, so
    /// may enter its project.
    fn entering(ports: &FakePorts) -> Vec<bool> {
        ports
            .fake_service()
            .asked()
            .iter()
            .map(|request| {
                matches!(request, ServiceRequest::ShellReport {
                    environment: Some(_),
                    ..
                })
            })
            .collect()
    }

    /// The text of every note left for the hook, in name order.
    fn notes(ports: &FakePorts) -> Vec<String> {
        let dir = ports.shell_registry().unwrap().notes_dir();
        let Ok(entries) = fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut paths: Vec<PathBuf> = entries
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.to_string_lossy().ends_with(NOTE_SUFFIX))
            .collect();
        paths.sort();
        paths
            .iter()
            .map(|path| fs::read_to_string(path).unwrap())
            .collect()
    }

    /// The note the service answers when entering `shop` started `api`.
    fn started() -> ServiceResponse {
        ServiceResponse::ShellNotes(vec![ShellNote::Started {
            project: ProjectName::try_new("shop").unwrap(),
            names: vec![ProcessName::try_new("api").unwrap()],
        }])
    }

    /// Outside every project, with no service running, the service is asked
    /// whether it runs, before and after the record is written, never
    /// started, and only the record is written.
    #[test]
    fn outside_any_project_with_no_service_only_the_record_is_written() {
        let (ports, _shop, scratch) = shop_ports(FakeService::default());
        let arrived = nanos_now();

        ShellReport::builder()
            .pid(this_shell())
            .stamp(seq(1))
            .arrived(Some(arrived))
            .cwd(scratch.path())
            .build()
            .send(&ports)
            .unwrap();

        let service = ports.fake_service();
        assert_eq!(service.asked().len(), 2);
        assert_eq!(service.connects(), 0);
        assert_eq!(
            record(&ports),
            Some(
                ShellRecord::builder()
                    .shell(identified(&ports))
                    .stamp(seq(1))
                    .folder(scratch.path().to_path_buf())
                    .arrived(arrived)
                    .project(None)
                    .build()
            )
        );
        assert!(notes(&ports).is_empty());
    }

    /// Inside a project, with no service running, the service is started
    /// and told, its notes are left for the hook, and the record names the
    /// project.
    #[test]
    fn inside_a_project_with_no_service_the_service_is_started_and_notes_delivered() {
        let served = ServedService::answering(started());
        let (ports, shop, _scratch) = shop_ports(FakeService::default().starting(&served));
        let inside = shop.join("src");
        fs::create_dir_all(&inside).unwrap();

        ShellReport::builder()
            .pid(this_shell())
            .stamp(seq(4))
            .arrived(Some(nanos_now()))
            .cwd(&inside)
            .build()
            .send(&ports)
            .unwrap();

        let root = ProjectRoot::try_new(shop).unwrap();
        assert_eq!(ports.fake_service().connects(), 1);
        let told = served.asked();
        assert!(
            matches!(&told[..], [ServiceRequest::ShellReport { record, .. }]
                if *record.shell() == identified(&ports)
                    && *record.stamp() == seq(4)
                    && record.project().as_ref() == Some(&root)),
            "{told:?}"
        );
        assert_eq!(notes(&ports), vec!["muster: shop: starting api\n"]);
        assert_eq!(
            record(&ports).and_then(|record| record.project().clone()),
            Some(root)
        );
    }

    /// A running service is told without a connection, and its notes and
    /// the record are written.
    #[test]
    fn a_running_service_is_told_without_starting_one() {
        let (ports, shop, _scratch) = shop_ports(FakeService::default().answering(started()));

        ShellReport::builder()
            .pid(this_shell())
            .stamp(seq(2))
            .arrived(Some(nanos_now()))
            .cwd(&shop)
            .build()
            .send(&ports)
            .unwrap();

        assert_eq!(ports.fake_service().asked().len(), 1);
        assert_eq!(ports.fake_service().connects(), 0);
        assert_eq!(notes(&ports), vec!["muster: shop: starting api\n"]);
        assert_eq!(record(&ports).map(|record| *record.stamp()), Some(seq(2)));
    }

    /// CR-4: a leave reported while a service of another version runs
    /// replaces it, as an entering would, so the new service hears it.
    #[test]
    fn a_leave_replaces_a_service_of_another_version() {
        let served = ServedService::answering(ServiceResponse::ShellNotes(Vec::new()));
        let (ports, _shop, scratch) = shop_ports(
            FakeService::default()
                .asked_in_turn(vec![Asked::OtherVersion(
                    RunningService::builder().version(None).binary(None).build(),
                )])
                .starting(&served),
        );

        ShellReport::builder()
            .pid(this_shell())
            .stamp(seq(1))
            .arrived(Some(nanos_now()))
            .cwd(scratch.path())
            .build()
            .send(&ports)
            .unwrap();

        assert_eq!(ports.fake_service().connects(), 1);
        let told = served.asked();
        assert!(
            matches!(&told[..], [ServiceRequest::ShellReport { record, .. }]
                if record.project().is_none()),
            "{told:?}"
        );
        assert_eq!(record(&ports).map(|record| *record.stamp()), Some(seq(1)));
    }

    /// Correctness M5: a leave reported while another client starts the
    /// service waits for it and tells it, whether the start was under way
    /// when asked or began between the record's write and the second ask.
    #[test]
    fn a_leave_while_a_service_starts_is_told_once_it_runs() {
        let no_notes = ServiceResponse::ShellNotes(Vec::new());
        for (asks, started) in [
            (vec![Asked::Starting], 1),
            (vec![Asked::Absent, Asked::Starting], 1),
            (vec![Asked::Absent, Asked::Answered(no_notes.clone())], 0),
        ] {
            let served = ServedService::answering(no_notes.clone());
            let (ports, _shop, scratch) = shop_ports(
                FakeService::default()
                    .asked_in_turn(asks.clone())
                    .starting(&served),
            );

            ShellReport::builder()
                .pid(this_shell())
                .stamp(seq(1))
                .arrived(Some(nanos_now()))
                .cwd(scratch.path())
                .build()
                .send(&ports)
                .unwrap();

            let service = ports.fake_service();
            assert_eq!(service.asked().len(), asks.len(), "{asks:?}");
            assert_eq!(service.connects(), started, "{asks:?}");
            assert_eq!(served.asked().len(), started, "{asks:?}");
            assert_eq!(
                record(&ports).map(|record| *record.stamp()),
                Some(seq(1)),
                "{asks:?}"
            );
        }
    }

    /// A service that cannot be started, or that refuses the report,
    /// leaves no record and no note, so the next prompt reports again.
    #[test]
    fn a_failed_delivery_writes_neither_record_nor_notes() {
        let (unreachable, shop, _scratch) = shop_ports(FakeService::default());

        assert!(matches!(
            ShellReport::builder()
                .pid(this_shell())
                .stamp(seq(1))
                .arrived(Some(nanos_now()))
                .cwd(&shop)
                .build()
                .send(&unreachable),
            Err(ShellReportSkip::Service(_))
        ));
        assert_eq!(unreachable.fake_service().connects(), 1);
        assert_eq!(record(&unreachable), None);
        assert!(notes(&unreachable).is_empty());

        let (refusing, shop, _scratch) =
            shop_ports(FakeService::default().answering(ServiceResponse::Ok));

        assert!(matches!(
            ShellReport::builder()
                .pid(this_shell())
                .stamp(seq(1))
                .arrived(Some(nanos_now()))
                .cwd(&shop)
                .build()
                .send(&refusing),
            Err(ShellReportSkip::Service(ClientError::UnexpectedAnswer(_)))
        ));
        assert_eq!(record(&refusing), None);
        assert!(notes(&refusing).is_empty());
    }

    /// A report no newer than the stored one is dropped before the service
    /// is asked or started.
    #[test]
    fn a_stale_seq_never_contacts_the_service() {
        let (ports, shop, _scratch) = shop_ports(FakeService::default());
        ports
            .shell_registry()
            .unwrap()
            .save_if_newer(
                &ShellRecord::builder()
                    .shell(identified(&ports))
                    .stamp(seq(5))
                    .folder(shop.clone())
                    .arrived(nanos_now())
                    .build(),
            )
            .unwrap();

        for stale in [seq(5), seq(3)] {
            assert!(matches!(
                ShellReport::builder()
                    .pid(this_shell())
                    .stamp(stale)
                    .arrived(Some(nanos_now()))
                    .cwd(&shop)
                    .build()
                    .send(&ports),
                Err(ShellReportSkip::Stale)
            ));
        }

        assert!(ports.fake_service().asked().is_empty());
        assert_eq!(ports.fake_service().connects(), 0);
        assert_eq!(record(&ports).map(|record| *record.stamp()), Some(seq(5)));
    }

    /// A shell that `exec`s itself loads the hook again and counts from
    /// one: that report is newer than every report of the load before, so
    /// it is told and recorded.
    #[test]
    fn a_report_of_a_new_hook_load_is_told_whatever_its_seq() {
        let (ports, shop, _scratch) = shop_ports(FakeService::default().answering(started()));
        ports
            .shell_registry()
            .unwrap()
            .save_if_newer(
                &ShellRecord::builder()
                    .shell(identified(&ports))
                    .stamp(stamp(LOAD, 500))
                    .folder(shop.clone())
                    .arrived(nanos_now())
                    .build(),
            )
            .unwrap();

        ShellReport::builder()
            .pid(this_shell())
            .stamp(stamp(LOAD + 1, 1))
            .arrived(Some(nanos_now()))
            .cwd(&shop)
            .build()
            .send(&ports)
            .unwrap();

        assert_eq!(ports.fake_service().asked().len(), 1);
        assert_eq!(
            record(&ports).map(|record| *record.stamp()),
            Some(stamp(LOAD + 1, 1))
        );
        assert_eq!(notes(&ports), vec!["muster: shop: starting api\n"]);
    }

    /// CR-6: the exported environment goes only with a report whose project
    /// differs from the stored record, which may enter it; a prompt that
    /// stays, or leaves for no project, sends none.
    #[test]
    fn the_environment_is_sent_only_with_a_report_that_may_enter() {
        let (ports, shop, scratch) = shop_ports(FakeService::default().answering(started()));

        for (seq, folder) in [(1, &shop), (2, &shop), (3, &scratch.path().to_path_buf())] {
            ShellReport::builder()
                .pid(this_shell())
                .stamp(stamp(LOAD, seq))
                .arrived(Some(nanos_now()))
                .cwd(folder)
                .build()
                .send(&ports)
                .unwrap();
        }

        let sent: Vec<bool> = ports
            .fake_service()
            .asked()
            .iter()
            .map(|request| {
                matches!(request, ServiceRequest::ShellReport {
                    environment: Some(_),
                    ..
                })
            })
            .collect();
        assert_eq!(sent, [true, false, false]);
    }

    /// Correctness M1: a project registered around a shell, at its root or
    /// nested in the project the shell was in, is told with no environment,
    /// so nothing starts; the nested one holds the outer project.
    #[test]
    fn a_project_registered_around_the_shell_is_told_as_no_entering() {
        let (ports, shop, _scratch) = shop_ports(FakeService::default().answering(started()));
        let admin = shop.join("admin");
        fs::create_dir_all(&admin).unwrap();
        let shop_root = ProjectRoot::try_new(shop).unwrap();
        let admin_root = ProjectRoot::try_new(admin.clone()).unwrap();

        ShellReport::builder()
            .pid(this_shell())
            .stamp(seq(1))
            .arrived(Some(nanos_now()))
            .cwd(&admin)
            .build()
            .send(&ports)
            .unwrap();
        ports
            .store()
            .import(&admin_root, &[spec("panel", "true")], ImportMode::Strict)
            .unwrap();
        ShellReport::builder()
            .pid(this_shell())
            .stamp(seq(2))
            .arrived(Some(nanos_now()))
            .cwd(&admin)
            .build()
            .send(&ports)
            .unwrap();

        let asked = ports.fake_service().asked();
        let [
            ServiceRequest::ShellReport {
                record: walked,
                environment: Some(_),
            },
            ServiceRequest::ShellReport {
                record: registered,
                environment: None,
            },
        ] = &asked[..]
        else {
            panic!("an entering, then a registration: {asked:?}");
        };
        assert_eq!(walked.project().as_ref(), Some(&shop_root));
        assert_eq!(registered.project().as_ref(), Some(&admin_root));
        assert_eq!(registered.held(), &[shop_root]);
        assert_eq!(record(&ports).as_ref(), Some(registered));
    }

    /// A report from a folder the shell arrived in before it was
    /// registered, as `cd fresh` then `muster add` before the move's report
    /// read the projects, is told with no environment, so nothing starts;
    /// one that arrived after the registration walked in and may enter.
    #[test]
    fn a_project_registered_after_the_shell_arrived_is_not_entered() {
        let (ports, shop, scratch) = shop_ports(FakeService::default().answering(started()));
        let fresh = scratch.path().canonicalize().unwrap().join("fresh");
        fs::create_dir_all(&fresh).unwrap();
        ShellReport::builder()
            .pid(this_shell())
            .stamp(seq(1))
            .arrived(Some(nanos_now()))
            .cwd(&shop)
            .build()
            .send(&ports)
            .unwrap();

        let arrived = nanos_now();
        ports
            .store()
            .import(
                &ProjectRoot::try_new(fresh.clone()).unwrap(),
                &[spec("dev", "true")],
                ImportMode::Strict,
            )
            .unwrap();
        ShellReport::builder()
            .pid(this_shell())
            .stamp(seq(2))
            .arrived(Some(arrived))
            .cwd(&fresh)
            .build()
            .send(&ports)
            .unwrap();
        ShellReport::builder()
            .pid(this_shell())
            .stamp(seq(3))
            .arrived(Some(nanos_now()))
            .cwd(&shop)
            .build()
            .send(&ports)
            .unwrap();
        ShellReport::builder()
            .pid(this_shell())
            .stamp(seq(4))
            .arrived(Some(nanos_now()))
            .cwd(&fresh)
            .build()
            .send(&ports)
            .unwrap();

        assert_eq!(entering(&ports), [true, false, true, true]);
    }

    /// R-I1: a project registered from inside it, straight from the hooked
    /// shell, as `cd fresh && muster add` does on one line, is not entered
    /// by that shell, though its first prompt there comes after the
    /// registration; leaving and coming back enters it. One the same shell
    /// registered from elsewhere, as `muster -p ../other add` does, is
    /// entered on the first walk in.
    #[test]
    fn a_project_registered_from_inside_it_is_not_entered_until_the_shell_leaves() {
        let (mut ports, _shop, scratch) = shop_ports(FakeService::default().answering(started()));
        let home = scratch.path().canonicalize().unwrap();
        let (fresh, other) = (home.join("fresh"), home.join("other"));
        ShellReport::builder()
            .pid(this_shell())
            .stamp(seq(1))
            .arrived(Some(nanos_now()))
            .cwd(&home)
            .build()
            .send(&ports)
            .unwrap();
        for (folder, shell_in) in [(&fresh, &fresh), (&other, &home)] {
            fs::create_dir_all(folder).unwrap();
            let root = ProjectRoot::try_new(folder.clone()).unwrap();
            ports
                .store()
                .import(&root, &[spec("dev", "true")], ImportMode::Strict)
                .unwrap();
            ports = ports.hooked_from(this_shell(), shell_in);
            ShellRegistration::builder()
                .root(&root)
                .cwd(shell_in)
                .build()
                .name_in_hooked_shell(&ports);
        }

        for (n, folder) in [(2, &fresh), (3, &home), (4, &fresh), (5, &other)] {
            ShellReport::builder()
                .pid(this_shell())
                .stamp(seq(n))
                .arrived(Some(nanos_now()))
                .cwd(folder)
                .build()
                .send(&ports)
                .unwrap();
        }

        assert_eq!(entering(&ports), [false, false, false, true, true]);
    }

    /// CR-4: a project whose registration time does not read is reported
    /// as any other, exempting no shell from entering it.
    #[test]
    fn a_project_with_an_unreadable_registration_time_is_still_reported() {
        let (ports, shop, scratch) = shop_ports(FakeService::default().answering(started()));
        Connection::open(database(&scratch))
            .unwrap()
            .execute("UPDATE projects SET registered_ns = 'soon'", [])
            .unwrap();

        ShellReport::builder()
            .pid(this_shell())
            .stamp(seq(1))
            .arrived(Some(EpochNanos::new(0)))
            .cwd(&shop)
            .build()
            .send(&ports)
            .unwrap();

        assert_eq!(entering(&ports), [true]);
        assert_eq!(record(&ports).map(|record| *record.stamp()), Some(seq(1)));
    }

    /// CR-6: a report with no arrival time keeps the one of the shell's last
    /// report from the same folder, and takes its own start in a new folder.
    #[test]
    fn a_report_without_an_arrival_keeps_the_one_of_its_folder() {
        let (ports, shop, scratch) = shop_ports(FakeService::default().answering(started()));
        let arrived = nanos_now();

        ShellReport::builder()
            .pid(this_shell())
            .stamp(seq(1))
            .arrived(Some(arrived))
            .cwd(&shop)
            .build()
            .send(&ports)
            .unwrap();
        ShellReport::builder()
            .pid(this_shell())
            .stamp(seq(2))
            .arrived(None)
            .cwd(&shop)
            .build()
            .send(&ports)
            .unwrap();
        assert_eq!(
            record(&ports).map(|record| *record.arrived()),
            Some(arrived)
        );

        let moved = nanos_now();
        ShellReport::builder()
            .pid(this_shell())
            .stamp(seq(3))
            .arrived(None)
            .cwd(scratch.path())
            .build()
            .send(&ports)
            .unwrap();
        let since = record(&ports).map(|record| *record.arrived()).unwrap();
        assert!(since >= moved, "{since} before {moved}");
    }

    /// A report run as a user that does not own the state directory, as in
    /// a root shell that kept this user's home, opens and writes nothing
    /// there: no database read, no service asked, no shells folder made.
    #[test]
    fn a_report_as_another_user_touches_nothing() {
        let (ports, shop, _scratch) = shop_ports(FakeService::default().answering(started()));
        let ports = ports.running_as(geteuid().as_raw() + 1);
        let shells_dir = ports.shell_registry().unwrap().notes_dir();

        assert!(matches!(
            ShellReport::builder()
                .pid(this_shell())
                .stamp(seq(1))
                .arrived(Some(nanos_now()))
                .cwd(&shop)
                .build()
                .send(&ports),
            Err(ShellReportSkip::NotOwnState)
        ));

        assert!(ports.fake_service().asked().is_empty());
        assert_eq!(ports.fake_service().connects(), 0);
        assert!(!shells_dir.exists(), "no shells folder is made");
    }

    /// CR-6: on a fresh install the first report makes the state directory
    /// and keeps the record, so a project registered around the open shell
    /// afterwards is told with no environment and starts nothing.
    #[test]
    fn registration_around_an_open_shell_on_a_fresh_install_starts_nothing() {
        let (store, scratch) = fresh_store();
        let no_notes = ServiceResponse::ShellNotes(Vec::new());
        let ports = FakePorts::with_service(store, FakeService::default().answering(no_notes))
            .fresh_install();
        let folder = scratch.path().canonicalize().unwrap().join("shop");
        fs::create_dir_all(&folder).unwrap();

        ShellReport::builder()
            .pid(this_shell())
            .stamp(seq(1))
            .arrived(Some(nanos_now()))
            .cwd(&folder)
            .build()
            .send(&ports)
            .unwrap();
        assert!(ports.state_dir().is_dir(), "the state directory is made");
        assert_eq!(record(&ports).map(|record| *record.stamp()), Some(seq(1)));

        ports
            .store()
            .import(
                &ProjectRoot::try_new(folder.clone()).unwrap(),
                &[spec("api", "true")],
                ImportMode::Strict,
            )
            .unwrap();
        ShellReport::builder()
            .pid(this_shell())
            .stamp(seq(2))
            .arrived(Some(nanos_now()))
            .cwd(&folder)
            .build()
            .send(&ports)
            .unwrap();

        let asked = ports.fake_service().asked();
        assert!(
            matches!(&asked[..], [.., ServiceRequest::ShellReport {
                record,
                environment: None,
            }] if record.project().is_some()),
            "a registration, not an entering: {asked:?}"
        );
    }

    /// CR-6: with no state directory and a parent another user owns, the
    /// report makes and writes nothing.
    #[test]
    fn a_fresh_install_under_another_user_s_parent_makes_nothing() {
        let (ports, shop, _scratch) = shop_ports(FakeService::default().answering(started()));
        let ports = ports.fresh_install().running_as(geteuid().as_raw() + 1);

        assert!(matches!(
            ShellReport::builder()
                .pid(this_shell())
                .stamp(seq(1))
                .arrived(Some(nanos_now()))
                .cwd(&shop)
                .build()
                .send(&ports),
            Err(ShellReportSkip::NotOwnState)
        ));

        assert!(!ports.state_dir().exists());
        assert!(ports.fake_service().asked().is_empty());
    }

    /// S-M1: a shell that moves from a project into a folder whose name is
    /// not UTF-8 reports the leave, which travels as JSON, and its record
    /// keeps that folder whole. macOS file systems refuse such a name, so
    /// there is no such folder to leave into there.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_leave_into_a_folder_that_is_not_utf8_is_reported_and_kept() {
        let (ports, shop, scratch) = shop_ports(FakeService::default().answering(started()));
        let odd = scratch.path().join(OsStr::from_bytes(b"bad\xffdir"));
        fs::create_dir_all(&odd).unwrap();

        ShellReport::builder()
            .pid(this_shell())
            .stamp(seq(1))
            .arrived(Some(nanos_now()))
            .cwd(&shop)
            .build()
            .send(&ports)
            .unwrap();
        ShellReport::builder()
            .pid(this_shell())
            .stamp(seq(2))
            .arrived(Some(nanos_now()))
            .cwd(&odd)
            .build()
            .send(&ports)
            .unwrap();

        let asked = ports.fake_service().asked();
        let Some(leave @ ServiceRequest::ShellReport { record: told, .. }) = asked.last() else {
            panic!("a report: {asked:?}");
        };
        assert_eq!(told.project(), &None);
        let json = serde_json::to_string(leave).unwrap();
        assert_eq!(
            &serde_json::from_str::<ServiceRequest>(&json).unwrap(),
            leave
        );
        let stored = record(&ports).unwrap();
        assert_eq!(stored.folder(), &odd);
        assert_eq!(stored.project(), &None);
    }

    /// A pid no process runs as is no shell: nothing is asked or written.
    #[test]
    fn an_unknown_pid_does_nothing() {
        let (ports, shop, _scratch) = shop_ports(FakeService::default());
        let mut child = Command::new("true").spawn().unwrap();
        let gone = Pid::try_new(child.id()).unwrap();
        child.wait().unwrap();

        assert!(matches!(
            ShellReport::builder()
                .pid(gone)
                .stamp(seq(1))
                .arrived(Some(nanos_now()))
                .cwd(&shop)
                .build()
                .send(&ports),
            Err(ShellReportSkip::UnknownShell(pid)) if pid == gone
        ));

        assert!(ports.fake_service().asked().is_empty());
        assert_eq!(ports.fake_service().connects(), 0);
        let shells = ports.shell_registry().unwrap();
        assert!(shells.records().is_empty());
        assert!(notes(&ports).is_empty());
    }
}
