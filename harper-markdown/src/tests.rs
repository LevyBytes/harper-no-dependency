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
fn superscripts_and_subscripts_are_apart_from_words() {
    // CommonMark has neither. These are the rules of pulldown-cmark.
    assert_eq!(
        render("x ^2^ (^3^)"),
        "<p>x <sup>2</sup> (<sup>3</sup>)</p>\n"
    );
    assert_eq!(render("H ~2~ O"), "<p>H <sub>2</sub> O</p>\n");
    for text in ["x^2^", "^2^x", "mc^2^ is", "H~2~O"] {
        assert_eq!(render(text), format!("<p>{text}</p>\n"));
    }
}

#[test]
fn quotes_pair_around_markup() {
    for (source, html) in [
        ("\"**word**\"", "\u{201C}<strong>word</strong>\u{201D}"),
        ("*\"word\"* x", "<em>\u{201C}word\u{201D}</em> x"),
        ("say \"`code`\"", "say \u{201C}<code>code</code>\u{201D}"),
        ("\"*a*, \"b\"", "\u{201C}<em>a</em>, \u{201C}b\u{201D}"),
        ("'*word*'", "\u{2018}<em>word</em>\u{2019}"),
        ("\"a&amp;\" b", "\u{201C}a&amp;\u{201D} b"),
        ("\"a\nb\"", "\u{201C}a\nb\u{201D}"),
        // A quote with a space on both sides opens nothing.
        ("a \"\nb\"", "a \u{201C}\nb\u{201C}"),
    ] {
        assert_eq!(render(source), format!("<p>{html}</p>\n"), "{source}");
    }
    // Nor does an apostrophe after markup, so the next one closes nothing.
    for (source, html) in [
        ("`James`'s' car", "<code>James</code>\u{2019}s\u{2019} car"),
        (
            "'the `Vec`'s size'",
            "\u{2018}the <code>Vec</code>\u{2019}s size\u{2019}",
        ),
        ("*Bob*'s dogs'", "<em>Bob</em>\u{2019}s dogs\u{2019}"),
        (
            "**Bob**'s dogs'",
            "<strong>Bob</strong>\u{2019}s dogs\u{2019}",
        ),
        ("~~Bob~~'s dogs'", "<del>Bob</del>\u{2019}s dogs\u{2019}"),
        (
            "$x$'s dogs'",
            "<span class=\"math math-inline\">x</span>\u{2019}s dogs\u{2019}",
        ),
        (
            "$$x$$'s dogs'",
            "<span class=\"math math-display\">x</span>\u{2019}s dogs\u{2019}",
        ),
        // Markup that starts is an opening bracket instead.
        ("*'a'*", "<em>\u{2018}a\u{2019}</em>"),
        ("`a` 'b'", "<code>a</code> \u{2018}b\u{2019}"),
    ] {
        assert_eq!(render(source), format!("<p>{html}</p>\n"), "{source}");
    }
    // The same after a link.
    let html = render("\"[Bob](u)\" and [Bob](u)'s dogs' bowl");
    assert!(html.starts_with("<p>\u{201C}<a "), "{html}");
    assert!(html.contains("</a>\u{201D} and"), "{html}");
    assert!(
        html.ends_with("</a>\u{2019}s dogs\u{2019} bowl</p>\n"),
        "{html}"
    );
}

