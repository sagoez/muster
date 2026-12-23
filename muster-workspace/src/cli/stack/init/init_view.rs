use std::path::{Path, PathBuf};

use getset::{CopyGetters, Getters};
use muster_client::ProjectIdentityView;
use muster_domain::value::ProcessName;
use serde::Serialize;
use typed_builder::TypedBuilder;

use crate::{
    cli::{
        command_line::CommandName,
        project::registration::Registration,
        rows::{report::Report, row::Row, row_kind::RowKind},
    },
    detect::Candidate,
};

/// Marks a suggested candidate in the plain list.
const CHOSEN_MARK: &str = "[x]";
/// Marks a candidate that is not suggested.
const UNCHOSEN_MARK: &str = "[ ]";
/// How the plain list ends.
const YES_HINT: &str = "`muster init --yes` adds the suggested ones";
/// Said when nothing was found.
const NOTHING_FOUND: &str =
    "nothing to suggest here; `muster add <name> -- <command>` adds a process";
/// Marks an added process.
const ADDED_MARK: &str = "+";
/// Said when the person chose nothing.
pub const NOTHING_ADDED: &str = "nothing added";
/// The question whether `muster up` starts what is added.
pub const AUTOSTART_QUESTION: &str = "Start them with `muster up`?";
/// What the plain layout says it could not ask.
pub const AUTOSTART_ASKED: &str = "whether `muster up` starts them";

/// Opens the line naming the folder scanned.
const SCANNED: &str = "scanned";
/// Said when the current folder, not the one scanned, has processes of its
/// own to offer.
pub const HERE_HINT: &str =
    "this folder has processes of its own; `muster init --project .` offers them";

/// What `muster init` offered and added, as `--json` shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Getters, CopyGetters, TypedBuilder)]
pub struct InitView {
    /// The folder whose files were scanned.
    #[getset(get = "pub")]
    folder: PathBuf,
    /// Every process offered.
    #[getset(get = "pub")]
    candidates: Vec<Candidate>,
    /// The ones added.
    #[getset(get = "pub")]
    added: Vec<ProcessName>,
    /// The project, when adding them registered the folder: present only
    /// then, as on every command that may register one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[getset(get = "pub")]
    registered: Option<ProjectIdentityView>,
    /// Whether the current folder, not the one scanned, offers processes of
    /// its own.
    #[serde(skip)]
    #[getset(get_copy = "pub")]
    offered_here: bool,
}

impl InitView {
    /// The line naming the folder `root` that was scanned.
    pub fn scanned(root: &Path) -> String {
        format!("{SCANNED} {}", root.display())
    }

    /// The plain list of the candidates, the suggested ones checked,
    /// and how to add them.
    pub fn offer(&self) -> Report {
        if self.candidates.is_empty() {
            return self.nothing_found();
        }
        let mut rows = self.scan_rows();
        rows.extend(self.candidates.iter().map(|candidate| {
            let mark = if candidate.suggested() {
                CHOSEN_MARK
            } else {
                UNCHOSEN_MARK
            };
            Row::stated(
                RowKind::Plain,
                format!("{mark} {}", candidate.name()),
                candidate.command().to_string(),
                candidate.source().to_string(),
            )
        }));
        rows.push(Row::unlabeled(RowKind::Dim, YES_HINT));
        Report::new(CommandName::Init.invocation(), rows)
    }

    /// The report when nothing was found to offer.
    pub fn nothing_found(&self) -> Report {
        let mut rows = self.scan_rows();
        rows.push(Row::unlabeled(RowKind::Hint, NOTHING_FOUND));
        Report::new(CommandName::Init.invocation(), rows)
    }

    /// The report of what was added: the project when adding registered it,
    /// as `add` and `import` say, then one line per process.
    pub fn additions(&self) -> Report {
        let mut rows = self.scan_rows();
        rows.extend(
            self.registered
                .as_ref()
                .map(|project| Registration::Done.row(project)),
        );
        if self.added.is_empty() {
            rows.push(Row::unlabeled(RowKind::Ok, NOTHING_ADDED));
        }
        rows.extend(
            self.added
                .iter()
                .map(|name| Row::unlabeled(RowKind::Plain, format!("{ADDED_MARK} {name}"))),
        );
        Report::new(CommandName::Init.invocation(), rows)
    }

