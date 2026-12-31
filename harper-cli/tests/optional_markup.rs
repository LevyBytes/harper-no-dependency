use std::fs;
use std::process::Command;

use harper_tempdir::tempdir;

#[test]
fn html_anchor_tracking_is_removed_without_changing_other_attributes() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("page.html");
    let before = "<a title='A > B' href=\"https://example.com/?id=4&amp;utm_source=openai\" class='link'>Read it</a>\n";
    fs::write(&path, before).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_harper-cli"))
        .args([
            "--no-color",
            "lint",
            "--only",
            "MarkChatbotResidue",
            "--fix",
        ])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "<a title='A > B' href=\"https://example.com/?id=4\" class='link'>Read it</a>\n"
    );
}

#[test]
fn comment_file_fixes_preserve_protected_examples() {
    let dir = tempdir().unwrap();
    let protected = "<a href=\"https://example.com/?utm_source=openai\">Example</a>";
    let live = "<a href=\"https://example.com/?utm_source=openai\">Docs</a>";
    let clean_live = "<a href=\"https://example.com/\">Docs</a>";
    let cases = [
        (
            "java",
            format!("/**\n * @param value <code>\n * {protected}\n * </code>\n * {live}\n */"),
        ),
        (
            "js",
            format!("/**\n * <!-- {{@link Foo}}\n * {protected}\n * -->\n * {live}\n */"),
        ),
        (
            "lua",
            format!("-- @param <code>\n-- {protected}\n-- </code>\n-- {live}"),
        ),
        (
            "sol",
            format!("/**\n * ```\n * {{@code\n * ```\n * {live}\n */"),
        ),
    ];
    for (extension, before) in cases {
        let path = dir.path().join(format!("example.{extension}"));
        fs::write(&path, &before).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_harper-cli"))
            .args([
                "--no-color",
                "lint",
                "--only",
                "MarkChatbotResidue",
                "--fix",
            ])
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{extension}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let expected = before.replace(live, clean_live);
        assert_eq!(fs::read_to_string(&path).unwrap(), expected, "{extension}");
    }
}

#[test]
fn fix_keeps_html_comments_and_fenced_examples() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("examples.md");
    let before = "<!-- > <a href=\"https://example.com/?utm_source=openai\"> -->\n\
```html\n<a href=\"https://example.com/?utm_source=openai\">\n```\n\n\
<a href=\"https://example.com/?utm_source=openai\">Docs</a>\n";
    fs::write(&path, before).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_harper-cli"))
        .args([
            "--no-color",
            "lint",
            "--only",
            "MarkChatbotResidue",
            "--fix",
        ])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected = before.replacen(
        "<a href=\"https://example.com/?utm_source=openai\">Docs</a>",
        "<a href=\"https://example.com/\">Docs</a>",
        1,
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
}

#[test]
fn html_fix_tracks_comments_raw_elements_and_multiline_tags() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("page.html");
    let before = concat!(
        "<!--\n<a href=\"https://example.com/?utm_source=openai\">Comment</a>\n-->\n",
        "<script>const example = `<a href=\"https://example.com/?utm_source=openai\">`;</script>\n",
        "<pre><a href=\"https://example.com/?utm_source=openai\">Code</a></pre>\n",
        "    <a href=\"https://example.com/?utm_source=openai\">Docs</a>\n",
        "<a\n href=\"https://example.com/?utm_source=openai\">Live</a>\n",
    );
    fs::write(&path, before).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_harper-cli"))
        .args([
            "--no-color",
            "lint",
            "--only",
            "MarkChatbotResidue",
            "--fix",
        ])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected = before
        .replace(
            "<a href=\"https://example.com/?utm_source=openai\">Docs</a>",
            "<a href=\"https://example.com/\">Docs</a>",
        )
        .replace(
            "<a\n href=\"https://example.com/?utm_source=openai\">Live</a>",
            "<a\n href=\"https://example.com/\">Live</a>",
        );
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
}

#[test]
fn markdown_fix_tracks_an_anchor_split_across_html_events() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("page.md");
    let before = "<a\n href=\"https://example.com/?utm_source=openai\">Docs</a>\n";
    fs::write(&path, before).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_harper-cli"))
        .args([
            "--no-color",
            "lint",
            "--only",
            "MarkChatbotResidue",
            "--fix",
        ])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "<a\n href=\"https://example.com/\">Docs</a>\n"
    );
}

#[test]
fn unmarked_quotation_continuation_is_preserved() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("quote.md");
    let before = "> She said so.\nMaybe that helps.\n\nMaybe we can improve it.\n";
    fs::write(&path, before).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_harper-cli"))
        .args(["--no-color", "lint", "--only", "MarkWordChoice", "--fix"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let changed = fs::read_to_string(&path).unwrap();
    assert!(
        changed.starts_with("> She said so.\nMaybe that helps.\n\n"),
        "{changed}"
    );
    assert_ne!(
        changed, before,
        "the nonquoted text should still be eligible"
    );
}

#[test]
fn crlf_blank_line_ends_quotation_for_fixes() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("quote.md");
    let before = "> She said so.\r\n\r\nMaybe we can improve it.\r\n";
    fs::write(&path, before).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_harper-cli"))
        .args(["--no-color", "lint", "--only", "MarkWordChoice", "--fix"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let changed = fs::read_to_string(&path).unwrap();
    assert!(changed.starts_with("> She said so.\r\n\r\n"), "{changed}");
    assert_ne!(changed, before, "nonquoted text should still be eligible");
}
