use crate::{Event, Tag, parse, push_html};

/// Events as `start..end kind`, one per line, for compact comparisons.
fn outline(source: &str) -> Vec<String> {
    parse(source)
        .into_iter()
        .map(|(event, range)| {
            let kind = match &event {
                Event::Start(tag) => format!("+{}", tag_name(tag)),
                Event::End(tag) => format!("-{}", tag_name(tag)),
                Event::Text(_) => "Text".to_owned(),
                Event::Code(_) => "Code".to_owned(),
                Event::InlineMath(_) => "InlineMath".to_owned(),
                Event::DisplayMath(_) => "DisplayMath".to_owned(),
                Event::Html(_) => "Html".to_owned(),
                Event::InlineHtml(_) => "InlineHtml".to_owned(),
                Event::SoftBreak => "SoftBreak".to_owned(),
                Event::HardBreak => "HardBreak".to_owned(),
                Event::Rule => "Rule".to_owned(),
                Event::TaskListMarker(_) => "Task".to_owned(),
                Event::FootnoteReference(_) => "FootRef".to_owned(),
            };
            format!("{}..{} {kind}", range.start, range.end)
        })
        .collect()
}

fn tag_name(tag: &Tag) -> &'static str {
    match tag {
        Tag::Paragraph => "Paragraph",
        Tag::Heading(_) => "Heading",
        Tag::BlockQuote => "BlockQuote",
        Tag::CodeBlock(_) => "CodeBlock",
        Tag::HtmlBlock => "HtmlBlock",
        Tag::List(_) => "List",
        Tag::Item => "Item",
        Tag::FootnoteDefinition(_) => "FootnoteDefinition",
        Tag::Table(_) => "Table",
        Tag::TableHead => "TableHead",
        Tag::TableRow => "TableRow",
        Tag::TableCell => "TableCell",
        Tag::Emphasis => "Emphasis",
        Tag::Strong => "Strong",
        Tag::Strikethrough => "Strikethrough",
        Tag::Superscript => "Superscript",
        Tag::Subscript => "Subscript",
        Tag::Link { .. } => "Link",
        Tag::Image { .. } => "Image",
        Tag::MetadataBlock => "MetadataBlock",
        Tag::DefinitionList => "DefinitionList",
        Tag::DefinitionListTitle => "DefinitionListTitle",
        Tag::DefinitionListDefinition => "DefinitionListDefinition",
    }
}

fn check(source: &str, expected: &[&str]) {
    let actual = outline(source);
    assert_eq!(actual, expected, "\nsource: {source:?}");
}

#[test]
fn emphasis_breaks_escapes_and_entities() {
    check(
        "a *b* c\nd  \ne \\*f AT&amp;T x&foo;y **",
        &[
            "0..37 +Paragraph",
            "0..2 Text",
            "2..5 +Emphasis",
            "3..4 Text",
            "2..5 -Emphasis",
            "5..7 Text",
            "7..8 SoftBreak",
            "8..9 Text",
            "9..12 HardBreak",
            "12..14 Text",
            "15..20 Text",
            "20..25 Text",
            "25..37 Text",
            "0..37 -Paragraph",
        ],
    );
}

#[test]
fn tight_and_loose_lists() {
    check(
        "- one\n- two\n\n  para\n- three",
        &[
            "0..27 +List",
            "0..6 +Item",
            "2..6 +Paragraph",
            "2..5 Text",
            "2..6 -Paragraph",
            "0..6 -Item",
            "6..20 +Item",
            "8..12 +Paragraph",
            "8..11 Text",
            "8..12 -Paragraph",
            "15..20 +Paragraph",
            "15..19 Text",
            "15..20 -Paragraph",
            "6..20 -Item",
            "20..27 +Item",
            "22..27 +Paragraph",
            "22..27 Text",
            "22..27 -Paragraph",
            "20..27 -Item",
            "0..27 -List",
        ],
    );
    check(
        "- [ ] todo\n- [x] done",
        &[
            "0..21 +List",
            "0..11 +Item",
            "2..5 Task",
            "6..10 Text",
            "0..11 -Item",
            "11..21 +Item",
            "13..16 Task",
            "17..21 Text",
            "11..21 -Item",
            "0..21 -List",
        ],
    );
}

#[test]
fn code_html_and_links() {
    check(
        "a `code` b ``x`y`` c",
        &[
            "0..20 +Paragraph",
            "0..2 Text",
            "2..8 Code",
            "8..11 Text",
            "11..18 Code",
            "18..20 Text",
            "0..20 -Paragraph",
        ],
    );
    check(
        "ok <b>bold</b> <http://z> [[Wiki|shown]]",
        &[
            "0..40 +Paragraph",
            "0..3 Text",
            "3..6 InlineHtml",
            "6..10 Text",
            "10..14 InlineHtml",
            "14..15 Text",
            "15..25 +Link",
            "16..24 Text",
            "15..25 -Link",
            "25..26 Text",
            "26..40 +Link",
            "33..38 Text",
            "26..40 -Link",
            "0..40 -Paragraph",
        ],
    );
}

#[test]
fn fences_tables_and_math() {
    check(
        "```rust\nfn x\n  y\n```\nafter",
        &[
            "0..21 +CodeBlock",
            "8..17 Text",
            "0..21 -CodeBlock",
            "21..26 +Paragraph",
            "21..26 Text",
            "21..26 -Paragraph",
        ],
    );
    let table = outline("| a | b |\n|---|:-:|\n| c *d* | e |");
    assert!(table.contains(&"22..24 Text".to_owned()), "{table:#?}");
    assert!(table.contains(&"24..27 +Emphasis".to_owned()), "{table:#?}");
    check(
        "$x^2$ and $$y$$ ok",
        &[
            "0..18 +Paragraph",
            "0..5 InlineMath",
            "5..10 Text",
            "10..15 DisplayMath",
            "15..18 Text",
            "0..18 -Paragraph",
        ],
    );
}

#[test]
fn rendering_is_safe() {
    let mut html = String::new();
    push_html(
        &mut html,
        parse("Say \"hi\" -- <script>x</script> [a](javascript:alert(1)) [b](https://x.y)")
            .into_iter()
            .map(|(e, _)| e),
    );
    assert!(!html.contains("<script"), "{html}");
    assert!(!html.contains("javascript:"), "{html}");
    assert!(html.contains("href=\"https://x.y\""), "{html}");
    assert!(html.contains("\u{201C}hi\u{201D}"), "{html}");
    assert!(html.contains('\u{2013}'), "{html}");
}
