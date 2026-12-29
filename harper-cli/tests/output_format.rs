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

/// The rules that a compact report names, in order.
fn rules_of(options: &[&str], text: &str) -> Vec<String> {
    let output = harper_cli()
        .args(["--no-color", "lint", "--format", "compact"])
        .args(options)
        .arg(text)
        .output()
        .unwrap();

    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| Some(line.split("::").nth(1)?.split(':').next()?.to_owned()))
        .collect()
}

const SLOP_AND_MARKS: &str = "We delve into the p\u{0430}yment\u{200B} flow.";

#[test]
fn slop_and_mark_rules_are_off_by_default() {
    let rules = rules_of(&[], SLOP_AND_MARKS);
    assert!(
        !rules
            .iter()
            .any(|rule| rule.starts_with("Slop") || rule.starts_with("Mark")),
        "{rules:?}"
    );
}

#[test]
fn enable_turns_rules_on_by_name_and_by_group() {
    let has =
        |options: &[&str], rule: &str| rules_of(options, SLOP_AND_MARKS).iter().any(|r| r == rule);

    assert!(has(&["--enable", "SlopWords"], "SlopWords"));
    assert!(!has(&["--enable", "SlopWords"], "MarkInvisibleCharacters"));

    for rule in [
        "SlopWords",
        "MarkInvisibleCharacters",
        "MarkLookalikeLetters",
    ] {
        assert!(has(&["--enable", "slop,MarkCleanup"], rule), "{rule}");
    }

    // `--ignore` still wins, and `--only` takes a group too.
    assert!(!has(
        &["--enable", "Slop", "--ignore", "SlopWords"],
        "SlopWords"
    ));
    assert!(has(&["--only", "Slop"], "SlopWords"));
}

const MARKED: &str = "We did it in order to save time\u{200B}. Maybe that helps.";
const CLEANED: &str = "We did it to save time. Perhaps that helps.";

#[test]
fn fix_needs_the_rules_to_apply() {
    let output = harper_cli()
        .args(["--no-color", "lint", "--fix", MARKED])
        .output()
        .unwrap();

    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("`--fix` needs `--only`"));
}

#[test]
fn only_and_enable_do_not_go_together() {
    for fix in [&["--fix"][..], &[]] {
        let output = harper_cli()
            .args(["--no-color", "lint", "--only", "MarkOddSpaces"])
            .args(["--enable", "MarkInvisibleCharacters"])
            .args(fix)
            .arg(MARKED)
            .output()
            .unwrap();

        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains("`--enable` does not go with it"));
    }
}

#[test]
fn fix_leaves_markup_between_the_words_of_a_lint() {
    let root = harper_tempdir::tempdir().unwrap();
    let file = root.path().join("note.md");
    let text = "We are chalk **full** of errors, and chalk full of hope.\n";
    std::fs::write(&file, text).unwrap();

    let output = harper_cli()
        .current_dir(root.path())
        .args(["--no-color", "lint", "--only", "ChockFull", "--fix"])
        .arg("note.md")
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&output.stderr);

    assert!(output.status.success(), "{report}");
    assert!(report.contains("note.md: 1 fixes applied"), "{report}");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "We are chalk **full** of errors, and chock-full of hope.\n"
    );
}

#[test]
fn fix_joins_the_lines_of_a_comment() {
    let root = harper_tempdir::tempdir().unwrap();
    let file = root.path().join("main.rs");
    std::fs::write(&file, "// We are chalk\n// full of errors.\nfn main() {}\n").unwrap();

    let output = harper_cli()
        .current_dir(root.path())
        .args(["--no-color", "lint", "--only", "ChockFull", "--fix"])
        .arg("main.rs")
        .output()
        .unwrap();

    assert!(output.status.success());
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "// We are chock-full of errors.\nfn main() {}\n"
    );
}

