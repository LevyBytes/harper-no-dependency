//! Opening a URL with the program that the user has for it.

use std::io;
#[cfg(any(test, unix))]
use std::process::{Command, Stdio};

/// Opens a URL, or a file, with the program that the user's desktop has for it. The caller waits
/// until that program has started, and on some desktops until it is closed again.
///
/// The URL can come from a document that someone else wrote, so the program gets it as one
/// argument, and no command shell reads it.
pub fn open_url(url: &str) -> io::Result<()> {
    #[cfg(windows)]
    {
        crate::windows::shell_execute(url)
    }
    #[cfg(target_os = "macos")]
    {
        run_first(macos_launchers(url))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        run_first(launchers(url, is_wsl()))
    }
}

#[cfg(any(test, target_os = "macos"))]
fn macos_launchers(url: &str) -> Vec<Command> {
    vec![command("/usr/bin/open", &[url])]
}

/// The programs that open a URL on one desktop or another, the most general ones first.
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn launchers(url: &str, is_wsl: bool) -> Vec<Command> {
    let mut launchers = vec![
        command("xdg-open", &[url]),
        command("gio", &["open", url]),
        command("gnome-open", &[url]),
        command("kde-open", &[url]),
    ];
    if is_wsl {
        launchers.insert(0, command("wslview", &[url]));
    }
    launchers
}

/// Whether this is a Linux inside Windows, where the user's browser is the one of Windows.
#[cfg(all(unix, not(target_os = "macos")))]
fn is_wsl() -> bool {
    std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .is_ok_and(|release| release.to_lowercase().contains("microsoft"))
}

#[cfg(any(test, unix))]
fn command(program: &str, arguments: &[&str]) -> Command {
    let mut command = Command::new(program);
    command.args(arguments);
    command
}

/// Runs one command after another until one succeeds.
#[cfg(any(test, unix))]
fn run_first(commands: Vec<Command>) -> io::Result<()> {
    let mut failures = Vec::new();

    for mut command in commands {
        // Standard input and output can carry the language server's protocol.
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let failure = match command.status() {
            Ok(status) if status.success() => return Ok(()),
            Ok(status) => status.to_string(),
            Err(err) => err.to_string(),
        };
        let program = command.get_program().to_string_lossy();
        failures.push(format!("{program}: {failure}"));
    }

    Err(io::Error::other(failures.join(", ")))
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::{command, launchers, macos_launchers, run_first};

    /// A URL with characters that mean something to a shell.
    const URL: &str = "https://example.com/?a=b&c=$(d);e|f";

    fn words(command: &Command) -> Vec<String> {
        std::iter::once(command.get_program())
            .chain(command.get_args())
            .map(|word| word.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn linux_programs_and_their_order() {
        let desktop = [
            vec!["xdg-open", URL],
            vec!["gio", "open", URL],
            vec!["gnome-open", URL],
            vec!["kde-open", URL],
        ];

        let found: Vec<_> = launchers(URL, false).iter().map(words).collect();
        assert_eq!(found, desktop);

        let found: Vec<_> = launchers(URL, true).iter().map(words).collect();
        assert_eq!(found[0], ["wslview", URL]);
        assert_eq!(found[1..], desktop);
    }

    #[test]
    fn macos_program() {
        let found: Vec<_> = macos_launchers(URL).iter().map(words).collect();
        assert_eq!(found, [["/usr/bin/open", URL]]);
    }

    #[test]
    fn the_first_success_ends_the_search() {
        // This program of tests can list them, and fails for an option it does not know.
        let tests = std::env::current_exe().unwrap();
        let tests = tests.to_str().unwrap();

        assert!(
            run_first(vec![
                command("harper-has-no-such-program", &[]),
                command(tests, &["--no-such-option"]),
                command(tests, &["--list"]),
            ])
            .is_ok()
        );
    }

    #[test]
    fn a_failure_tells_what_was_tried() {
        let tests = std::env::current_exe().unwrap();
        let tests = tests.to_str().unwrap();

        let error = run_first(vec![
            command("harper-has-no-such-program", &[]),
            command(tests, &["--no-such-option"]),
        ])
        .unwrap_err()
        .to_string();

        assert!(error.contains("harper-has-no-such-program: "), "{error}");
        assert!(error.contains(&format!("{tests}: exit")), "{error}");
    }
}