    /// The rows every `init` report opens with: the folder scanned, and when
    /// the current folder offers processes of its own, how to scan it instead.
    fn scan_rows(&self) -> Vec<Row> {
        let mut rows = vec![Row::unlabeled(RowKind::Dim, Self::scanned(&self.folder))];
        if self.offered_here {
            rows.push(Row::unlabeled(RowKind::Hint, HERE_HINT));
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::value::{ProjectName, ProjectRoot};

    use super::*;
    use crate::{
        cli::{
            rows::report::plain,
            stack::init::{InitOffer, testing::candidate},
        },
        detect::DetectSource,
    };

    /// The view of scanning `/p/shop` and offering `candidates`, the current
    /// folder offering its own or not.
    fn scan(candidates: Vec<Candidate>, offered_here: bool) -> InitView {
        InitView::builder()
            .folder(PathBuf::from("/p/shop"))
            .candidates(candidates)
            .added(Vec::new())
            .registered(None)
            .offered_here(offered_here)
            .build()
    }

    /// The plain list names the folder scanned, checks the suggested
    /// candidates, names each command and source in aligned columns, and
    /// says how to add them; it writes nothing.
    #[test]
    fn the_plain_list_checks_the_suggested_ones() {
        let found = vec![
            candidate("dev", "npm run dev", DetectSource::PackageJson, true),
            candidate("lint", "npm run lint", DetectSource::PackageJson, false),
        ];

        assert_eq!(
            plain(&scan(found.clone(), false).offer()),
            format!(
                "scanned /p/shop\n[x] dev   npm run dev   package-json\n[ ] lint  npm run lint  package-json\n{YES_HINT}"
            )
        );
        let offer = InitOffer::builder()
            .root(ProjectRoot::try_new(PathBuf::from("/p/shop")).unwrap())
            .candidates(found.clone())
            .offered_here(false)
            .build();
        assert_eq!(offer.suggested(), vec![found[0].clone()]);
        assert_eq!(offer.found_in(), "found processes in package-json");
    }

    /// With nothing found, it names the folder scanned and says how to add
    /// a process by hand, and how to scan the current folder when it offers
    /// its own.
    #[test]
    fn nothing_found_says_how_to_add_one() {
        let rendered = plain(&scan(Vec::new(), false).offer());
        assert!(rendered.starts_with("scanned /p/shop\n"), "{rendered}");
        assert!(rendered.contains("muster add"), "{rendered}");
        assert!(!rendered.contains(HERE_HINT), "{rendered}");

        let rendered = plain(&scan(Vec::new(), true).nothing_found());
        assert!(rendered.contains("`muster init --project .`"), "{rendered}");
    }

    /// An init that registered the folder says so as `add` does, before
    /// what it added; a later one adds without that line.
    #[test]
    fn added_rows_say_when_the_folder_was_registered() {
        let shop = ProjectIdentityView::builder()
            .name(ProjectName::try_new("shop").unwrap())
            .root(PathBuf::from("/p/shop"))
            .build();
        let view = |registered: Option<ProjectIdentityView>| InitView {
            added: vec![ProcessName::try_new("web").unwrap()],
            registered,
            ..scan(Vec::new(), false)
        };

        assert_eq!(
            plain(&view(Some(shop)).additions()),
            "scanned /p/shop\n◇ registered project shop  /p/shop\n+ web"
        );
        assert_eq!(plain(&view(None).additions()), "scanned /p/shop\n+ web");
    }

    /// The JSON names the folder scanned, lists each candidate with its
    /// source and whether it is suggested, what was added, and the project
    /// as `registered` only when adding registered it.
    #[test]
    fn the_json_lists_candidates_and_additions() {
        let shop = ProjectIdentityView::builder()
            .name(ProjectName::try_new("shop").unwrap())
            .root(PathBuf::from("/p/shop"))
            .build();
        let view = |registered: Option<ProjectIdentityView>| {
            InitView::builder()
                .folder(PathBuf::from("/p/shop"))
                .candidates(vec![candidate("web", "puma", DetectSource::Procfile, true)])
                .added(vec![ProcessName::try_new("web").unwrap()])
                .registered(registered)
                .offered_here(false)
                .build()
        };

        assert_eq!(
            serde_json::to_value(view(None)).unwrap(),
            serde_json::json!({
                "folder": "/p/shop",
                "candidates": [{"name": "web", "command": "puma", "source": "procfile", "suggested": true}],
                "added": ["web"]
            })
        );
        assert_eq!(
            serde_json::to_value(view(Some(shop))).unwrap()["registered"],
            serde_json::json!({"name": "shop", "root": "/p/shop"})
        );
    }
}
