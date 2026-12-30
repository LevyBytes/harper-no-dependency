//! A new file that takes the place of an old one, and that the same users can read and write as
//! the old one, from the moment it is made.
//!
//! The steps, in this order: `create_like` makes the new file, the caller writes it,
//! `copy_owner` and `copy_access_list` give it what the old file has, the caller sets its
//! permissions and closes it, and `put_in_place` puts it where the old file is.

use std::fs::File;
use std::io;
use std::path::Path;

/// Makes a new file for writing, which is to take the place of `old`. Fails if the new file is
/// there already.
///
/// Nobody else can read the new file who cannot read the old one. On Unix only the user who makes
/// it can read it. On Windows it has the access list of the old file, and nobody opens it while
/// it is written.
pub fn create_like(new: &Path, old: &Path) -> io::Result<File> {
    imp::create_like(new, old)
}

/// Gives the open file the owner and the group of the file at the path. Fails where the system
/// does not let this user do that, so that the caller can leave the old file as it is.
///
/// This does something on Unix only. On Windows a file takes its owner from the user who makes
/// it, and its access list says who else may use it.
pub fn copy_owner(from: &Path, to: &File) -> io::Result<()> {
    imp::copy_owner(from, to)
}

/// Puts the new file, which is closed, in the place of the old one. On Windows the file keeps
/// the access list of the old one, with its tie to the folder as it was.
///
/// A caller removes the new file after a failure only while the old one is in its place, so
/// that one copy of the text is always left.
pub fn put_in_place(new: &Path, old: &Path) -> io::Result<()> {
    imp::put_in_place(new, old)
}

#[cfg(unix)]
mod imp {
    use std::fs::{File, OpenOptions};
    use std::io;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, fchown};
    use std::path::Path;

    pub(super) fn create_like(new: &Path, _old: &Path) -> io::Result<File> {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(new)
    }

    pub(super) fn copy_owner(from: &Path, to: &File) -> io::Result<()> {
        let old = std::fs::metadata(from)?;
        let new = to.metadata()?;
        let user = (old.uid() != new.uid()).then(|| old.uid());
        let group = (old.gid() != new.gid()).then(|| old.gid());

        if user.is_none() && group.is_none() {
            return Ok(());
        }
        fchown(to, user, group).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("the new file cannot take the owner and group of the old one: {error}"),
            )
        })
    }

    pub(super) fn put_in_place(new: &Path, old: &Path) -> io::Result<()> {
        std::fs::rename(new, old)
    }
}

#[cfg(windows)]
mod imp {
    use std::fs::File;
    use std::io;
    use std::os::windows::io::FromRawHandle;
    use std::path::Path;

    use crate::windows;

    pub(super) fn create_like(new: &Path, old: &Path) -> io::Result<File> {
        let mut access_list = windows::access_list(old, true)?;
        let handle = windows::create_new_file(new, &mut access_list)?;
        // SAFETY: the handle is open, and nothing else owns it.
        Ok(unsafe { File::from_raw_handle(handle) })
    }

    pub(super) fn copy_owner(_from: &Path, _to: &File) -> io::Result<()> {
        Ok(())
    }

    pub(super) fn put_in_place(new: &Path, old: &Path) -> io::Result<()> {
        // The new file has the entries of the old list and takes nothing from the folder. The
        // old file can take entries from its folder, and it keeps that: after the new file has
        // its name, it gets the old list as it was. Windows writes that list as given, so the
        // file gains no entry at any moment. Where the list cannot be written, the file keeps
        // the same entries without the tie to its folder.
        let mut list = windows::access_list(old, false)?;
        std::fs::rename(new, old)?;
        let _ = windows::set_access_list(old, &mut list);
        Ok(())
    }
}

#[cfg(not(any(unix, windows)))]
mod imp {
    use std::fs::{File, OpenOptions};
    use std::io;
    use std::path::Path;

    pub(super) fn create_like(new: &Path, _old: &Path) -> io::Result<File> {
        OpenOptions::new().write(true).create_new(true).open(new)
    }

    pub(super) fn copy_owner(_from: &Path, _to: &File) -> io::Result<()> {
        Ok(())
    }

