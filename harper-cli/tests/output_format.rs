use std::io::Write;
use std::path::{MAIN_SEPARATOR, Path};
use std::process::Command;

fn harper_cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_harper-cli"))
}

/// Input that triggers at least one lint ("an test" → AnA rule).
const BAD_INPUT: &str = "This is an test.";

#[test]
fn json_format_is_valid_json() {
    let output = harper_cli()
        .args(["--no-color", "lint", "--format", "json", BAD_INPUT])
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: harper_json::Value = harper_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("invalid JSON output: {e}\nstdout: {stdout}"));

    let arr = parsed.as_array().expect("top-level should be an array");
    assert_eq!(arr.len(), 1, "single input should produce one result");

    let first = &arr[0];
    assert!(
        first.get("file").is_some(),
        "result should have a 'file' field"
    );
    assert!(
        first.get("lint_count").is_some(),
        "result should have a 'lint_count' field"
    );
    assert!(
        first.get("lints").is_some(),
        "result should have a 'lints' field"
    );

    let lints = first["lints"].as_array().unwrap();
    assert!(!lints.is_empty(), "should have at least one lint");

    let lint = &lints[0];
    assert!(lint.get("rule").is_some());
    assert!(lint.get("kind").is_some());
    assert!(lint.get("line").is_some());
    assert!(lint.get("column").is_some());
    assert!(lint.get("message").is_some());
    assert!(lint.get("suggestions").is_some());
}

#[test]
fn json_format_no_ansi() {
    let output = harper_cli()
        .args(["lint", "--format", "json", BAD_INPUT])
        .env_remove("NO_COLOR")
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);

    // Check raw bytes for ESC
    assert!(
        !output.stdout.contains(&0x1b),
        "JSON output should never contain raw ANSI escape bytes"
    );

    // Also check for escaped ANSI in JSON string values (e.g. \\u001b)
    assert!(
        !stdout.contains("\\u001b") && !stdout.contains("\\x1b"),
        "JSON output should not contain escaped ANSI sequences in values"
    );
}

/// Regression test: directory inputs with color enabled must not leak
/// ANSI escapes into JSON `file` fields or compact output paths.
#[test]
fn json_directory_paths_no_ansi() {
    let dir = harper_tempdir::tempdir().unwrap();
    let file_path = dir.path().join("bad.md");
    {
        let mut f = std::fs::File::create(&file_path).unwrap();
        write!(f, "{BAD_INPUT}").unwrap();
    }

    // Run with color explicitly enabled (no --no-color, NO_COLOR removed)
    let output = harper_cli()
        .args(["lint", "--format", "json", dir.path().to_str().unwrap()])
        .env_remove("NO_COLOR")
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: harper_json::Value = harper_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("invalid JSON from directory lint: {e}\nstdout: {stdout}"));

    let arr = parsed.as_array().expect("top-level should be an array");
    assert!(!arr.is_empty(), "should have at least one file result");

    for entry in arr {
        let file_val = entry["file"].as_str().expect("file should be a string");
        assert!(
            !file_val.contains('\x1b'),
            "JSON file field must not contain ANSI escapes, got: {file_val:?}"
        );
    }
}

#[test]
fn compact_directory_paths_no_ansi() {
    let dir = harper_tempdir::tempdir().unwrap();
    let file_path = dir.path().join("bad.md");
    {
        let mut f = std::fs::File::create(&file_path).unwrap();
        write!(f, "{BAD_INPUT}").unwrap();
    }

    // Run with color explicitly enabled
    let output = harper_cli()
        .args(["lint", "--format", "compact", dir.path().to_str().unwrap()])
        .env_remove("NO_COLOR")
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.contains('\x1b'),
        "compact output must not contain ANSI escapes in paths"
    );
}

#[test]
fn compact_format_one_line_per_lint() {
    let output = harper_cli()
        .args(["--no-color", "lint", "--format", "compact", BAD_INPUT])
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(
        !lines.is_empty(),
        "compact output should have at least one line"
    );

    for line in &lines {
        // Each line should match the pattern: source:line:col: Kind::Rule: message
        let parts: Vec<&str> = line.splitn(4, ':').collect();
        assert!(
            parts.len() >= 4,
            "compact line should have at least 4 colon-separated parts: {line}"
        );
    }
}

