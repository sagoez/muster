use muster_client::ServiceClient;
use muster_domain::{
    project::Project,
    value::{ProcessName, printable},
};
use muster_protocol::service::{Notice, NoticeLevel, ProcessStatus};
use typed_builder::TypedBuilder;

use super::{failure_reason::FailureReason, line_fit::LineFit, run_output::RunOutput};

/// Reads why processes of one project failed.
#[derive(Clone, Copy, TypedBuilder)]
pub struct ReasonReader<'a> {
    /// The service that ran them.
    client: &'a ServiceClient,
    /// Their project.
    project: &'a Project,
    /// The room each reason's line has.
    fit: LineFit,
}

impl ReasonReader<'_> {
    /// Why each of `failed` failed; a process with no reason is left out. A
    /// run that launched gives the last line it logged; one that never
    /// launched gives the error the service raised for it.
    pub fn reasons<'p>(
        &self,
        failed: impl IntoIterator<Item = &'p ProcessStatus>,
    ) -> Vec<FailureReason> {
        let failed: Vec<&ProcessStatus> = failed.into_iter().collect();
        let notices = if failed.iter().any(|process| process.never_launched()) {
            self.client
                .for_project(self.project)
                .service_notices()
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        failed
            .into_iter()
            .filter_map(|process| self.reason(process, &notices))
            .collect()
    }

    /// Why `process` failed, from its log or, when its run never launched,
    /// from `notices`.
    fn reason(&self, process: &ProcessStatus, notices: &[Notice]) -> Option<FailureReason> {
        let never_launched = process.never_launched();
        let whole = if never_launched {
            Self::launch_error(notices, process.name())
        } else {
            let log = self
                .client
                .for_project(self.project)
                .log_path(process.name())
                .ok()?;
            RunOutput::builder()
                .log(&log)
                .start((*process.run_start())?)
                .build()
                .last_line()
        }?;
        Some(
            FailureReason::builder()
                .root(self.project.root().clone())
                .name(process.name().clone())
                .text(self.fit.fitted(&whole))
                .whole(whole)
                .never_launched(never_launched)
                .build(),
        )
    }

    /// The newest error the service raised about `name` among `notices`, made
    /// printable.
    fn launch_error(notices: &[Notice], name: &ProcessName) -> Option<String> {
        notices
            .iter()
            .rev()
            .find(|notice| {
                notice.process().as_ref() == Some(name) && *notice.level() == NoticeLevel::Error
            })
            .map(|notice| printable(notice.message()))
    }
}
