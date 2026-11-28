//! A folder this user alone may enter, inside a runtime folder that must be
//! private too, for files another user must never read or plant.

use std::{
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

use getset::Getters;
use typed_builder::TypedBuilder;

use super::private_dir::{create_private_dir, create_private_dir_all, is_owned_private_dir};

/// What a refusal says of the folders, after the subfolder's name.
const NOT_PRIVATE: &str =
    "folder, or the folder holding it, is not a directory owned by you with mode 0700";

/// One named folder in a runtime folder, both owner-only: `/tmp/muster-<uid>`
/// lies in a folder anyone may write to, so neither is trusted until checked.
/// Only [`PrivateSubdir::under`] builds one, so `dir` always sits in `root`.
#[derive(Debug, Clone, Getters, TypedBuilder)]
#[builder(builder_method(vis = ""))]
#[getset(get = "pub")]
pub struct PrivateSubdir {
    /// The runtime folder the subfolder sits in.
    root: PathBuf,
    /// The subfolder itself.
    dir: PathBuf,
}

impl PrivateSubdir {
    /// The folder `name` in `root`.
    pub fn under(root: &Path, name: &str) -> Self {
        Self::builder()
            .root(root.to_path_buf())
            .dir(root.join(name))
            .build()
    }

    /// Whether the subfolder and the runtime folder holding it are both real
    /// folders this user alone may enter.
    ///
    /// # Errors
    /// Returns the I/O error from inspecting either folder.
    pub fn is_private(&self) -> io::Result<bool> {
        Ok(is_owned_private_dir(&self.root)? && is_owned_private_dir(&self.dir)?)
    }

    /// Creates the subfolder owner-only, and refuses it unless it and the
    /// runtime folder are private ([`Self::is_private`]). Each folder is made
    /// alone and the runtime one checked before the subfolder goes in it, so
    /// nothing is made through a link another user planted there.
    ///
    /// # Errors
    /// Returns the I/O error from creating or inspecting a folder, of kind
    /// [`ErrorKind::PermissionDenied`] for one it refuses.
    pub fn ready(&self) -> io::Result<()> {
        if let Some(parent) = self.root.parent() {
            create_private_dir_all(parent)?;
        }
        create_private_dir(&self.root)?;
        if !is_owned_private_dir(&self.root)? {
            return Err(self.not_private());
        }
        create_private_dir(&self.dir)?;
        if self.is_private()? {
            return Ok(());
        }
        Err(self.not_private())
    }

    /// The refusal of a folder others may enter, naming the subfolder.
    fn not_private(&self) -> io::Error {
        let name = self.dir.file_name().unwrap_or_default().to_string_lossy();
        io::Error::new(ErrorKind::PermissionDenied, format!("{name} {NOT_PRIVATE}"))
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs::{self, Permissions},
        os::unix::fs::{PermissionsExt, symlink},
    };

    use tempfile::TempDir;

    use super::*;
    use crate::{private_dir::PRIVATE_DIR_MODE, test_scratch::SHARED_DIR_MODE};

    /// The runtime folder each test uses, made by the first ready.
    const RUNTIME: &str = "run";
    /// The subfolder in it.
    const NAME: &str = "mail";

    /// The subfolder of a runtime folder in `scratch` not made yet.
    fn subdir(scratch: &TempDir) -> PrivateSubdir {
        PrivateSubdir::under(&scratch.path().join(RUNTIME), NAME)
    }

    /// A ready makes both folders owner-only, and a second ready keeps them.
    #[test]
    fn ready_makes_both_folders_private() {
        let scratch = TempDir::new().unwrap();
        let folder = subdir(&scratch);

        folder.ready().unwrap();
        folder.ready().unwrap();

        assert!(folder.is_private().unwrap());
    }

    /// A runtime folder others may enter is refused before the subfolder
    /// goes in it, naming the subfolder.
    #[test]
    fn a_loose_runtime_folder_is_refused_first() {
        let scratch = TempDir::new().unwrap();
        let folder = subdir(&scratch);
        fs::create_dir(folder.root()).unwrap();
        fs::set_permissions(folder.root(), Permissions::from_mode(SHARED_DIR_MODE)).unwrap();

        let refused = folder.ready().unwrap_err();

        assert_eq!(refused.kind(), ErrorKind::PermissionDenied);
        assert!(refused.to_string().contains(NAME), "{refused}");
        assert!(!folder.dir().exists());
    }

    /// A loose subfolder in a private runtime folder is refused.
    #[test]
    fn a_loose_subfolder_is_refused() {
        let scratch = TempDir::new().unwrap();
        let folder = subdir(&scratch);
        folder.ready().unwrap();
        fs::set_permissions(folder.dir(), Permissions::from_mode(SHARED_DIR_MODE)).unwrap();

        assert_eq!(
            folder.ready().unwrap_err().kind(),
            ErrorKind::PermissionDenied
        );
        assert!(!folder.is_private().unwrap());
    }

    /// A runtime folder that is a link is never followed.
    #[test]
    fn a_linked_runtime_folder_is_refused() {
        let scratch = TempDir::new().unwrap();
        let folder = subdir(&scratch);
        let target = scratch.path().join(NAME);
        fs::create_dir(&target).unwrap();
        fs::set_permissions(&target, Permissions::from_mode(PRIVATE_DIR_MODE)).unwrap();
        symlink(&target, folder.root()).unwrap();

        assert_eq!(
            folder.ready().unwrap_err().kind(),
            ErrorKind::PermissionDenied
        );
        assert!(!target.join(NAME).exists());
    }
}
