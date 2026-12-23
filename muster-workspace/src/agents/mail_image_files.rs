use std::{
    fs::{self, DirEntry, File},
    io::{self, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

use muster_domain::{
    coordination::{ImageFormat, MESSAGE_RETENTION, MailImageError},
    port::MailImages,
};
use muster_os::{bounded_read::read_bounded_bytes, private_subdir::PrivateSubdir};
use rustix::fs::{Mode, OFlags, open};
use uuid::Uuid;

/// The folder under the state directory that holds the images.
const IMAGES_DIR: &str = "mail-images";
/// The largest image a message carries.
const IMAGE_MAX_BYTES: u64 = 10 * 1024 * 1024;
/// The most images kept, the oldest dropped past it, so an agent sending in
/// a loop cannot fill the disk.
const IMAGES_KEPT_MAX: usize = 100;
/// Mode of a kept image: its owner's alone.
const IMAGE_FILE_MODE: Mode = Mode::RUSR.union(Mode::WUSR);

/// The images messages carry, one file each under `<state dir>/mail-images/`,
/// named at random so no sender picks where one lands. The folder is
/// owner-only, as the messages are.
#[derive(Debug, Clone)]
pub struct MailImageFiles {
    /// The images' folder in the state directory.
    folder: PrivateSubdir,
}

impl MailImageFiles {
    /// The images kept under `state_dir`.
    pub fn under(state_dir: &Path) -> Self {
        Self {
            folder: PrivateSubdir::under(state_dir, IMAGES_DIR),
        }
    }

    /// Writes `bytes`, an image of `format`, as a new file, leaving none
    /// behind when it cannot be written whole.
    ///
    /// # Errors
    /// Returns the I/O error of the folder or the write.
    fn write(&self, bytes: &[u8], format: ImageFormat) -> io::Result<PathBuf> {
        self.folder.ready()?;
        let path = self
            .folder
            .dir()
            .join(format!("{}.{format}", Uuid::new_v4()));
        let mut file = File::from(open(
            &path,
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            IMAGE_FILE_MODE,
        )?);
        file.write_all(bytes).inspect_err(|_| {
            let _ = fs::remove_file(&path);
        })?;
        Ok(path)
    }

    /// Drops every image older at `now` than messages are kept, and the
    /// oldest past [`IMAGES_KEPT_MAX`]. One that cannot be dropped is left to
    /// the next sweep.
    fn sweep(&self, now: SystemTime) {
        let mut kept: Vec<(SystemTime, PathBuf)> = fs::read_dir(self.folder.dir())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| Some((written_at(&entry)?, entry.path())))
            .collect();
        kept.sort_by(|a, b| b.cmp(a));
        for (at, (written, path)) in kept.iter().enumerate() {
            let aged = now
                .duration_since(*written)
                .is_ok_and(|age| age > MESSAGE_RETENTION);
            if aged || at >= IMAGES_KEPT_MAX {
                let _ = fs::remove_file(path);
            }
        }
    }
}

/// When the file at `entry` was last written, if it can be told.
fn written_at(entry: &DirEntry) -> Option<SystemTime> {
    entry.metadata().ok()?.modified().ok()
}

impl MailImages for MailImageFiles {
    fn keep(&self, source: &Path) -> Result<PathBuf, MailImageError> {
        let bytes = read_bounded_bytes(source, IMAGE_MAX_BYTES).map_err(|error| {
            MailImageError::Unreadable {
                path: source.to_path_buf(),
                why: error.to_string(),
            }
        })?;
        let format = ImageFormat::of(&bytes)
            .ok_or_else(|| MailImageError::NotAnImage(source.to_path_buf()))?;
        let kept = self
            .write(&bytes, format)
            .map_err(|error| MailImageError::NotKept(error.to_string()))?;
        self.sweep(SystemTime::now());
        Ok(kept)
    }
}

#[cfg(test)]
mod tests {
    use std::{os::unix::fs::PermissionsExt, time::Duration};

    use tempfile::TempDir;

    use super::*;

    /// The first bytes of a PNG, which is all muster reads of one.
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\npixels";
    /// The mode bits that say who may read a file.
    const PERMISSION_BITS: u32 = 0o777;

    /// The images under a private state directory in `scratch`.
    fn images(scratch: &TempDir) -> MailImageFiles {
        MailImageFiles::under(&scratch.path().join("state"))
    }

    /// The file `name` in `scratch` holding `bytes`.
    fn file(scratch: &TempDir, name: &str, bytes: &[u8]) -> PathBuf {
        let path = scratch.path().join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    /// Dates the kept image at `path` `age` before now.
    fn date(path: &Path, age: Duration) {
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::now() - age)
            .unwrap();
    }

    /// An image is copied whole for its owner alone, by what it holds and not
    /// its name, and the copy outlives the sender's file.
    #[test]
    fn an_image_outlives_the_file_it_was_sent_from() {
        let scratch = TempDir::new().unwrap();
        let source = file(&scratch, "shot.txt", PNG);

        let kept = images(&scratch).keep(&source).unwrap();
        fs::remove_file(&source).unwrap();

        assert_eq!(fs::read(&kept).unwrap(), PNG);
        assert_eq!(kept.extension().unwrap(), "png");
        let mode = fs::metadata(&kept).unwrap().permissions().mode();
        assert_eq!(mode & PERMISSION_BITS, 0o600);
    }

    /// A file that is no image, a folder, a missing file and one past the
    /// cap are refused, and nothing is kept.
    #[test]
    fn what_is_no_image_is_refused() {
        let scratch = TempDir::new().unwrap();
        let images = images(&scratch);
        let secret = file(&scratch, "secret.png", b"API_KEY=1");
        let huge = file(&scratch, "huge.png", PNG);
        File::options()
            .write(true)
            .open(&huge)
            .unwrap()
            .set_len(IMAGE_MAX_BYTES + 1)
            .unwrap();

        assert_eq!(
            images.keep(&secret),
            Err(MailImageError::NotAnImage(secret.clone()))
        );
        for source in [
            huge,
            scratch.path().to_path_buf(),
            scratch.path().join("gone"),
        ] {
            assert!(matches!(
                images.keep(&source),
                Err(MailImageError::Unreadable { .. })
            ));
        }
        assert!(!images.folder.dir().exists());
    }

    /// Keeping an image drops those as old as the messages already dropped,
    /// and only those.
    #[test]
    fn an_image_goes_when_its_message_does() {
        let scratch = TempDir::new().unwrap();
        let images = images(&scratch);
        let source = file(&scratch, "shot.png", PNG);
        let old = images.keep(&source).unwrap();
        let recent = images.keep(&source).unwrap();
        date(&old, MESSAGE_RETENTION + Duration::from_secs(60));
        date(&recent, MESSAGE_RETENTION - Duration::from_secs(60));

        let newest = images.keep(&source).unwrap();

        assert!(!old.exists());
        assert!(recent.exists());
        assert!(newest.exists());
    }

    /// Past the most kept, the oldest goes and the one just kept stays.
    #[test]
    fn the_oldest_goes_past_the_most_kept() {
        let scratch = TempDir::new().unwrap();
        let images = images(&scratch);
        let source = file(&scratch, "shot.png", PNG);
        let oldest = images.keep(&source).unwrap();
        date(&oldest, Duration::from_secs(60));
        for _ in 1..IMAGES_KEPT_MAX {
            images.keep(&source).unwrap();
        }
        assert!(oldest.exists());

        let newest = images.keep(&source).unwrap();

        assert!(!oldest.exists());
        assert!(newest.exists());
    }
}
