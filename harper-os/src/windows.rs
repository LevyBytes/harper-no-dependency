//! The functions of Windows that Harper calls, as Microsoft documents them.

use std::ffi::{OsString, c_void};
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::{ptr, slice};

/// The GUID of a known folder.
#[repr(C)]
pub struct FolderId(u32, u16, u16, [u8; 8]);

/// `{F1B32785-6FBA-4FCF-9D55-7B8E7F157091}`
pub const LOCAL_APP_DATA: FolderId = FolderId(
    0xf1b3_2785,
    0x6fba,
    0x4fcf,
    [0x9d, 0x55, 0x7b, 0x8e, 0x7f, 0x15, 0x70, 0x91],
);

/// `{5E6C858F-0E22-4760-9AFE-EA3317B67173}`
pub const PROFILE: FolderId = FolderId(
    0x5e6c_858f,
    0x0e22,
    0x4760,
    [0x9a, 0xfe, 0xea, 0x33, 0x17, 0xb6, 0x71, 0x73],
);

/// `{3EB685DB-65F9-4CF6-A03A-E3EF65729F3D}`
pub const ROAMING_APP_DATA: FolderId = FolderId(
    0x3eb6_85db,
    0x65f9,
    0x4cf6,
    [0xa0, 0x3a, 0xe3, 0xef, 0x65, 0x72, 0x9f, 0x3d],
);

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHGetKnownFolderPath(
        folder: *const FolderId,
        flags: u32,
        token: *mut c_void,
        path: *mut *mut u16,
    ) -> i32;

    // The result is declared as a handle, but is a number.
    fn ShellExecuteW(
        window: *mut c_void,
        verb: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show: i32,
    ) -> isize;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoTaskMemFree(memory: *mut c_void);
}

/// The path of a known folder of the current user.
pub fn known_folder(id: &FolderId) -> Option<PathBuf> {
    let mut path: *mut u16 = ptr::null_mut();

    // SAFETY: `id` and `path` are valid for the call, and a null token means the current user.
    let result = unsafe { SHGetKnownFolderPath(id, 0, ptr::null_mut(), &mut path) };

    let folder = (result >= 0).then(|| {
        // SAFETY: after a success `path` is a string that ends with a zero.
        let path = unsafe {
            let length = (0..).take_while(|&i| *path.add(i) != 0).count();
            slice::from_raw_parts(path, length)
        };
        PathBuf::from(OsString::from_wide(path))
    });

    // SAFETY: the memory is the caller's to free, also after a failure, and is not used again.
    unsafe { CoTaskMemFree(path.cast()) };

    folder
}

/// Does what a double click on `target` does.
pub fn shell_execute(target: &str) -> io::Result<()> {
    const SHOW_NORMAL: i32 = 1;

    // Windows would see only the part before a zero.
    if target.contains('\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the URL has a zero character",
        ));
    }
    let target: Vec<u16> = target.encode_utf16().chain([0]).collect();

    // SAFETY: `target` ends with a zero, and all the other pointers can be null.
    let result = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            ptr::null(),
            target.as_ptr(),
            ptr::null(),
            ptr::null(),
            SHOW_NORMAL,
        )
    };

    if result > 32 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use super::shell_execute;

    #[test]
    fn a_zero_character_is_refused() {
        assert!(shell_execute("https://example.com\0").is_err());
    }
}