    pub(super) fn put_in_place(new: &Path, old: &Path) -> io::Result<()> {
        std::fs::rename(new, old)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::path::PathBuf;

    use super::{copy_owner, create_like, put_in_place};

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("harper-os-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn puts_a_new_file_in_place() {
        let folder = folder("place");
        let old = folder.join("old.md");
        let new = folder.join("new.md");
        std::fs::write(&old, "the old text, which is longer").unwrap();

        let mut file = create_like(&new, &old).unwrap();
        // A second file of that name is not made.
        assert_eq!(
            create_like(&new, &old).unwrap_err().kind(),
            std::io::ErrorKind::AlreadyExists
        );
        file.write_all(b"the new text").unwrap();
        copy_owner(&old, &file).unwrap();
        drop(file);
        put_in_place(&new, &old).unwrap();

        assert_eq!(std::fs::read_to_string(&old).unwrap(), "the new text");
        assert!(!new.exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn keeps_the_owner_and_group() {
        use std::os::unix::fs::{MetadataExt, chown};

        let folder = folder("owner");
        let old = folder.join("old.md");
        let new = folder.join("new.md");
        std::fs::write(&old, "the old text").unwrap();
        // Only the administrator can give a file away, so only then is there something to see.
        if chown(&old, Some(12345), Some(23456)).is_err() {
            std::fs::remove_dir_all(&folder).unwrap();
            return;
        }

        let file = create_like(&new, &old).unwrap();
        assert_ne!(file.metadata().unwrap().gid(), 23456);
        copy_owner(&old, &file).unwrap();
        drop(file);
        put_in_place(&new, &old).unwrap();

        let metadata = std::fs::metadata(&old).unwrap();
        assert_eq!((metadata.uid(), metadata.gid()), (12345, 23456));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_new_file_is_private() {
        use std::os::unix::fs::PermissionsExt;

        let folder = folder("private");
        let old = folder.join("old.md");
        std::fs::write(&old, "the old text").unwrap();
        std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o644)).unwrap();

        let file = create_like(&folder.join("new.md"), &old).unwrap();
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// The identifier of the group of guests, as an access list holds it.
    #[cfg(windows)]
    const GUESTS: [u8; 16] = [1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 0x22, 2, 0, 0];

    #[cfg(windows)]
    fn names_guests(path: &std::path::Path) -> bool {
        let list = crate::windows::access_list(path, false).unwrap();
        let bytes: Vec<u8> = list.iter().flat_map(|part| part.to_ne_bytes()).collect();
        bytes.windows(GUESTS.len()).any(|part| part == GUESTS)
    }

    #[cfg(windows)]
    #[test]
    fn the_new_file_takes_nothing_from_its_folder() {
        // The folder lets guests read its files. The old file was made elsewhere and moved in,
        // so it does not.
        let open = folder("open");
        let done = std::process::Command::new("icacls")
            .arg(&open)
            .args(["/grant", "*S-1-5-32-546:(OI)(CI)(R)"])
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
        let elsewhere = folder("elsewhere");
        std::fs::write(elsewhere.join("old.md"), "the old text").unwrap();
        let old = open.join("old.md");
        std::fs::rename(elsewhere.join("old.md"), &old).unwrap();
        assert!(!names_guests(&old));

        let plain = open.join("plain.md");
        std::fs::write(&plain, "another file").unwrap();
        assert!(names_guests(&plain));

        let new = open.join("new.md");
        let mut file = create_like(&new, &old).unwrap();
        file.write_all(b"the new text").unwrap();
        drop(file);
        assert!(!names_guests(&new));

        let before = crate::windows::access_list(&old, false).unwrap();
        put_in_place(&new, &old).unwrap();
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "the new text");
        assert!(!names_guests(&old));
        assert_eq!(crate::windows::access_list(&old, false).unwrap(), before);
        std::fs::remove_dir_all(&open).unwrap();
        std::fs::remove_dir_all(&elsewhere).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn keeps_the_access_list_on_windows() {
        let folder = folder("list");
        let old = folder.join("old.md");
        let new = folder.join("new.md");
        std::fs::write(&old, "the old text").unwrap();

        // The old file keeps guests out. The folder says nothing about them.
        let done = std::process::Command::new("icacls")
            .arg(&old)
            .args(["/deny", "*S-1-5-32-546:(R)"])
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
        assert!(names_guests(&old));
        let before = crate::windows::access_list(&old, false).unwrap();

        let plain = folder.join("plain.md");
        std::fs::write(&plain, "another file").unwrap();
        assert!(!names_guests(&plain));

        // The new file has the list from the start, and nobody else opens it.
        let mut file = create_like(&new, &old).unwrap();
        assert!(names_guests(&new));
        assert!(std::fs::File::open(&new).is_err());
        file.write_all(b"the new text").unwrap();
        drop(file);

        put_in_place(&new, &old).unwrap();
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "the new text");
        assert_eq!(crate::windows::access_list(&old, false).unwrap(), before);
        assert!(!new.exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
