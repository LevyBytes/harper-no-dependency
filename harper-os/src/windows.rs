//! The functions of Windows that Harper calls, as Microsoft documents them.

use std::ffi::{OsString, c_void};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::RawHandle;
use std::path::{Path, PathBuf};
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

/// What says who may use a thing and whether a handle to it is passed on, for a call that
/// makes the thing.
#[repr(C)]
struct SecurityAttributes {
    length: u32,
    security_descriptor: *mut c_void,
    inherit_handle: i32,
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn GetFileSecurityW(
        file: *const u16,
        requested: u32,
        security_descriptor: *mut c_void,
        length: u32,
        length_needed: *mut u32,
    ) -> i32;

    fn SetFileSecurityW(file: *const u16, given: u32, security_descriptor: *const c_void) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        file: *const u16,
        access: u32,
        share: u32,
        security: *const SecurityAttributes,
        disposition: u32,
        flags: u32,
        template: *mut c_void,
    ) -> *mut c_void;

    fn FindFirstStreamW(
        file: *const u16,
        level: u32,
        data: *mut StreamData,
        flags: u32,
    ) -> *mut c_void;
    fn FindNextStreamW(search: *mut c_void, data: *mut StreamData) -> i32;
    fn FindClose(search: *mut c_void) -> i32;

}

#[repr(C)]
struct StreamData {
    _size: i64,
    name: [u16; 296],
}

struct StreamSearch(*mut c_void);

impl Drop for StreamSearch {
    fn drop(&mut self) {
        // SAFETY: this is the search handle returned by FindFirstStreamW.
        unsafe { FindClose(self.0) };
    }
}

/// Copy every named data stream before replacing a file. The unnamed stream is the main
/// content, which the caller has already written. Failure leaves the original untouched.
pub fn copy_alternate_streams(from: &Path, to: &Path) -> io::Result<()> {
    let path = wide(from)?;
    let mut data = StreamData {
        _size: 0,
        name: [0; 296],
    };
    // SAFETY: `path` ends in zero and `data` has the documented layout and room.
    let handle = unsafe { FindFirstStreamW(path.as_ptr(), 0, &mut data, 0) };
    if handle == (-1isize as *mut c_void) {
        let error = io::Error::last_os_error();
        return if matches!(error.raw_os_error(), Some(38 | 87)) {
            Ok(())
        } else {
            Err(io::Error::new(
                error.kind(),
                format!("listing file streams: {error}"),
            ))
        };
    }
    let _search = StreamSearch(handle);
    loop {
        let length = data
            .name
            .iter()
            .position(|c| *c == 0)
            .unwrap_or(data.name.len());
        let name = OsString::from_wide(&data.name[..length]);
        if name != "::$DATA" {
            let mut old_stream = from.as_os_str().to_os_string();
            old_stream.push(&name);
            let mut new_stream = to.as_os_str().to_os_string();
            new_stream.push(&name);
            let mut old_stream = std::fs::File::open(PathBuf::from(old_stream))?;
            let mut new_stream = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(PathBuf::from(new_stream))?;
            io::copy(&mut old_stream, &mut new_stream)?;
            new_stream.sync_all()?;
        }
        // SAFETY: the search handle remains open and `data` has room for the next result.
        if unsafe { FindNextStreamW(handle, &mut data) } == 0 {
            let error = io::Error::last_os_error();
            return if error.raw_os_error() == Some(38) {
                Ok(())
            } else {
                Err(io::Error::new(
                    error.kind(),
                    format!("continuing file stream list: {error}"),
                ))
            };
        }
    }
}

/// The path as Windows takes it, with a zero at its end.
fn wide(path: &Path) -> io::Result<Vec<u16>> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    // Windows would see only the part before a zero.
    if wide.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the path has a zero character",
        ));
    }
    Ok(wide.into_iter().chain([0]).collect())
}

/// Where the control bits of a security descriptor are, in bytes from its start. They are a
/// number of 16 bits in the byte order of the processor.
const CONTROL_AT: usize = 2;

