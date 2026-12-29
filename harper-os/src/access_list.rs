//! The access list of a file, which says more than its mode does: which other users and groups
//! may read or write it.
//!
//! Linux keeps the list as an attribute of the file. A new file in a folder with a default list
//! starts with that list, so a file that takes the place of another has to be given the list of
//! the file it replaces.

use std::fs::File;
use std::io;
use std::path::Path;

/// Gives the open file the access list of the file at the path. Where that file has none, a
/// list that the open file started with is taken away.
///
/// This does something on Linux only. Elsewhere it does nothing.
pub fn copy_access_list(from: &Path, to: &File) -> io::Result<()> {
    imp::copy(from, to)
}

// The numbers of the two errors below are these on the listed processors.
#[cfg(all(
    target_os = "linux",
    any(
        target_arch = "x86",
        target_arch = "x86_64",
        target_arch = "arm",
        target_arch = "aarch64",
        target_arch = "riscv32",
        target_arch = "riscv64",
        target_arch = "loongarch64",
        target_arch = "s390x",
        target_arch = "powerpc",
        target_arch = "powerpc64"
    )
))]
mod imp {
    use std::ffi::{CStr, c_char, c_int, c_void};
    use std::fs::File;
    use std::io;
    use std::os::fd::AsRawFd;
    use std::path::Path;

    pub(super) const ACCESS: &CStr = c"system.posix_acl_access";

    /// The file has no such attribute.
    const ENODATA: i32 = 61;
    /// The file system keeps no such attributes.
    const EOPNOTSUPP: i32 = 95;

    unsafe extern "C" {
        fn fgetxattr(fd: c_int, name: *const c_char, value: *mut c_void, size: usize) -> isize;
        fn fsetxattr(
            fd: c_int,
            name: *const c_char,
            value: *const c_void,
            size: usize,
            flags: c_int,
        ) -> c_int;
        fn fremovexattr(fd: c_int, name: *const c_char) -> c_int;
    }

    fn is_absent(error: &io::Error) -> bool {
        matches!(error.raw_os_error(), Some(ENODATA | EOPNOTSUPP))
    }

    /// The attribute of the file, if it has it.
    pub(super) fn get(file: &File, name: &CStr) -> io::Result<Option<Vec<u8>>> {
        // The attribute can change between the two calls, so a second try is allowed.
        for _ in 0..2 {
            // SAFETY: the descriptor is open and the name ends with a zero. With no room given,
            // the call only says how long the attribute is.
            let length =
                unsafe { fgetxattr(file.as_raw_fd(), name.as_ptr(), std::ptr::null_mut(), 0) };
            if length < 0 {
                let error = io::Error::last_os_error();
                return if is_absent(&error) {
                    Ok(None)
                } else {
                    Err(error)
                };
            }

            let mut value = vec![0u8; length as usize];
            // SAFETY: as above, and `value` has room for `value.len()` bytes.
            let read = unsafe {
                fgetxattr(
                    file.as_raw_fd(),
                    name.as_ptr(),
                    value.as_mut_ptr().cast(),
                    value.len(),
                )
            };
            if read >= 0 {
                value.truncate(read as usize);
                return Ok(Some(value));
            }

            let error = io::Error::last_os_error();
            if is_absent(&error) {
                return Ok(None);
            }
            if error.raw_os_error() != Some(34) {
                return Err(error);
            }
            // Error 34: the attribute grew. Ask for its length again.
        }

        Err(io::Error::other("the access list kept changing"))
    }

