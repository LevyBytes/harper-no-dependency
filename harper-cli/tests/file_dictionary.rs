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
    let subfolder = folder.join("sub");
    std::fs::create_dir(&subfolder).unwrap();
    let file = folder.join("notes.md");
    std::fs::write(&file, "The zorbleflux is big.\n").unwrap();

    let (known, messages) = knows_every_word(&folder, &file, &dictionaries);
    assert!(!known, "{messages}");

    let name = harper_os::document_file_name(&file);
    std::fs::write(dictionaries.join(name), "zorbleflux\n").unwrap();
    for (from, path) in [
        (&folder, file.as_path()),
        (&folder, Path::new("notes.md")),
        (&folder, Path::new("sub/../notes.md")),
        (&subfolder, Path::new("../notes.md")),
        (&subfolder, Path::new(".././sub/../notes.md")),
    ] {
        let (known, messages) = knows_every_word(from, path, &dictionaries);
        assert!(known, "{}: {messages}", path.display());
    }
}

/// `..` after a link to a folder is not the folder that holds the link, and the words come from the
/// dictionary of the file that is read.
#[cfg(unix)]
#[test]
fn a_parent_folder_after_a_link_is_that_of_its_target() {
    let folder = harper_tempdir::tempdir().unwrap();
    let folder = folder.path().canonicalize().unwrap();
    let dictionaries = folder.join("dictionaries");
    for new in [&dictionaries, &folder.join("elsewhere/target")] {
        std::fs::create_dir_all(new).unwrap();
    }
    std::os::unix::fs::symlink("elsewhere/target", folder.join("link")).unwrap();
    let file = folder.join("elsewhere/notes.md");
    for text in [&file, &folder.join("notes.md")] {
        std::fs::write(text, "The zorbleflux is big.\n").unwrap();
    }
    let name = harper_os::document_file_name(&file);
    std::fs::write(dictionaries.join(name), "zorbleflux\n").unwrap();

    let (known, messages) = knows_every_word(&folder, Path::new("link/../notes.md"), &dictionaries);
    assert!(known, "{messages}");
    let (known, messages) = knows_every_word(&folder, Path::new("notes.md"), &dictionaries);
    assert!(!known, "{messages}");
}