/// `SE_DACL_PROTECTED`: the access list takes nothing from the folder.
const PROTECTED: u64 = 0x1000;

/// `DACL_SECURITY_INFORMATION`
const ACCESS_LIST: u32 = 4;

/// The access list of a file: who may do what with it, and whether the list of its folder
/// counts for it too. It is a security descriptor in the form that holds no pointers, in memory
/// that is aligned for it.
///
/// With `protected`, the list is marked as the whole list, so that a file which is made with it
/// takes nothing from its folder.
pub fn access_list(file: &Path, protected: bool) -> io::Result<Vec<u64>> {
    let file = wide(file)?;
    let mut needed = 0u32;
    // SAFETY: `file` ends with a zero. With no room given, the call only says how much it needs.
    unsafe { GetFileSecurityW(file.as_ptr(), ACCESS_LIST, ptr::null_mut(), 0, &mut needed) };
    if needed == 0 {
        return Err(io::Error::last_os_error());
    }

    let mut list = vec![0u64; (needed as usize).div_ceil(8)];
    // SAFETY: `file` ends with a zero, and `list` has room for `needed` bytes.
    let done = unsafe {
        GetFileSecurityW(
            file.as_ptr(),
            ACCESS_LIST,
            list.as_mut_ptr().cast(),
            needed,
            &mut needed,
        )
    };
    if done == 0 {
        return Err(io::Error::last_os_error());
    }

    // A protected list is the whole list of the file. Without the mark, a new file that is made
    // with the list would take the entries of its folder on top of it.
    if protected {
        list[CONTROL_AT / 8] |= PROTECTED << (CONTROL_AT % 8 * 8);
    }
    Ok(list)
}

/// Makes a file that is not there yet and opens it for writing, with the access list that
/// `access_list` gave. Nobody else can open the file while the handle is open.
pub fn create_new_file(file: &Path, access_list: &mut [u64]) -> io::Result<RawHandle> {
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const CREATE_NEW: u32 = 1;
    const ATTRIBUTE_NORMAL: u32 = 0x80;
    /// `INVALID_HANDLE_VALUE`
    const NO_HANDLE: isize = -1;

    let file = wide(file)?;
    let security = SecurityAttributes {
        length: std::mem::size_of::<SecurityAttributes>() as u32,
        security_descriptor: access_list.as_mut_ptr().cast(),
        inherit_handle: 0,
    };
    // SAFETY: `file` ends with a zero, and `security` points to a security descriptor that
    // lives through the call. No sharing and no template are asked for.
    let handle = unsafe {
        CreateFileW(
            file.as_ptr(),
            GENERIC_WRITE,
            0,
            &security,
            CREATE_NEW,
            ATTRIBUTE_NORMAL,
            ptr::null_mut(),
        )
    };
    if handle as isize == NO_HANDLE {
        return Err(io::Error::last_os_error());
    }
    Ok(handle)
}

/// Gives a file the access list that `access_list` read as it is. Windows writes the list as
/// given and works out nothing from the folder.
pub fn set_access_list(file: &Path, access_list: &mut [u64]) -> io::Result<()> {
    /// `SE_DACL_AUTO_INHERITED`: the list had entries from the folder worked out for it.
    const AUTO_INHERITED: u64 = 0x0400;
    /// `SE_DACL_AUTO_INHERIT_REQ`: asks to keep the mark above.
    const AUTO_INHERIT_ASKED: u64 = 0x0100;

    let shift = CONTROL_AT % 8 * 8;
    if access_list[CONTROL_AT / 8] & (AUTO_INHERITED << shift) != 0 {
        access_list[CONTROL_AT / 8] |= AUTO_INHERIT_ASKED << shift;
    }

    let file = wide(file)?;
    // SAFETY: `file` ends with a zero, and `access_list` is a security descriptor.
    let done = unsafe { SetFileSecurityW(file.as_ptr(), ACCESS_LIST, access_list.as_ptr().cast()) };
    if done == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::shell_execute;

    #[test]
    fn a_zero_character_is_refused() {
        assert!(shell_execute("https://example.com\0").is_err());
    }
}
