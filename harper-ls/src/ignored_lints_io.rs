use std::fs;
use std::path::Path;

use harper_core::IgnoredLints;
use harper_error::Result;

/// Save the contents of a dictionary to a file.
/// Ensures that the path to the destination exists.
pub fn save_ignored_lints(path: impl AsRef<Path>, ignored_lints: &IgnoredLints) -> Result<()> {
    if let Some(parent) = path.as_ref().parent() {
        fs::create_dir_all(parent)?;
    }

    fs::write(path, harper_json::to_string_pretty(ignored_lints))?;

    Ok(())
}

/// Load ignored lints from a file on disk.
pub fn load_ignored_lints(path: impl AsRef<Path>) -> Result<IgnoredLints> {
    Ok(harper_json::from_slice(&fs::read(path)?)?)
}
