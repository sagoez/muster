use getset::{CopyGetters, Getters};
use muster_domain::{port::StackEditLog, project::Project};
use muster_protocol::service::Notice;
use typed_builder::TypedBuilder;

use crate::{connect::service_access::ServiceAccess, failure::client_error::ClientError};

/// A project's notices read without starting the service: the stored ones,
/// and a running service's own when one runs.
#[derive(Debug, Clone, PartialEq, Getters, CopyGetters, TypedBuilder)]
pub struct NoticeLog {
    /// The notices, oldest first.
    #[getset(get = "pub")]
    notices: Vec<Notice>,
    /// Whether a service ran, so its live notices are among them.
    #[getset(get_copy = "pub")]
    service_running: bool,
}

impl NoticeLog {
    /// The agent edits `edits` keeps for `project`, with the recent notices of
    /// `project` and of the service when one already runs, oldest first. The
    /// service is never started.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when a running service does not answer, or the
    /// edit log cannot be read.
    pub fn stored(
        service: &dyn ServiceAccess,
        edits: &dyn StackEditLog,
        project: &Project,
    ) -> Result<Self, ClientError> {
        let live = service.running_notices(project.root())?;
        Ok(Self::builder()
            .service_running(live.is_some())
            .notices(Self::with_edits(live.unwrap_or_default(), edits, project)?)
            .build())
    }

    /// `notices` with the agent edits `edits` keeps for `project`, oldest first.
    ///
    /// # Errors
    /// Returns a [`ClientError`] when the edit log cannot be read.
    pub(crate) fn with_edits(
        mut notices: Vec<Notice>,
        edits: &dyn StackEditLog,
        project: &Project,
    ) -> Result<Vec<Notice>, ClientError> {
        notices.extend(
            edits
                .edits(project.root())?
                .iter()
                .map(|edit| Notice::for_edit(project.root(), edit)),
        );
        notices.sort_by_key(|notice| *notice.at());
        Ok(notices)
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, time::SystemTime};

    use muster_domain::{
        config::StackEdit,
        coordination::Author,
        port::StackStore,
        value::{ProcessName, ProjectRoot},
    };
    use muster_protocol::service::NoticeLevel;
    use muster_store::{
        SqliteStore,
        test_support::{fresh_store, spec},
    };
    use tempfile::TempDir;

    use super::*;
    use crate::connect::fake_service::FakeService;

    /// A store whose `shop` project had its `web` process removed by an
    /// agent, the edit that removal recorded, and the project.
    fn edited_project() -> (SqliteStore, TempDir, Project, StackEdit) {
        let (store, scratch) = fresh_store();
        let dir = scratch.path().join("shop");
        fs::create_dir_all(&dir).unwrap();
        let root = ProjectRoot::try_new(dir).unwrap();
        let registration = store
            .add_process(&root, &spec("web", "true"), &Author::human())
            .unwrap();
        let name = ProcessName::try_new("web").unwrap();
        let agent = Author::agent("claude");
        store.remove_process(&root, &name, &agent).unwrap();
        let edit = StackEdit::Removed {
            author: agent,
            name,
        };
        (store, scratch, registration.project().clone(), edit)
    }

    /// A notice raised long before any edit.
    fn earlier() -> Notice {
        Notice::builder()
            .at(SystemTime::UNIX_EPOCH)
            .project(None)
            .process(None)
            .level(NoticeLevel::Error)
            .message("old".to_string())
            .build()
    }

    /// An agent edit recorded while no service ran is shown among the
    /// service's notices, in time order, as a warning on its process.
    #[test]
    fn a_stored_edit_joins_the_service_notices_in_time_order() {
        let (store, _scratch, project, edit) = edited_project();

        let notices = NoticeLog::with_edits(vec![earlier()], &store, &project).unwrap();

        assert_eq!(notices.len(), 2);
        assert_eq!(notices[0], earlier());
        assert_eq!(notices[1].message(), &edit.to_string());
        assert_eq!(notices[1].project().as_ref(), Some(project.root()));
        assert_eq!(
            notices[1].process().as_ref().map(AsRef::as_ref),
            Some("web")
        );
        assert_eq!(*notices[1].level(), NoticeLevel::Warning);
    }

    /// The stored notices are read with no service running and none started,
    /// and a running service's own join them.
    #[test]
    fn stored_notices_never_start_the_service() {
        let (store, _scratch, project, edit) = edited_project();

        let stopped = FakeService::default();
        let running = FakeService::running(vec![earlier()]);
        let idle = NoticeLog::stored(&stopped, &store, &project).unwrap();
        let live = NoticeLog::stored(&running, &store, &project).unwrap();

        assert_eq!(stopped.connects() + running.connects(), 0);
        assert!(!idle.service_running());
        let idle_messages: Vec<&String> = idle.notices().iter().map(Notice::message).collect();
        assert_eq!(idle_messages, [&edit.to_string()]);
        assert!(live.service_running());
        assert_eq!(live.notices().len(), 2);
        assert_eq!(live.notices()[0], earlier());
    }
}
