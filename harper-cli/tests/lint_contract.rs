use std::fs;
use std::process::{Command, Output};

use harper_tempdir::tempdir;

fn lint(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_harper-cli"))
        .args(["--no-color", "lint"])
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn missing_paths_are_errors_but_literal_text_still_works() {
    let dir = tempdir().unwrap();
    let missing = dir.path().join("missing.md");
    let path = missing.to_str().unwrap();
    for args in [vec![path], vec!["--file", path]] {
        let output = lint(&args);
        assert!(!output.status.success(), "{args:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(path), "{stderr}");
        assert!(!stderr.contains("Lints were found"), "{stderr}");
    }
    assert!(lint(&["--quiet", "The car is red."]).status.success());
    let output = lint(&["--format", "json", "Node.js"]);
    let results: harper_json::Value = harper_json::from_slice(&output.stdout).unwrap();
    assert_eq!(results[0]["file"].as_str(), Some("<text>"));
    let output = lint(&["--format", "json", "Use \\n for a newline."]);
    let results: harper_json::Value = harper_json::from_slice(&output.stdout).unwrap();
    assert_eq!(results[0]["file"].as_str(), Some("<text>"));

    for missing in ["./draft notes.md", "draft.Rmd"] {
        let output = lint(&[missing]);
        assert!(!output.status.success(), "{missing}");
        assert!(String::from_utf8_lossy(&output.stderr).contains(missing));
    }
}

#[test]
fn mixed_file_inputs_keep_command_line_order() {
    let dir = tempdir().unwrap();
    let paths: Vec<_> = ["first.txt", "second.txt", "third.txt"]
        .into_iter()
        .map(|name| {
            let path = dir.path().join(name);
            fs::write(&path, "This is a apple.").unwrap();
            path
        })
        .collect();
    let args = [
        "--format",
        "json",
        paths[0].to_str().unwrap(),
        "--file",
        paths[1].to_str().unwrap(),
        paths[2].to_str().unwrap(),
    ];
    let output = lint(&args);
    let results: harper_json::Value = harper_json::from_slice(&output.stdout).unwrap();
    for (index, path) in paths.iter().enumerate() {
        assert_eq!(results[index]["file"].as_str(), path.to_str());
    }
}

#[cfg(unix)]
#[test]
fn non_utf8_file_extension_does_not_panic() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let dir = tempdir().unwrap();
    let path = dir.path().join(OsString::from_vec(b"notes.\xff".to_vec()));
    fs::write(&path, "The car is red.").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_harper-cli"))
        .args(["--no-color", "lint", "--format", "json", "--file"])
        .arg(&path)
        .output()
        .unwrap();
    assert_ne!(output.status.code(), Some(101));
    let _: harper_json::Value = harper_json::from_slice(&output.stdout).unwrap();
}

#[test]
fn unreadable_file_fails_after_reporting_its_error() {
    let dir = tempdir().unwrap();
    let bad = dir.path().join("invalid.txt");
    fs::write(&bad, [0xff, 0xfe]).unwrap();
    let output = lint(&["--format", "json", bad.to_str().unwrap()]);
    assert!(!output.status.success());
    let results: harper_json::Value = harper_json::from_slice(&output.stdout).unwrap();
    assert!(results[0]["error"].as_str().unwrap().contains("UTF-8"));
}

#[test]
fn unreadable_input_and_refused_weirpack_are_both_reported() {
    let dir = tempdir().unwrap();
    let missing = dir.path().join("missing.md");
    let bad_pack = dir.path().join("bad.weirpack");
    fs::write(&bad_pack, b"not a Weirpack").unwrap();
    let output = lint(&[
        "--format",
        "json",
        "--file",
        missing.to_str().unwrap(),
        "--weirpacks",
        bad_pack.to_str().unwrap(),
    ]);
    assert!(!output.status.success());
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(
        errors.contains("1 of 1 inputs could not be read"),
        "{errors}"
    );
    assert!(
        errors.contains("1 of 1 Weirpacks could not be used"),
        "{errors}"
    );
}

#[test]
fn unknown_only_rule_fails_before_linting() {
    let output = lint(&["--only", "NoSuchRule", "The car is red."]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Unknown rule in `--only`: NoSuchRule"));
}

#[test]
fn bom_word_list_recognizes_its_first_word() {
    let dir = tempdir().unwrap();
    let words = dir.path().join("words.txt");
    fs::write(&words, "\u{feff}Zygron\n").unwrap();
    let output = lint(&[
        "--only",
        "SpellCheck",
        "--user-dict-path",
        words.to_str().unwrap(),
        "Zygron is here.",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn quiet_suppresses_dictionary_notes() {
    let output = lint(&["--quiet", "The car is red."]);
    assert!(output.status.success());
    assert!(!String::from_utf8_lossy(&output.stderr).contains("Note:"));
}

#[test]
fn compact_findings_follow_source_order() {
    let output = lint(&["--format", "compact", "Definately a apple is here."]);
    assert!(!output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<_> = stdout.lines().collect();
    assert!(lines.len() >= 2, "{stdout}");
    assert!(lines[0].contains(":1:1:"), "{stdout}");
    assert!(lines[1].contains(":1:12:"), "{stdout}");
}