#[test]
fn fix_prints_text_that_has_no_file() {
    let output = harper_cli()
        .args([
            "--no-color",
            "lint",
            "--only",
            "MarkCleanup",
            "--fix",
            MARKED,
        ])
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&output.stderr);

    assert!(output.status.success(), "{report}");
    assert_eq!(String::from_utf8(output.stdout).unwrap(), CLEANED);
    assert!(
        report.contains("3 fixes applied: MarkInvisibleCharacters 1, MarkWordChoice 2"),
        "{report}"
    );
    assert!(
        report.contains("the changes reach 8 of 11 words (72%)"),
        "{report}"
    );
}

#[test]
fn fix_writes_a_file_back_and_applies_only_the_named_rules() {
    let root = harper_tempdir::tempdir().unwrap();
    let file = root.path().join("note.md");
    std::fs::write(&file, MARKED).unwrap();

    let output = harper_cli()
        .current_dir(root.path())
        .args([
            "--no-color",
            "lint",
            "--only",
            "MarkInvisibleCharacters",
            "--fix",
            "note.md",
        ])
        .output()
        .unwrap();

    assert!(output.status.success());
    assert!(output.stdout.is_empty());
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        MARKED.replace('\u{200B}', "")
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("note.md: 1 fixes applied"));
}

#[test]
fn fix_prints_several_texts_apart_and_in_their_order() {
    const SECOND: &str = "Maybe it rains\u{200B}.";

    for _ in 0..4 {
        let output = harper_cli()
            .args(["--no-color", "lint", "--only", "MarkCleanup", "--fix"])
            .args([MARKED, SECOND, MARKED])
            .output()
            .unwrap();

        assert!(output.status.success());
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!("{CLEANED}\nPerhaps it rains.\n{CLEANED}\n")
        );
    }
}

#[test]
fn a_file_that_cannot_be_read_fails_a_run_that_changes_files() {
    let root = harper_tempdir::tempdir().unwrap();
    // Not UTF-8.
    std::fs::write(root.path().join("broken.md"), [b'a', 0xff, 0xfe]).unwrap();
    let file = root.path().join("note.md");

    for (options, text) in [
        (&["--only", "MarkInvisibleCharacters", "--fix"][..], MARKED),
        (&["--unhaper", "--unhaper-rate", "50"][..], PLAIN),
    ] {
        std::fs::write(&file, text).unwrap();
        let output = harper_cli()
            .current_dir(root.path())
            .args(["--no-color", "lint"])
            .args(options)
            .args(["broken.md", "note.md"])
            .output()
            .unwrap();
        let report = String::from_utf8_lossy(&output.stderr);

        assert!(!output.status.success(), "{report}");
        assert!(report.contains("broken.md: "), "{report}");
        assert!(
            report.contains("1 of 2 inputs could not be read"),
            "{report}"
        );

        // The file that was read has its fix or its edits.
        let changed = std::fs::read_to_string(&file).unwrap();
        if text == MARKED {
            assert_eq!(changed, MARKED.replace('\u{200B}', ""));
        } else {
            assert_ne!(changed, PLAIN);
            assert!(report.contains("edits made by --unhaper"), "{report}");
        }
    }

    assert_eq!(
        std::fs::read(root.path().join("broken.md")).unwrap(),
        [b'a', 0xff, 0xfe]
    );
}

