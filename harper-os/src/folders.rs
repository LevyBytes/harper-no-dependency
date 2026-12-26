//! The folders for a user's files, and paths as a user writes them.

use std::io;
use std::path::{Path, PathBuf};

#[cfg(windows)]
use crate::windows::{LOCAL_APP_DATA, PROFILE, ROAMING_APP_DATA, known_folder};

/// The folder for a user's settings: the one that `XDG_CONFIG_HOME` names or `~/.config` on
/// Linux, `~/Library/Application Support` on macOS, and the roaming application data on Windows.
pub fn config_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        known_folder(&ROAMING_APP_DATA)
    }
    #[cfg(target_os = "macos")]
    {
        application_support(home_dir())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        xdg_folder(std::env::var_os("XDG_CONFIG_HOME"), home_dir(), ".config")
    }
}

/// The folder for data that stays on this computer: the one that `XDG_DATA_HOME` names or
/// `~/.local/share` on Linux, `~/Library/Application Support` on macOS, and the local application
/// data on Windows.
pub fn data_local_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        known_folder(&LOCAL_APP_DATA)
    }
    #[cfg(target_os = "macos")]
    {
        application_support(home_dir())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        xdg_folder(
            std::env::var_os("XDG_DATA_HOME"),
            home_dir(),
            ".local/share",
        )
    }
}

fn home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        known_folder(&PROFILE)
    }
    #[cfg(unix)]
    {
        // The system's list of users can give a user an empty path.
        std::env::home_dir().filter(|home| !home.as_os_str().is_empty())
    }
}

/// The folder that an XDG variable names, or else a usual one in the home folder. The XDG Base
/// Directory Specification says to ignore a variable whose path is not absolute.
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn xdg_folder(
    variable: Option<std::ffi::OsString>,
    home: Option<PathBuf>,
    usual: &str,
) -> Option<PathBuf> {
    variable
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
        .or_else(|| home.map(|home| home.join(usual)))
}

#[cfg(any(test, target_os = "macos"))]
fn application_support(home: Option<PathBuf>) -> Option<PathBuf> {
    home.map(|home| home.join("Library/Application Support"))
}

/// Resolves a path as a user writes it in a setting. One that starts with `~` is in the home
/// folder, any other relative path is in `base`, or next to it when `base` is a file, and an
/// absolute path stays as it is. Fails when it needs the home folder and the system does not name
/// one.
pub fn resolve_in(path: impl AsRef<Path>, base: &Path) -> io::Result<PathBuf> {
    resolve(path.as_ref(), base, home_dir)
}

fn resolve(
    path: &Path,
    base: &Path,
    home: impl FnOnce() -> Option<PathBuf>,
) -> io::Result<PathBuf> {
    let Ok(rest) = path.strip_prefix("~") else {
        let folder = if base.is_file() {
            base.parent().unwrap_or(base)
        } else {
            base
        };
        return Ok(folder.join(path));
    };
    let home = home().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("no home folder for the path {}", path.display()),
        )
    })?;

    // Joining an empty path would add a separator.
    if rest.as_os_str().is_empty() {
        Ok(home)
    } else {
        Ok(home.join(rest))
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{application_support, resolve, xdg_folder};

    fn home() -> Option<PathBuf> {
        Some(PathBuf::from("/home/alice"))
    }

    fn resolved(path: &str) -> PathBuf {
        resolve(Path::new(path), Path::new("/work"), home).unwrap()
    }

    /// An absolute path, which looks different on Windows.
    fn absolute() -> PathBuf {
        std::env::current_dir().unwrap()
    }

    #[test]
    fn an_xdg_variable_names_its_folder() {
        assert_eq!(
            xdg_folder(Some(absolute().into()), home(), ".config"),
            Some(absolute())
        );
        assert_eq!(
            xdg_folder(Some(absolute().into()), None, ".config"),
            Some(absolute())
        );
    }

    #[test]
    fn other_xdg_folders_are_in_the_home_folder() {
        for variable in [None, Some("".into()), Some("relative/folder".into())] {
            assert_eq!(
                xdg_folder(variable, home(), ".config"),
                Some(PathBuf::from("/home/alice/.config"))
            );
        }

        assert_eq!(
            xdg_folder(None, home(), ".local/share"),
            Some(PathBuf::from("/home/alice/.local/share"))
        );
        assert_eq!(xdg_folder(None, None, ".config"), None);
    }

    #[test]
    fn macos_keeps_both_in_one_folder() {
        assert_eq!(
            application_support(home()),
            Some(PathBuf::from("/home/alice/Library/Application Support"))
        );
        assert_eq!(application_support(None), None);
    }

    #[cfg(windows)]
    #[test]
    fn known_folders_agree_with_the_environment() {
        let variable = |name: &str| std::env::var_os(name).map(PathBuf::from);

        assert_eq!(super::config_dir(), variable("APPDATA"));
        assert_eq!(super::data_local_dir(), variable("LOCALAPPDATA"));
        assert_eq!(super::home_dir(), variable("USERPROFILE"));
    }

    #[test]
    fn a_tilde_is_the_home_folder() {
        assert_eq!(resolved("~"), Path::new("/home/alice"));
        assert_eq!(resolved("~/"), Path::new("/home/alice"));
        assert_eq!(resolved("~/a/b.txt"), Path::new("/home/alice/a/b.txt"));
    }

    #[test]
    fn a_relative_path_is_in_the_base() {
        assert_eq!(resolved("a/b.txt"), Path::new("/work/a/b.txt"));
        assert_eq!(resolved("./b.txt"), Path::new("/work/b.txt"));
        assert_eq!(resolved("../b.txt"), Path::new("/work/../b.txt"));
        // Only a whole first part of `~` is special.
        assert_eq!(resolved("~bob/b.txt"), Path::new("/work/~bob/b.txt"));
        assert_eq!(resolved("a/~/b.txt"), Path::new("/work/a/~/b.txt"));
    }

    #[test]
    fn a_relative_path_is_next_to_a_file() {
        let file = std::env::current_exe().unwrap();

        assert_eq!(
            resolve(Path::new("b.txt"), &file, home).unwrap(),
            file.parent().unwrap().join("b.txt")
        );
    }

    #[test]
    fn an_absolute_path_stays() {
        let path = absolute().join("b.txt");
        assert_eq!(resolved(path.to_str().unwrap()), path);
    }

    #[test]
    fn a_tilde_without_a_home_folder_is_an_error() {
        let base = Path::new("/work");

        let error = resolve(Path::new("~/b.txt"), base, || None).unwrap_err();
        assert!(error.to_string().contains("~/b.txt"));
        assert!(resolve(Path::new("b.txt"), base, || None).is_ok());
    }
}