    pub(super) fn set(file: &File, name: &CStr, value: &[u8]) -> io::Result<()> {
        // SAFETY: the descriptor is open, the name ends with a zero, and `value` holds
        // `value.len()` bytes.
        let result = unsafe {
            fsetxattr(
                file.as_raw_fd(),
                name.as_ptr(),
                value.as_ptr().cast(),
                value.len(),
                0,
            )
        };
        if result < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn remove(file: &File, name: &CStr) -> io::Result<()> {
        // SAFETY: the descriptor is open and the name ends with a zero.
        if unsafe { fremovexattr(file.as_raw_fd(), name.as_ptr()) } < 0 {
            let error = io::Error::last_os_error();
            if !is_absent(&error) {
                return Err(error);
            }
        }
        Ok(())
    }

    pub(super) fn copy(from: &Path, to: &File) -> io::Result<()> {
        match get(&File::open(from)?, ACCESS)? {
            Some(list) => set(to, ACCESS, &list),
            None => remove(to, ACCESS),
        }
    }
}

#[cfg(not(all(
    target_os = "linux",
    any(
        target_arch = "x86",
        target_arch = "x86_64",
        target_arch = "arm",
        target_arch = "aarch64",
        target_arch = "riscv32",
        target_arch = "riscv64",
        target_arch = "loongarch64",
        target_arch = "s390x",
        target_arch = "powerpc",
        target_arch = "powerpc64"
    )
)))]
mod imp {
    use std::fs::File;
    use std::io;
    use std::path::Path;

    pub(super) fn copy(_from: &Path, _to: &File) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod tests {
    use std::ffi::CStr;
    use std::fs::File;
    use std::os::unix::fs::PermissionsExt;

    use super::copy_access_list;
    use super::imp::{ACCESS, get, set};

    const DEFAULT: &CStr = c"system.posix_acl_default";

    /// A list in the form that Linux keeps: the owner may read and write, the user 12345 has
    /// the given rights, the group and the mask may read, and nobody else may do anything.
    fn list(rights_of_the_user: u16) -> Vec<u8> {
        let mut list = 2u32.to_le_bytes().to_vec();
        for (tag, rights, id) in [
            (0x01u16, 6u16, u32::MAX),
            (0x02, rights_of_the_user, 12345),
            (0x04, 4, u32::MAX),
            (0x10, 4, u32::MAX),
            (0x20, 0, u32::MAX),
        ] {
            list.extend(tag.to_le_bytes());
            list.extend(rights.to_le_bytes());
            list.extend(id.to_le_bytes());
        }
        list
    }

    /// A folder whose new files let the user 12345 read them, or nothing where the file system
    /// keeps no access lists.
    fn folder_with_a_default_list(name: &str) -> Option<std::path::PathBuf> {
        let folder = std::env::temp_dir().join(format!("harper-os-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();

        if set(&File::open(&folder).unwrap(), DEFAULT, &list(4)).is_err() {
            std::fs::remove_dir_all(&folder).unwrap();
            return None;
        }
        Some(folder)
    }

    #[test]
    fn keeps_the_access_list() {
        let Some(folder) = folder_with_a_default_list("kept") else {
            return;
        };

        // The old file keeps the user 12345 out.
        let old = folder.join("old.md");
        std::fs::write(&old, "the old text").unwrap();
        std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o640)).unwrap();
        set(&File::open(&old).unwrap(), ACCESS, &list(0)).unwrap();
        let kept = get(&File::open(&old).unwrap(), ACCESS).unwrap();
        assert_eq!(kept, Some(list(0)));

        // The new file starts with the list of the folder.
        let new_path = folder.join("new.md");
        let new = File::create(&new_path).unwrap();
        assert_ne!(get(&new, ACCESS).unwrap(), kept);

        copy_access_list(&old, &new).unwrap();
        assert_eq!(get(&new, ACCESS).unwrap(), kept);

        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_file_without_a_list_takes_the_list_away() {
        let Some(folder) = folder_with_a_default_list("taken") else {
            return;
        };
        let folder_of_plain =
            std::env::temp_dir().join(format!("harper-os-plain-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder_of_plain);
        std::fs::create_dir_all(&folder_of_plain).unwrap();

        let plain = folder_of_plain.join("plain.md");
        std::fs::write(&plain, "the old text").unwrap();
        assert_eq!(get(&File::open(&plain).unwrap(), ACCESS).unwrap(), None);

        let new = File::create(folder.join("new.md")).unwrap();
        assert!(get(&new, ACCESS).unwrap().is_some());

        copy_access_list(&plain, &new).unwrap();
        assert_eq!(get(&new, ACCESS).unwrap(), None);

        std::fs::remove_dir_all(&folder).unwrap();
        std::fs::remove_dir_all(&folder_of_plain).unwrap();
    }
}
