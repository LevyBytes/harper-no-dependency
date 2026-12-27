use std::path::Path;
use std::process::Command;

/// Checks a file in `folder` with the dictionaries of single files in `dictionaries`, and returns
/// whether every word was known, with the messages.
fn knows_every_word(folder: &Path, file: &Path, dictionaries: &Path) -> (bool, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_harper-cli"))
        .current_dir(folder)
        .args(["--no-color", "lint", "--format", "compact"])
        .arg(file)
        .arg("--user-dict-path")
        .arg(folder.join("no_words.txt"))
        .arg("--file-dict-path")
        .arg(dictionaries)
        .output()
        .unwrap();
    let messages = [output.stdout, output.stderr].concat();
    let messages = String::from_utf8_lossy(&messages).into_owned();
    (!messages.contains("SpellCheck"), messages)
}

/// harper-ls saves the words of a file under the name that `harper_os::document_file_name` gives.
#[test]
fn words_that_the_language_server_saved_are_known() {
    let folder = harper_tempdir::tempdir().unwrap();
    // The folder as the system names it, as in the paths that programs make of relative ones.
    let folder = std::path::absolute(folder.path()).unwrap();
    let dictionaries = folder.join("dictionaries");
    std::fs::create_dir(&dictionaries).unwrap();
    let file = folder.join("notes.md");
    std::fs::write(&file, "The zorbleflux is big.\n").unwrap();

    let (known, messages) = knows_every_word(&folder, &file, &dictionaries);
    assert!(!known, "{messages}");

    let name = harper_os::document_file_name(&file);
    std::fs::write(dictionaries.join(name), "zorbleflux\n").unwrap();
    for path in [file.as_path(), Path::new("notes.md")] {
        let (known, messages) = knows_every_word(&folder, path, &dictionaries);
        assert!(known, "{}: {messages}", path.display());
    }
}