/// What `lint` prints for a text with the options.
fn changed(options: &[&str], text: &str) -> String {
    let output = harper_cli()
        .args(["--no-color", "lint"])
        .args(options)
        .arg(text)
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn fix_keeps_a_fix_under_a_lint_without_one() {
    // `SlopPuffery` flags "plays a vital role" and has no fix for it.
    assert_eq!(
        changed(
            &["--only", "MarkWordChoice,SlopPuffery", "--fix"],
            "It plays a vital role in the system."
        ),
        "It plays a crucial role in the system."
    );
}

#[test]
fn an_insertion_and_a_replacement_at_one_place() {
    for seed in ["1", "2", "3", "4", "5", "6"] {
        let text = changed(
            &[
                "--only",
                "MissingIndefiniteArticle",
                "--fix",
                "--unhaper",
                "--unhaper-rate",
                "50",
                "--seed",
                seed,
            ],
            "This is problem.",
        );
        assert!(text.ends_with(" a problem."), "{text}");
    }
}

#[test]
fn unhaper_stays_out_of_the_reach_of_a_fix() {
    let text = changed(
        &[
            "--only",
            "MarkWordChoice",
            "--fix",
            "--unhaper",
            "--unhaper-rate",
            "50",
        ],
        "Maybe the people write their simple report about their work before the meeting.",
    );
    assert!(text.starts_with("Perhaps the people write "), "{text}");
}

#[test]
fn unhaper_leaves_code_and_headings_of_text_inputs() {
    let code = "`their people believe that their people believe that their people believe that`";
    let heading = "# the report about their people and their simple work";

    for seed in ["1", "2", "3", "4"] {
        let options = ["--unhaper", "--unhaper-rate", "50", "--seed", seed];
        assert_eq!(changed(&options, code), code);
        assert_eq!(changed(&options, heading), heading);
    }

    // The same from standard input.
    let mut child = harper_cli()
        .args(["--no-color", "lint", "--unhaper", "--unhaper-rate", "50"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let text = format!("{heading}\n\nUse {code} here.\n");
    std::io::Write::write_all(&mut child.stdin.take().unwrap(), text.as_bytes()).unwrap();
    let output = child.wait_with_output().unwrap();

    assert!(output.status.success());
    let printed = String::from_utf8(output.stdout).unwrap();
    assert!(printed.starts_with(&format!("{heading}\n\n")), "{printed}");
    assert!(printed.contains(code), "{printed}");
}

const PLAIN: &str = "the team wanted a simple report, and their manager asked for it before the meeting. it doesn't take long to write something useful when people believe that the numbers are right. then the whole group agreed that a different approach would probably work better than the first one.";

fn unhaper(options: &[&str]) -> (String, String) {
    let output = harper_cli()
        .args(["--no-color", "lint", "--unhaper"])
        .args(options)
        .arg(PLAIN)
        .output()
        .unwrap();

    assert!(output.status.success());
    (
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn unhaper_makes_the_same_edits_for_the_same_seed() {
    let (text, report) = unhaper(&["--unhaper-rate", "20"]);

    assert_ne!(text, PLAIN);
    assert!(
        report.contains("edits made by --unhaper: typos "),
        "{report}"
    );
    assert!(report.contains(", fillers "), "{report}");
    assert!(report.contains("the changes reach "), "{report}");
    assert!(!report.contains("fixes applied"), "{report}");

    assert_eq!(unhaper(&["--unhaper-rate", "20"]).0, text);
    assert_ne!(unhaper(&["--unhaper-rate", "20", "--seed", "9"]).0, text);
}

#[test]
fn unhaper_makes_more_edits_at_a_higher_rate() {
    let changed_words = |rate: &str| {
        let (text, _) = unhaper(&["--unhaper-rate", rate]);
        PLAIN
            .split(' ')
            .filter(|word| !text.split(' ').any(|other| other == *word))
            .count()
    };

    assert!(changed_words("2") < changed_words("30"));
}

#[test]
fn unhaper_goes_with_fix_and_has_a_range_for_its_rate() {
    let output = harper_cli()
        .args(["--no-color", "lint", "--only", "MarkCleanup", "--fix"])
        .args(["--unhaper", "--unhaper-rate", "20", PLAIN])
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success());
    assert!(report.contains("fixes applied: MarkWordChoice"), "{report}");
    assert!(report.contains("edits made by --unhaper"), "{report}");

    let output = harper_cli()
        .args([
            "--no-color",
            "lint",
            "--unhaper",
            "--unhaper-rate",
            "80",
            PLAIN,
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("`--unhaper-rate` is from 1 to 50"));
}