#[test]
fn escaped_punctuation_keeps_its_form() {
    for (source, html) in [
        (r#"\"a\" "b""#, "\"a\" \u{201C}b\u{201D}"),
        (r"it\'s it's", "it's it\u{2019}s"),
        (r"\-- \--- \... --", "-- -\u{2013} ... \u{2013}"),
        ("&quot;a&#34; &#39;b&apos;", "\"a\" 'b'"),
        // The second backslash is the escaped one.
        (r#"\\"a""#, "\\\u{201C}a\u{201D}"),
    ] {
        assert_eq!(render(source), format!("<p>{html}</p>\n"), "{source}");
    }
}

#[test]
fn a_wikilink_next_to_other_brackets() {
    const REL: &str = " rel=\"noopener noreferrer\"";
    for (source, html) in [
        (
            "[![[a]]](u)",
            "<p><a href=\"u\"><img src=\"a\" alt=\"a\" /></a></p>\n",
        ),
        ("![[a]]](u)", "<p><img src=\"a\" alt=\"a\" />](u)</p>\n"),
        ("![[a]] b](u)", "<p><img src=\"a\" alt=\"a\" /> b](u)</p>\n"),
        (
            "![x [[a]] b](u)",
            "<p><img src=\"u\" alt=\"x a b\" /></p>\n",
        ),
        // A link may not contain another link.
        ("[x [[a]] b](u)", "<p>[x <a href=\"a\">a</a> b](u)</p>\n"),
        ("[[a]] b](u)", "<p><a href=\"a\">a</a> b](u)</p>\n"),
    ] {
        let mut out = String::new();
        push_html(&mut out, source);
        assert_eq!(out.replace(REL, ""), html, "{source}");
    }
}

#[test]
fn separators_of_wikilinks() {
    let link = |source: &str| -> (String, String) {
        let events = parse(source);
        let dest = events.iter().find_map(|(e, _)| match e {
            Event::Start(Tag::Link { dest, .. } | Tag::Image { dest, .. }) => {
                Some(dest.to_string())
            }
            _ => None,
        });
        let shown = events
            .into_iter()
            .filter_map(|(e, _)| match e {
                Event::Text(t) | Event::Code(t) | Event::InlineMath(t) | Event::InlineHtml(t) => {
                    Some(t.into_owned())
                }
                _ => None,
            })
            .collect();
        (dest.unwrap_or_default(), shown)
    };
    for (source, dest, shown) in [
        ("[[a|b]]", "a", "b"),
        ("[[a|b|c]]", "a", "b|c"),
        ("[[a|`b|c` d]]", "a", "b|c d"),
        // What is inside code, math or HTML is not a separator.
        ("[[`x|`]]", "`x|`", "`x|`"),
        ("[[$x|$]]", "$x|$", "$x|$"),
        ("![[`x|`]]", "`x|`", "`x|`"),
        ("[[`x|`|b]]", "`x|`", "b"),
        ("[[$x|$|`b`]]", "$x|$", "b"),
        ("[[<b a=\"|\">|c]]", "<b a=\"|\">", "c"),
    ] {
        assert_eq!(
            link(source),
            (dest.to_owned(), shown.to_owned()),
            "{source}"
        );
    }
}

#[test]
fn a_caret_is_a_label() {
    // The second one's range is that of its text, as for every link with empty brackets.
    for (source, end) in [("[x][^]", 6), ("[^][]", 3), ("[^]", 3)] {
        let events = outline(&format!("{source}\n\n[^]: /url"));
        let link = format!("0..{end} +Link");
        assert!(events.contains(&link), "{events:#?}");
    }
}

#[test]
fn a_delimiter_without_an_opener_hides_no_other() {
    assert_eq!(render("~~a!~!b~~"), "<p><del>a!~!b</del></p>\n");
    assert_eq!(render("^a!~!b^"), "<p><sup>a!~!b</sup></p>\n");
    assert_eq!(render("~a!^!b~"), "<p><sub>a!^!b</sub></p>\n");
    assert_eq!(render("~a!~~!b~"), "<p><sub>a!~~!b</sub></p>\n");
    assert_eq!(render("**a!*!b**"), "<p><strong>a!*!b</strong></p>\n");
}

#[test]
fn a_blank_line_before_more_text_ends_no_item() {
    // The blank line is inside the inner item, so only the inner list is loose.
    let html = render("- a\n  - b\n\n    c\n- d");
    assert!(html.contains("<li>a<ul>"), "{html}");
    assert!(html.contains("<p>b</p>\n<p>c</p>"), "{html}");
    assert!(html.contains("<li>d</li>"), "{html}");
}

#[test]
fn lines_of_text_do_not_visit_every_block_around_them() {
    let count = 400_000;
    let source = format!("{} a\n{}", ">".repeat(count), "a\n".repeat(count));
    assert_eq!(texts(&source).len(), count + 1);
}

#[test]
fn rendering_is_safe() {
    let mut html = String::new();
    push_html(
        &mut html,
        "Say \"hi\" -- <script>x</script> [a](javascript:alert(1)) [b](https://x.y)",
    );
    assert!(!html.contains("<script"), "{html}");
    assert!(!html.contains("javascript:"), "{html}");
    assert!(html.contains("href=\"https://x.y\""), "{html}");
    assert!(html.contains("\u{201C}hi\u{201D}"), "{html}");
    assert!(html.contains('\u{2013}'), "{html}");
}

fn render(source: &str) -> String {
    let mut html = String::new();
    push_html(&mut html, source);
    html
}

#[test]
fn rendering_keeps_code_and_hides_metadata() {
    let html = render("```\nsay \"hi\" -- x\n```\n");
    assert!(html.contains("say \"hi\" -- x"), "{html}");
    assert!(
        !html.contains('\u{201C}') && !html.contains('\u{2013}'),
        "{html}"
    );

    let html = render("---\ntitle: secret\n---\n\nBody");
    assert!(!html.contains("secret"), "{html}");
    assert!(html.contains("Body"), "{html}");
}

#[test]
fn metadata_only_starts_a_document() {
    let html = render("Intro\n\n---\nA section\n---\n");
    assert!(html.contains("<hr"), "{html}");
    assert!(html.contains("<h2>A section</h2>"), "{html}");

    let html = render("+++\ntitle = 'secret'\n+++\nBody\n\n+++\nshown\n+++\n");
    assert!(!html.contains("secret"), "{html}");
    assert!(html.contains("shown"), "{html}");
}

#[test]
fn escaped_pipes_in_table_code_spans() {
    let code: Vec<String> = parse("| `a\\|b` |\n|---|\n")
        .into_iter()
        .filter_map(|(e, _)| match e {
            Event::Code(text) => Some(text.into_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(code, ["a|b"]);
    // Outside a table, the backslash stays in the code span.
    let code: Vec<String> = parse("`a\\|b`")
        .into_iter()
        .filter_map(|(e, _)| match e {
            Event::Code(text) => Some(text.into_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(code, ["a\\|b"]);
}

#[test]
fn deep_nesting_does_not_exhaust_the_stack() {
    let source = format!("{} x", ">".repeat(100_000));
    let events = parse(&source);
    assert_eq!(events.len(), 200_003);
}

#[test]
fn padded_table_cells_are_limited() {
    let columns = 1000;
    let mut source = format!("{}|\n{}|\n", "|a".repeat(columns), "|-".repeat(columns));
    // Each one cell row adds 999 empty cells, so the limit ends the table within 263 rows.
    source.push_str(&"|b\n".repeat(300));
    let rows = parse(&source)
        .into_iter()
        .filter(|(e, _)| matches!(e, Event::Start(Tag::TableRow)))
        .count();
    assert_eq!(rows, (1 << 18) / (columns - 1));
}

#[test]
fn escaped_pipes_in_table_math() {
    let math: Vec<String> = parse("| $a\\|b$ |\n|---|\n")
        .into_iter()
        .filter_map(|(e, _)| match e {
            Event::InlineMath(text) => Some(text.into_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(math, ["a|b"]);
}

#[test]
fn deep_lists_do_not_exhaust_the_stack() {
    let source = format!("{}x\n\n- y\n", "- ".repeat(100_000));
    assert_eq!(parse(&source).len(), 400_006);
}

#[test]
fn blank_lines_do_not_visit_every_open_list_again() {
    let depth = 100_000;
    // In a quote too, and with whitespace that no list has to read whole.
    for (quote, blank) in [("", "\n"), ("> ", ">\n")] {
        let source = format!(
            "{quote}{}x\n{}{quote}{}y\n",
            "- ".repeat(depth),
            blank.repeat(depth),
            " ".repeat(depth * 2)
        );
        assert_eq!(texts(&source), ["x", "y"]);
    }
}

#[test]
fn list_markers_and_thematic_breaks_on_one_line() {
    for (source, lists, rules) in [
        ("- - -", 0, 1),
        ("- * * *", 1, 1),
        ("* - ***", 2, 1),
        ("- - * * a", 4, 0),
        ("* * a * * *", 2, 0),
        ("- - _ _", 2, 0),
    ] {
        let events = parse(source);
        let count = |is: fn(&Event) -> bool| events.iter().filter(|(e, _)| is(e)).count();
        assert_eq!(
            (
                count(|e| matches!(e, Event::Start(Tag::List(_)))),
                count(|e| matches!(e, Event::Rule))
            ),
            (lists, rules),
            "{source}"
        );
    }
}

#[test]
fn closers_without_an_opener_do_not_search_again() {
    for marks in ["*_ ", "_* ", "*^ ", "**_ "] {
        let source = format!("{}x", marks.repeat(100_000));
        assert_eq!(texts(&source).concat(), source);
    }
}

#[test]
fn wikilinks_inside_each_other() {
    let image = "<img src=\"dog.png\" alt=\"dog.png\" />";
    for (source, html) in [
        ("![[![[dog.png]]]]", format!("![[{image}]]")),
        ("![[cat.png|![[dog.png]]]]", format!("![[cat.png|{image}]]")),
    ] {
        assert_eq!(render(source), format!("<p>{html}</p>\n"), "{source}");
    }

    // Only the innermost one is an image, so none of the others copies what is inside it.
    let depth = 100_000;
    let source = format!("{}x{}", "![[".repeat(depth), "]]".repeat(depth));
    let targets: Vec<String> = parse(&source)
        .into_iter()
        .filter_map(|(e, _)| match e {
            Event::Start(Tag::Image { dest, .. }) => Some(dest.into_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(targets, ["x"]);
}

#[test]
fn deep_emphasis_does_not_exhaust_the_stack() {
    let stars = "*".repeat(100_000);
    let source = format!("{stars}x{stars}");
    let events = parse(&source);
    let strong = events
        .iter()
        .filter(|(e, _)| matches!(e, Event::Start(Tag::Strong)))
        .count();
    assert_eq!(strong, 50_000);
    assert_eq!(events.len(), 100_003);
}

#[test]
fn deep_images_do_not_exhaust_the_stack() {
    let depth = 50_000;
    let source = format!("{}x{}", "![".repeat(depth), "](u)".repeat(depth));
    let images = parse(&source)
        .into_iter()
        .filter(|(e, _)| matches!(e, Event::Start(Tag::Image { .. })))
        .count();
    assert_eq!(images, depth);
}

#[test]
fn unclosed_html_openers_are_not_searched_again() {
    for opener in ["<!--", "<?", "<![CDATA[", "<!x"] {
        let source = format!("x {}", opener.repeat(100_000));
        assert_eq!(texts(&source).concat(), source);
    }
}

#[test]
fn disabled_link_openers_are_not_visited_again() {
    let count = 100_000;
    let source = format!("{}{}", "[".repeat(count), "<a@b.c>".repeat(count));
    let links = parse(&source)
        .into_iter()
        .filter(|(e, _)| matches!(e, Event::Start(Tag::Link { .. })))
        .count();
    assert_eq!(links, count);
}

#[test]
fn backticks_without_a_closer_are_not_searched_again() {
    // The escaped backtick leaves an opener of one, and every later run has two.
    let source = format!("x {}", "\\``x".repeat(100_000));
    assert_eq!(texts(&source).concat(), source.replace('\\', ""));

    let code: Vec<String> = parse("``a`b`` \\``c` `d")
        .into_iter()
        .filter_map(|(e, _)| match e {
            Event::Code(text) => Some(text.into_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(code, ["a`b", "c"]);
}

#[test]
fn links_around_a_link_are_text() {
    let destinations = |source: &str| -> Vec<String> {
        parse(source)
            .into_iter()
            .filter_map(|(e, _)| match e {
                Event::Start(Tag::Link { dest, .. }) => Some(dest.into_owned()),
                _ => None,
            })
            .collect()
    };
    // The openers after a link are new, also when older ones are disabled already.
    assert_eq!(destinations("[a [b](u) c](v) [d](w)"), ["u", "w"]);
    assert_eq!(destinations("[a [b](u) [c](v) d](w)"), ["u", "v"]);
    assert_eq!(destinations("[a [b](u) c] [d [e](v) f](w)"), ["u", "v"]);
}

fn texts(source: &str) -> Vec<String> {
    parse(source)
        .into_iter()
        .filter_map(|(e, _)| match e {
            Event::Text(text) => Some(text.into_owned()),
            _ => None,
        })
        .collect()
}

#[test]
fn commonmark_details() {
    // Tabs around an ATX closing run.
    assert_eq!(texts("# Title\t#\t"), ["Title"]);
    // A whitespace line at the end of an open fence is code.
    assert_eq!(texts("```\n  "), ["  "]);
    // Only spaces before a line ending make a hard break.
    assert!(!outline("a\t\t\nb").iter().any(|e| e.ends_with("HardBreak")));
    assert!(outline("a  \nb").iter().any(|e| e.ends_with("HardBreak")));
    // An autolink inside link text leaves the outer brackets as text.
    let links = parse("[see <http://x.y>](/guide)")
        .into_iter()
        .filter(|(e, _)| matches!(e, Event::Start(Tag::Link { .. })))
        .count();
    assert_eq!(links, 1);
    // An empty wiki label shows nothing, and the text after it comes once.
    assert_eq!(texts("[[Page|]] tail"), [" tail"]);
    // Colons only at the edges of a delimiter cell.
    assert!(
        !outline("| a | b |\n| -:- | --- |\n")
            .iter()
            .any(|e| e.ends_with("+Table"))
    );
    assert!(
        outline("| a | b |\n| :-: | -: |\n")
            .iter()
            .any(|e| e.ends_with("+Table"))
    );
    // A 500 character label of two byte characters is within the 999 character limit.
    let label = "\u{e9}".repeat(500);
    let source = format!("[{label}]: /u\n\n[{label}]");
    assert!(
        parse(&source)
            .iter()
            .any(|(e, _)| matches!(e, Event::Start(Tag::Link { .. })))
    );
    let long = "a".repeat(1000);
    assert!(
        !parse(&format!("[{long}]: /u\n\n[{long}]"))
            .iter()
            .any(|(e, _)| matches!(e, Event::Start(Tag::Link { .. })))
    );
}
