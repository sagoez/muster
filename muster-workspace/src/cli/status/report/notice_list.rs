use std::time::SystemTime;

use muster_client::NoticeView;
use muster_domain::project::Project;
use muster_protocol::service::Notice;
use typed_builder::TypedBuilder;

use super::notice_line::NoticeLine;
use crate::cli::{
    command_line::CommandName,
    rows::{report::Report, row::Row, row_kind::RowKind},
    status::{ShortDuration, Title},
};

/// `muster notices` with nothing to report.
const NO_NOTICES: &str = "no notices";
/// Follows how long ago a notice was raised.
const AGO: &str = "ago";

/// A project's notices, as `muster notices` lists them.
#[derive(Clone, Copy, Debug, TypedBuilder)]
pub struct NoticeList<'a> {
    /// The project.
    project: &'a Project,
    /// Its notices, oldest first.
    notices: &'a [Notice],
    /// The time their ages are measured to.
    now: SystemTime,
}

impl NoticeList<'_> {
    /// The human list, oldest first, each with how long ago it was raised.
    pub fn report(&self) -> Report {
        let mut rows = vec![Row::unlabeled(
            RowKind::Dim,
            self.project.root().as_ref().display().to_string(),
        )];
        if self.notices.is_empty() {
            rows.push(Row::unlabeled(RowKind::Ok, NO_NOTICES));
        }
        rows.extend(self.notices.iter().map(|notice| self.row(notice)));
        Report::new(
            Title::of_command(CommandName::Notices, self.project.name()),
            rows,
        )
    }

    /// The line of `notice`.
    fn row(&self, notice: &Notice) -> Row {
        let age = self
            .now
            .duration_since(*notice.at())
            .ok()
            .map(|age| format!("{} {AGO}", ShortDuration(age)));
        NoticeLine::builder()
            .kind(RowKind::from(*notice.level()))
            .label(NoticeLine::label_of(&NoticeView::for_project(
                notice,
                self.project,
            )))
            .message(notice.message())
            .when(age)
            .build()
            .row()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use muster_protocol::service::NoticeLevel;

    use super::*;
    use crate::cli::{present::json_text::JsonText, rows::report::plain, status::testing::*};

    #[test]
    fn notices_snapshot() {
        let now = SystemTime::UNIX_EPOCH + EPOCH_OFFSET + Duration::from_secs(75);
        let notices = vec![
            notice(Some("api"), NoticeLevel::Error, "failed: exit 1"),
            notice(
                None,
                NoticeLevel::Warning,
                "stopped worker: removed from the project",
            ),
        ];
        insta::assert_snapshot!(
            "notices",
            plain(
                &NoticeList::builder()
                    .project(&shop_project())
                    .notices(&notices)
                    .now(now)
                    .build()
                    .report()
            )
        );
        insta::assert_snapshot!(
            "notices_none",
            plain(
                &NoticeList::builder()
                    .project(&shop_project())
                    .notices(&[])
                    .now(now)
                    .build()
                    .report()
            )
        );
        let views: Vec<NoticeView> = notices
            .iter()
            .map(|notice| NoticeView::for_project(notice, &shop_project()))
            .collect();
        insta::assert_snapshot!("notices_json", JsonText::of(&views).unwrap().to_string());
    }
}