#[test]
fn default_format_unchanged() {
    let output = harper_cli()
        .args(["--no-color", "lint", "--format", "default", BAD_INPUT])
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    // Default format should include the Ariadne report header and lint count
    assert!(
        stdout.contains("lints") || stdout.contains("No lints found"),
        "default format should include lint count summary"
    );
}

/// Checks the paths from `folder`, and returns what is printed.
fn lint_from(folder: &Path, options: &[&str], paths: &[&str]) -> String {
    let output = harper_cli()
        .current_dir(folder)
        .args(options)
        .args(paths)
        .env_remove("NO_COLOR")
        .output()
        .unwrap();
    String::from_utf8(output.stdout).unwrap()
}

/// Two folders, each with a `README.md` that has a lint.
fn two_readmes() -> harper_tempdir::TempDir {
    let root = harper_tempdir::tempdir().unwrap();
    for folder in ["docs/one", "docs/two"] {
        let folder = root.path().join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("README.md"), BAD_INPUT).unwrap();
    }
    root
}

#[test]
fn files_with_the_same_name_are_told_apart() {
    let root = two_readmes();
    let paths = ["docs/one/README.md", "docs/two/README.md"];

    let compact = lint_from(root.path(), &["lint", "--format", "compact"], &paths);
    let json = lint_from(root.path(), &["lint", "--format", "json"], &paths);
    let json: harper_json::Value = harper_json::from_str(&json).unwrap();
    let default = lint_from(root.path(), &["--no-color", "lint"], &paths);
    for (i, path) in paths.iter().enumerate() {
        assert!(compact.contains(&format!("{path}:1:9: ")), "{compact}");
        assert_eq!(json[i]["file"].as_str(), Some(*path));
        // The line with the number of lints, and the head of the report.
        assert!(default.contains(&format!("{path}: 1 lints")), "{default}");
        assert!(default.contains(&format!("[ {path}:1:1 ]")), "{default}");
    }
}

#[test]
fn files_of_a_folder_are_named_with_its_whole_path() {
    let root = two_readmes();
    let one = root.path().join("docs/one");

    for (from, folder) in [(root.path(), "docs/one"), (&one, "."), (&one, "../two")] {
        let compact = lint_from(from, &["lint", "--format", "compact"], &[folder]);
        let path = format!("{folder}{MAIN_SEPARATOR}README.md:1:9: ");
        assert!(compact.starts_with(&path), "{path} is not in {compact}");
    }
}

#[test]
fn folders_are_in_color_and_the_file_name_is_not() {
    let root = two_readmes();

    let output = lint_from(root.path(), &["lint"], &["docs/one/README.md"]);
    assert!(
        output.contains("\x1b[33mdocs/one/\x1b[0mREADME.md: 1 lints"),
        "{output}"
    );
}

/// Regression test for #4513: files in a directory are linted in parallel,
/// but each file's report must still be printed in one piece.
#[test]
fn directory_reports_do_not_interleave() {
    let dir = harper_tempdir::tempdir().unwrap();
    let file_count = 32;
    for i in 0..file_count {
        let mut f = std::fs::File::create(dir.path().join(format!("f{i}.md"))).unwrap();
        write!(f, "{BAD_INPUT}").unwrap();
    }

    let output = harper_cli()
        .args([
            "--no-color",
            "lint",
            "--format",
            "default",
            dir.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);

    // Each report starts with a "<path>: N lints" line and ends with a "rules:" line
    // followed by the rule counts. No other report may start in between.
    let mut lines = stdout.lines();
    let mut reports = 0;
    while let Some(line) = lines.next() {
        if !line.ends_with(" lints") {
            continue;
        }
        reports += 1;
        loop {
            let line = lines
                .next()
                .unwrap_or_else(|| panic!("report cut short:\n{stdout}"));
            assert!(
                !line.ends_with(" lints"),
                "a report started inside another one:\n{stdout}"
            );
            if line == "rules:" {
                lines.next();
                break;
            }
        }
    }

    assert_eq!(reports, file_count, "missing reports:\n{stdout}");
}
