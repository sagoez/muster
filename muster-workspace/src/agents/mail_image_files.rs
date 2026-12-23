use std::{
    fs::{self, DirEntry, File},
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

use muster_domain::{
    coordination::{ImageFormat, MAIL_IMAGE_MAX_BYTES, MESSAGE_RETENTION, MailImageError},
    port::MailImages,
};
use muster_os::{
    bounded_read::read_bounded_bytes, private_dir::prepare_state_dir, private_subdir::PrivateSubdir,
};
use rustix::fs::{Mode, OFlags, open};
use uuid::Uuid;

/// The folder under the state directory that holds the images.
const IMAGES_DIR: &str = "mail-images";
/// The most images kept, the oldest dropped past it, so an agent sending in
/// a loop leaves at most this many times [`MAIL_IMAGE_MAX_BYTES`].
const IMAGES_KEPT_MAX: usize = 100;
/// Mode of a kept image: its owner's alone.
const IMAGE_FILE_MODE: Mode = Mode::RUSR.union(Mode::WUSR);

/// The images messages carry, one file each under `<state dir>/mail-images/`,
/// named at random so no sender picks where one lands. The folder is
/// owner-only, as the messages are.
#[derive(Debug, Clone)]
pub struct MailImageFiles {
    /// The state directory the images' folder is in.
    state_dir: PathBuf,
}

impl MailImageFiles {
    /// The images kept under `state_dir`.
    pub fn under(state_dir: &Path) -> Self {
        Self {
            state_dir: state_dir.to_path_buf(),
        }
    }

    /// The images' folder. The state directory is taken as the database
    /// takes it, through a link the user made of it too; only the folder
    /// inside must be a real one.
    ///
    /// # Errors
    /// Returns the I/O error of a state directory that is not there.
    fn folder(&self) -> io::Result<PrivateSubdir> {
        Ok(PrivateSubdir::under(
            &self.state_dir.canonicalize()?,
            IMAGES_DIR,
        ))
    }

    /// Every image kept and when it was written; none when the folder is not
    /// this user's own, so a link in its place is never swept through.
    fn all(&self) -> Vec<(SystemTime, PathBuf)> {
        self.folder()
            .ok()
            .filter(|folder| folder.is_private().unwrap_or(false))
            .and_then(|folder| fs::read_dir(folder.dir()).ok())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| Some((Self::written_at(&entry)?, entry.path())))
            .collect()
    }

    /// Writes `bytes`, an image of `format`, as a new file, leaving none
    /// behind when it cannot be written whole.
    ///
    /// # Errors
    /// Returns the I/O error of the folder or the write.
    fn write(&self, bytes: &[u8], format: ImageFormat) -> io::Result<PathBuf> {
        prepare_state_dir(&self.state_dir)?;
        let folder = self.folder()?;
        folder.ready()?;
        let path = folder.dir().join(format!("{}.{format}", Uuid::new_v4()));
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

    /// Drops every image but `sent` that is older at `now` than messages are
    /// kept, and the oldest past [`IMAGES_KEPT_MAX`]. One that cannot be
    /// dropped is left to the next sweep.
    fn sweep_at(&self, now: SystemTime, sent: Option<&Path>) {
        let mut others: Vec<(SystemTime, PathBuf)> = self
            .all()
            .into_iter()
            .filter(|(_, path)| path.file_name() != sent.and_then(Path::file_name))
            .collect();
        others.sort_by(|a, b| b.cmp(a));
        let room = IMAGES_KEPT_MAX - usize::from(sent.is_some());
        for (at, (written, path)) in others.iter().enumerate() {
            let aged = now
                .duration_since(*written)
                .is_ok_and(|age| age > MESSAGE_RETENTION);
            if aged || at >= room {
                let _ = fs::remove_file(path);
            }
        }
    }

    /// When the file at `entry` was last written, if it can be told.
    fn written_at(entry: &DirEntry) -> Option<SystemTime> {
        entry.metadata().ok()?.modified().ok()
    }
}

impl MailImages for MailImageFiles {
    fn keep(&self, source: &Path) -> Result<PathBuf, MailImageError> {
        let bytes = read_bounded_bytes(source, MAIL_IMAGE_MAX_BYTES).map_err(|error| {
            if error.kind() == ErrorKind::FileTooLarge {
                return MailImageError::TooLarge(source.to_path_buf());
            }
            MailImageError::Unreadable {
                path: source.to_path_buf(),
                why: error.to_string(),
            }
        })?;
        let format = ImageFormat::of(&bytes)
            .ok_or_else(|| MailImageError::NotAnImage(source.to_path_buf()))?;
        self.write(&bytes, format)
            .map_err(|error| MailImageError::NotKept(error.to_string()))
    }

    fn discard(&self, kept: &Path) {
        let _ = fs::remove_file(kept);
    }

    fn sweep(&self, sent: Option<&Path>) {
        self.sweep_at(SystemTime::now(), sent);
    }
}

#[cfg(test)]
mod tests {
    use std::{
        os::unix::fs::{PermissionsExt, symlink},
        time::Duration,
    };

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
            .set_len(MAIL_IMAGE_MAX_BYTES + 1)
            .unwrap();

        assert_eq!(
            images.keep(&secret),
            Err(MailImageError::NotAnImage(secret.clone()))
        );
        assert_eq!(images.keep(&huge), Err(MailImageError::TooLarge(huge)));
        for source in [scratch.path().to_path_buf(), scratch.path().join("gone")] {
            assert!(matches!(
                images.keep(&source),
                Err(MailImageError::Unreadable { .. })
            ));
        }
        assert!(!images.state_dir.join(IMAGES_DIR).exists());
    }

    /// An image is kept in a state directory the user made a link of.
    #[test]
    fn a_linked_state_directory_keeps_images() {
        let scratch = TempDir::new().unwrap();
        fs::create_dir(scratch.path().join("disk")).unwrap();
        symlink(scratch.path().join("disk"), scratch.path().join("state")).unwrap();

        let kept = images(&scratch).keep(&file(&scratch, "shot.png", PNG));

        assert!(kept.unwrap().exists());
    }

    /// A sweep drops the images as old as the messages already dropped, and
    /// only those.
    #[test]
    fn an_image_goes_when_its_message_does() {
        let scratch = TempDir::new().unwrap();
        let images = images(&scratch);
        let source = file(&scratch, "shot.png", PNG);
        let old = images.keep(&source).unwrap();
        let recent = images.keep(&source).unwrap();
        date(&old, MESSAGE_RETENTION + Duration::from_secs(60));
        date(&recent, MESSAGE_RETENTION - Duration::from_secs(60));

        images.sweep(None);

        assert!(!old.exists());
        assert!(recent.exists());
    }

    /// A folder that is a link elsewhere is neither written to nor swept.
    #[test]
    fn a_linked_images_folder_is_left_alone() {
        let scratch = TempDir::new().unwrap();
        let images = images(&scratch);
        let source = file(&scratch, "shot.png", PNG);
        images.discard(&images.keep(&source).unwrap());
        let folder = images.state_dir.join(IMAGES_DIR);
        fs::remove_dir(&folder).unwrap();
        fs::create_dir(scratch.path().join("elsewhere")).unwrap();
        let theirs = file(&scratch, "elsewhere/theirs.png", PNG);
        date(&theirs, MESSAGE_RETENTION * 2);
        symlink(scratch.path().join("elsewhere"), &folder).unwrap();

        images.sweep(None);

        assert!(theirs.exists());
        assert!(matches!(
            images.keep(&source),
            Err(MailImageError::NotKept(_))
        ));
    }

    /// Past the most kept, the oldest goes, but never the one just sent,
    /// however the clock dates it; one discarded goes at once.
    #[test]
    fn the_oldest_goes_past_the_most_kept_but_never_the_one_sent() {
        let scratch = TempDir::new().unwrap();
        let images = images(&scratch);
        let source = file(&scratch, "shot.png", PNG);
        let sent = images.keep(&source).unwrap();
        date(&sent, Duration::from_secs(120));
        let oldest = images.keep(&source).unwrap();
        date(&oldest, Duration::from_secs(60));
        for _ in 2..IMAGES_KEPT_MAX {
            images.keep(&source).unwrap();
        }
        images.sweep(Some(&sent));
        assert!(oldest.exists());

        let extra = images.keep(&source).unwrap();
        images.sweep(Some(&sent));

        assert!(!oldest.exists());
        assert!(sent.exists());
        images.discard(&extra);
        assert!(!extra.exists());
    }
}
