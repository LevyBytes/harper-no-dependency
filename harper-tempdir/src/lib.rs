//! Temporary folders for tests: each is created empty under the system temporary folder with a
//! name no other process or test uses, and removed with its contents when dropped.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// A folder that is removed, with everything in it, when this value is dropped.
#[derive(Debug)]
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // Removal can fail if a test still holds a file open; the folder is then left behind.
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Creates a new, empty temporary folder.
pub fn tempdir() -> io::Result<TempDir> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let base = std::env::temp_dir();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());

    for _ in 0..100 {
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let name = format!("harper-{}-{nanos:x}-{count}", std::process::id());
        let path = base.join(name);
        match std::fs::create_dir(&path) {
            Ok(()) => return Ok(TempDir { path }),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not find an unused temporary folder name",
    ))
}

#[cfg(test)]
mod tests {
    use super::tempdir;

    #[test]
    fn created_empty_and_removed_on_drop() {
        let dir = tempdir().unwrap();
        let path = dir.path().to_path_buf();
        assert!(path.is_dir());
        assert_eq!(std::fs::read_dir(&path).unwrap().count(), 0);
        std::fs::create_dir(path.join("inner")).unwrap();
        std::fs::write(path.join("inner").join("file.txt"), "x").unwrap();
        drop(dir);
        assert!(!path.exists());
    }

    #[test]
    fn names_are_unique() {
        let a = tempdir().unwrap();
        let b = tempdir().unwrap();
        assert_ne!(a.path(), b.path());
    }
}
