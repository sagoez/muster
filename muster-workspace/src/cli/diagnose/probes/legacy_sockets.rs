use std::path::{Path, PathBuf};

use muster_domain::text::{ListForm, ValueList};
use muster_protocol::holder::{HolderDirs, HolderError, HolderId, LegacyEntry, RecordScan};

use super::legacy_noun::LegacyNoun;
use crate::cli::failure::error_chain::CHAIN_SEPARATOR;

/// Says the folder an earlier muster bound holder sockets in cannot be
/// listed; why follows.
const LEGACY_SOCKETS_UNREADABLE: &str = "cannot be read";
/// Says entries of that folder cannot be read, after their count.
const LEGACY_ENTRIES_UNREADABLE: &str = "cannot be read";
/// What the leftover handover files and ended holders' sockets in that
/// folder mean, after their count.
pub(super) const LEGACY_SWEPT_HINT: &str = "left by an earlier muster's launches or by its holders that \
                                 ended; the service removes them at its next start";
/// What the sockets of holders whose record cannot be read mean, after
/// their count.
pub(super) const LEGACY_UNREADABLE_HINT: &str = "of holders whose record cannot be read; muster keeps them \
                                      until that record is fixed or deleted";
/// What files in that folder no sweep removes mean.
pub(super) const LEGACY_STRAY_HINT: &str = "not an earlier muster's holder files, so muster never removes \
                                 them; delete them";
/// What the files of running holders in that folder mean, after their
/// count.
pub(super) const LEGACY_RUNNING_NOTE: &str = "of running holders from an earlier muster; the service removes \
                                   the folder at its first start after they exit";

/// What doctor finds in the folder an earlier muster bound holder sockets
/// in, sorted as the service's sweep sorts it, by one reading of the records
/// and the rule adoption goes by.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct LegacySockets {
    /// The folder.
    folder: PathBuf,
    /// How many files belong to holders still running.
    running: usize,
    /// How many files the service removes at its next start.
    swept: usize,
    /// How many sockets belong to holders whose record cannot be read.
    kept: usize,
    /// How many entries could not be listed.
    unlisted: usize,
    /// The files no sweep removes.
    stray: Vec<String>,
}

impl LegacySockets {
    /// What is in that folder of `state_dir`; empty when the folder is gone.
    ///
    /// # Errors
    /// Returns the warning to show for a folder the sweep will not enter or
    /// cannot list.
    pub(super) fn read(state_dir: &Path) -> Result<Self, String> {
        let dirs = HolderDirs::placed(state_dir);
        let entries = dirs.legacy_entries().map_err(|error| match error {
            refused @ HolderError::InsecureSocketDir { .. } => refused.to_string(),
            error => format!(
                "{} {LEGACY_SOCKETS_UNREADABLE}{CHAIN_SEPARATOR}{error}",
                dirs.legacy_sockets().display()
            ),
        })?;
        let scan = RecordScan::read(dirs.records());
        let (serving, unreadable_records) = (scan.serving_ids(), scan.unreadable_ids());
        let mut found = Self {
            folder: dirs.legacy_sockets().to_path_buf(),
            ..Self::default()
        };
        for entry in entries {
            let Ok(path) = entry else {
                found.unlisted += 1;
                continue;
            };
            let of_running = HolderId::of_file(&path).is_some_and(|id| serving.contains(&id));
            match dirs.legacy_entry(&path, &serving, &unreadable_records) {
                LegacyEntry::Running => found.running += 1,
                LegacyEntry::Handover if of_running => found.running += 1,
                LegacyEntry::Handover | LegacyEntry::Ended => found.swept += 1,
                LegacyEntry::UnreadableRecord => found.kept += 1,
                LegacyEntry::Stray => found.stray.push(path.display().to_string()),
            }
        }
        Ok(found)
    }

    /// A warning for what could not be listed, for what the next start
    /// removes, for sockets of holders whose record cannot be read, and for
    /// what no sweep removes.
    pub(super) fn warnings(&self) -> Vec<String> {
        let stray = (!self.stray.is_empty()).then(|| {
            format!(
                "{}{CHAIN_SEPARATOR}{LEGACY_STRAY_HINT}",
                ValueList::of_values(&self.stray).written(ListForm::Commas)
            )
        });
        [
            self.finding(LegacyNoun::Entry, self.unlisted, LEGACY_ENTRIES_UNREADABLE),
            self.finding(LegacyNoun::File, self.swept, LEGACY_SWEPT_HINT),
            self.finding(LegacyNoun::Socket, self.kept, LEGACY_UNREADABLE_HINT),
            stray,
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// The note naming the running holders' files, which warn of nothing.
    pub(super) fn running_note(&self) -> Option<String> {
        self.finding(LegacyNoun::File, self.running, LEGACY_RUNNING_NOTE)
    }

    /// That the folder holds `count` of `noun`, and what that means; nothing
    /// for none.
    fn finding(&self, noun: LegacyNoun, count: usize, meaning: &str) -> Option<String> {
        (count > 0).then(|| {
            format!(
                "{}{CHAIN_SEPARATOR}{} {meaning}",
                self.folder.display(),
                noun.counted(count)
            )
        })
    }
}
