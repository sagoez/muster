use std::cmp::Ordering;

use muster_client::{RunningService, ServiceStatus};

use super::notice_line::PROJECT_LABEL;
use crate::cli::{
    command_line::CommandName,
    rows::{report::Report, row::Row, row_kind::RowKind},
    status::Title,
};

/// Start of the line saying the service runs, before its version.
const SERVICE_RUNNING: &str = "running, version";
/// What happens to an older service.
const SERVICE_REPLACED_HINT: &str =
    "the next muster command replaces the service, and every process keeps running";
/// What happens with a newer service.
const SERVICE_NEWER_HINT: &str =
    "older than the service, so its commands are refused; run the newer muster";
/// `service status` when no service runs.
const SERVICE_NOT_RUNNING: &str = "not running; the next muster command starts it";
/// Label of the service socket row.
const SOCKET_LABEL: &str = "socket";
/// Label of the service log row.
const LOG_LABEL: &str = "log";
/// Label of the service binary row.
const BINARY_LABEL: &str = "binary";

impl From<&ServiceStatus> for Report {
    /// The human `muster service status` report.
    fn from(status: &ServiceStatus) -> Self {
        let mut rows = Vec::new();
        match status.version() {
            Some(version) => {
                rows.push(Row::unlabeled(
                    RowKind::Ok,
                    format!("{SERVICE_RUNNING} {version}"),
                ));
                let running = RunningService::builder()
                    .version(Some(version.clone()))
                    .binary(status.binary().clone())
                    .build();
                let hint = match running.compared_with(status.client_version()) {
                    Ordering::Greater => Some(SERVICE_REPLACED_HINT),
                    Ordering::Less => Some(SERVICE_NEWER_HINT),
                    Ordering::Equal => None,
                };
                rows.extend(hint.map(|hint| {
                    Row::unlabeled(
                        RowKind::Hint,
                        format!("this muster is version {}; {hint}", status.client_version()),
                    )
                }));
            },
            None => rows.push(Row::unlabeled(RowKind::Hint, SERVICE_NOT_RUNNING)),
        }
        let paths = status
            .binary()
            .iter()
            .map(|binary| (BINARY_LABEL, binary))
            .chain([(SOCKET_LABEL, status.socket()), (LOG_LABEL, status.log())])
            .chain(
                status
                    .projects()
                    .iter()
                    .map(|project| (PROJECT_LABEL, project)),
            );
        rows.extend(
            paths.map(|(label, path)| Row::labeled(RowKind::Ok, label, path.display().to_string())),
        );
        Self::new(Title::without_project(CommandName::Service), rows)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// `service status` says whether this muster would replace the service
    /// or is refused by it.
    #[test]
    fn the_service_status_names_an_older_or_newer_client() {
        let status = |version: &str| {
            ServiceStatus::builder()
                .running(true)
                .version(Some(version.parse().unwrap()))
                .binary(Some(PathBuf::from("/usr/bin/muster")))
                .client_version("0.9.1".parse().unwrap())
                .socket(PathBuf::from("/s/service.sock"))
                .log(PathBuf::from("/s/service.log"))
                .projects(vec![])
                .build()
        };

        assert!(
            Report::from(&status("0.9.0"))
                .plain()
                .contains(SERVICE_REPLACED_HINT)
        );
        assert!(
            Report::from(&status("0.10.0"))
                .plain()
                .contains(SERVICE_NEWER_HINT)
        );
        assert!(
            !Report::from(&status("0.9.1"))
                .plain()
                .contains("this muster")
        );
    }
}
