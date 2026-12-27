use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use harper_core::weirpack::{Weirpack, WeirpackManifest};

/// Writes a pack with one rule, and maybe a word, and returns its path.
fn write_pack(folder: &Path, rule_name: &str, rule: &str, word: Option<&str>) -> PathBuf {
    let mut manifest = WeirpackManifest::new();
    manifest.set_author("Test Author");
    manifest.set_version("0.1.0");
    manifest.set_description("Test pack");
    manifest.set_license("MIT");

    let mut pack = Weirpack::new(manifest);
    pack.add_rule(rule_name, rule);
    if let Some(word) = word {
        pack.dictionary = Some(format!("1\n{word}\n"));
        pack.annotations = Some(r#"{"affixes": {}, "properties": {}}"#.to_string());
    }

    let path = folder.join(format!("{rule_name}.weirpack"));
    std::fs::write(&path, pack.to_bytes().unwrap()).unwrap();
    path
}

const GOOD_RULE: &str = r#"expr main (purple elephant)
let message "Say it in grey."
let description "Finds purple elephants."
let kind "Style"
let becomes "grey elephant"
"#;

/// Checks `text` with the packs and without anyone's saved words.
fn lint(folder: &Path, text: &str, packs: &[&Path]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_harper-cli"));
    command
        .args(["--no-color", "lint", "--format", "compact", text])
        .arg("--user-dict-path")
        .arg(folder.join("no_words.txt"))
        .arg("--file-dict-path")
        .arg(folder.join("no_words"));
    for pack in packs {
        command.arg("--weirpacks").arg(pack);
    }
    command.output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn packs_that_cannot_be_used_do_not_stop_the_others() {
    let folder = harper_tempdir::tempdir().unwrap();
    let good = write_pack(folder.path(), "PurpleElephant", GOOD_RULE, None);
    let broken_rule = write_pack(folder.path(), "BrokenRule", "expr main (", None);
    let damaged = folder.path().join("damaged.weirpack");
    std::fs::write(&damaged, b"not an archive").unwrap();

    let output = lint(
        folder.path(),
        "I saw an purple elephant today.",
        &[&damaged, &good, &broken_rule],
    );
    let (found, errors) = (text(&output.stdout), text(&output.stderr));

    assert!(!output.status.success());
    assert!(found.contains("PurpleElephant"), "{found}\n{errors}");
    assert!(found.contains("AnA"), "{found}\n{errors}");
    assert!(errors.contains("damaged.weirpack"), "{errors}");
    assert!(errors.contains("BrokenRule.weirpack"), "{errors}");
    assert!(!errors.contains("PurpleElephant.weirpack"), "{errors}");
    assert!(
        errors.contains("Lints were found, and 2 of 3 Weirpacks could not be used"),
        "{errors}"
    );
}

#[test]
fn a_refused_pack_is_a_failure_without_lints_too() {
    let folder = harper_tempdir::tempdir().unwrap();
    let good = write_pack(folder.path(), "PurpleElephant", GOOD_RULE, None);
    let damaged = folder.path().join("damaged.weirpack");
    std::fs::write(&damaged, b"not an archive").unwrap();
    let clean = "The elephant is big.";

    let output = lint(folder.path(), clean, &[&good]);
    assert!(output.status.success(), "{}", text(&output.stderr));

    let output = lint(folder.path(), clean, &[&good, &damaged]);
    let errors = text(&output.stderr);
    assert!(!output.status.success());
    assert!(
        errors.contains("Error: 1 of 2 Weirpacks could not be used"),
        "{errors}"
    );
}

#[test]
fn the_words_of_a_pack_are_known() {
    let folder = harper_tempdir::tempdir().unwrap();
    let plain = write_pack(folder.path(), "Plain", GOOD_RULE, None);
    let words = write_pack(folder.path(), "Words", GOOD_RULE, Some("zorbleflux"));
    let sentence = "The zorbleflux is big.";

    let without = lint(folder.path(), sentence, &[&plain]);
    assert!(
        text(&without.stdout).contains("SpellCheck"),
        "{}",
        text(&without.stdout)
    );

    let with = lint(folder.path(), sentence, &[&words]);
    assert!(
        with.status.success(),
        "{}\n{}",
        text(&with.stdout),
        text(&with.stderr)
    );
}
