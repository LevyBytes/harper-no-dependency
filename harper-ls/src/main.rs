#![doc = include_str!("../README.md")]

use std::io;
use std::net::TcpListener;

use config::Config;
mod backend;
mod config;
mod diagnostics;
mod document_state;
mod glob;

mod ignored_lints_io;
mod io_utils;
mod log;
mod lsp;
mod pos_conv;

use backend::Backend;
use harper_args::Arguments;

static DEFAULT_ADDRESS: &str = "127.0.0.1:4000";

/// Start a language server to provide grammar checking inside of developer
/// environments.
///
/// Will listen on 127.0.0.1:4000 by default.
#[derive(Debug, Arguments)]
struct Args {
    /// Set to listen on standard input / output rather than TCP.
    #[arg(short, long)]
    stdio: bool,
}

fn main() -> harper_error::Result<()> {
    let args = Args::parse();
    let config = Config::default();

    if args.stdio {
        lsp::serve(io::stdin(), io::stdout(), |client| {
            Backend::new(client, config)
        });
    } else {
        let listener = TcpListener::bind(DEFAULT_ADDRESS)?;
        println!("Listening on {DEFAULT_ADDRESS}");
        let (stream, _) = listener.accept()?;
        lsp::serve(stream.try_clone()?, stream, |client| {
            Backend::new(client, config)
        });
    }

    Ok(())
}

#[cfg(test)]
mod markup_tests {
    use harper_comments::CommentParser;
    use harper_core::{
        Dialect, Document,
        linting::LintGroup,
        parsers::{IsolateEnglish, Markdown, MarkdownOptions, Parser},
        spell::FstDictionary,
    };
    use harper_git_commit::GitCommitParser;
    use harper_html::HtmlParser;
    use harper_jjdescription::JJDescriptionParser;
    use harper_literate_haskell::LiterateHaskellParser;

    fn residue_count(text: &str, parser: &impl Parser) -> usize {
        let document = Document::new_curated(text, parser);
        let mut group = LintGroup::new_curated(FstDictionary::curated(), Dialect::American);
        group.set_all_rules_to(Some(false));
        group.config.set_rule_enabled("MarkChatbotResidue", true);
        group
            .organized_lints(&document)
            .get("MarkChatbotResidue")
            .map_or(0, Vec::len)
    }

    #[test]
    fn masked_markup_parsers_keep_live_html_links() {
        let link = "<a href=\"https://example.com/?utm_source=openai\">Docs</a>";
        let clean_link = "<a href=\"https://example.com/\">Docs</a>";
        let cases: Vec<(Box<dyn Parser>, String, String)> = vec![
            (
                Box::new(GitCommitParser::default()),
                format!("Subject\n\nSee {link}."),
                format!("Subject\n\nSee {clean_link}."),
            ),
            (
                Box::new(JJDescriptionParser::new(MarkdownOptions::default())),
                format!("See {link}."),
                format!("See {clean_link}."),
            ),
            (
                Box::new(LiterateHaskellParser::new_markdown(
                    MarkdownOptions::default(),
                )),
                format!("See {link}."),
                format!("See {clean_link}."),
            ),
            (
                Box::new(
                    CommentParser::new_from_language_id("java", MarkdownOptions::default())
                        .unwrap(),
                ),
                format!("/** See {link}. */"),
                format!("/** See {clean_link}. */"),
            ),
            (
                Box::new(
                    CommentParser::new_from_language_id("javascript", MarkdownOptions::default())
                        .unwrap(),
                ),
                format!("// See {link}."),
                format!("// See {clean_link}."),
            ),
        ];
        for (parser, text, expected) in cases {
            let document = Document::new_curated(&text, &parser);
            let mut group = LintGroup::new_curated(FstDictionary::curated(), Dialect::American);
            group.set_all_rules_to(Some(false));
            group.config.set_rule_enabled("MarkChatbotResidue", true);
            let lints = group
                .organized_lints(&document)
                .remove("MarkChatbotResidue")
                .unwrap_or_default();
            assert_eq!(lints.len(), 1, "{text}");
            let mut changed: Vec<char> = text.chars().collect();
            lints[0].suggestions[0].apply(lints[0].span, &mut changed);
            assert_eq!(changed.into_iter().collect::<String>(), expected, "{text}");
        }

        let masked: Vec<(Box<dyn Parser>, String)> = vec![
            (
                Box::new(GitCommitParser::default()),
                format!("Subject\n\n# See {link}"),
            ),
            (
                Box::new(JJDescriptionParser::new(MarkdownOptions::default())),
                format!("JJ: See {link}"),
            ),
            (
                Box::new(LiterateHaskellParser::new_markdown(
                    MarkdownOptions::default(),
                )),
                format!("Text.\n\n> code = \"{link}\""),
            ),
            (
                Box::new(
                    CommentParser::new_from_language_id("java", MarkdownOptions::default())
                        .unwrap(),
                ),
                format!("String html = \"{}\";", link.replace('"', "\\\"")),
            ),
        ];
        for (parser, text) in masked {
            let document = Document::new_curated(&text, &parser);
            let mut group = LintGroup::new_curated(FstDictionary::curated(), Dialect::American);
            group.set_all_rules_to(Some(false));
            group.config.set_rule_enabled("MarkChatbotResidue", true);
            assert!(
                group
                    .organized_lints(&document)
                    .get("MarkChatbotResidue")
                    .is_none_or(Vec::is_empty),
                "{text}"
            );
        }
    }

    #[test]
    fn html_attribute_names_and_cdata_do_not_expose_tracking_links() {
        for text in [
            "<a data.href=\"https://example.com/?utm_source=openai\">Docs</a>",
            "<a caféhref=\"https://example.com/?utm_source=openai\">Docs</a>",
            "<svg><![CDATA[<a href=\"https://example.com/?utm_source=openai\">]]></svg>",
            "<pre><!-- </pre> --><a href=\"https://example.com/?utm_source=openai\">Docs</a></pre>",
            "<code><code>inner</code><a href=\"https://example.com/?utm_source=openai\">Docs</a></code>",
            "<xmp><a href=\"https://example.com/?utm_source=openai\">Docs</a></xmp>",
            "<iframe><a href=\"https://example.com/?utm_source=openai\">Docs</a></iframe>",
            "<noembed><a href=\"https://example.com/?utm_source=openai\">Docs</a></noembed>",
            "<noframes><a href=\"https://example.com/?utm_source=openai\">Docs</a></noframes>",
        ] {
            let document = Document::new_curated(text, &HtmlParser::default());
            let mut group = LintGroup::new_curated(FstDictionary::curated(), Dialect::American);
            group.set_all_rules_to(Some(false));
            group.config.set_rule_enabled("MarkChatbotResidue", true);
            assert!(
                group
                    .organized_lints(&document)
                    .get("MarkChatbotResidue")
                    .is_none_or(Vec::is_empty),
                "{text}"
            );
        }
    }

    #[test]
    fn html_links_survive_broken_code_nesting_and_dotted_names() {
        for text in [
            "<pre><code>example</pre><a href=\"https://example.com/?utm_source=openai\">Docs</a>",
            "<code.example-widget><a href=\"https://example.com/?utm_source=openai\">Docs</a></code.example-widget>",
        ] {
            assert_eq!(residue_count(text, &HtmlParser::default()), 1, "{text}");
        }
    }

    #[test]
    fn comment_markup_keeps_inline_tags_fences_and_raw_containers() {
        let link = "<a href=\"https://example.com/?utm_source=openai\">Docs</a>";
        let cases = [
            ("java", format!("/** {{@code {link}}} */")),
            ("javascript", format!("/** {{@code {link}}} */")),
            ("javascript", format!("/** @example {link} */")),
            ("java", format!("/** @example {link} */")),
            (
                "javascript",
                format!("/**\n * <!--\n * {link}\n * -->\n */"),
            ),
            ("rust", format!("/// <!--\n/// {link}\n/// -->")),
            ("lua", format!("-- <!--\n-- {link}\n-- -->")),
            ("solidity", format!("// <!--\n// {link}\n// -->")),
            (
                "javascript",
                format!("/**\n * {{@code\n * {link}\n * }}\n */"),
            ),
            (
                "javascript",
                format!("/**\n * ```html\n * {link}\n * ```\n */"),
            ),
            ("rust", format!("/// <script>\n/// {link}\n/// </script>")),
            (
                "rust",
                format!("/// ````html\n/// ```\n/// {link}\n/// ````"),
            ),
            ("lua", format!("-- ```html\n-- {link}\n-- ```")),
            ("solidity", format!("// ```html\n// {link}\n// ```")),
            ("solidity", format!("/* {{@code\n * {link}\n * }} */")),
            ("solidity", format!("/** @example {link} */")),
        ];
        for (language, text) in cases {
            let parser =
                CommentParser::new_from_language_id(language, MarkdownOptions::default()).unwrap();
            assert_eq!(residue_count(&text, &parser), 0, "{language}: {text}");
        }
        let java = CommentParser::new_from_language_id("java", MarkdownOptions::default()).unwrap();
        assert_eq!(
            residue_count(&format!("/** See {link}\n * @example {link} */"), &java),
            1
        );
        let separate_comments = format!("/// <script>\nlet x = 1;\n/// {link}");
        let parser =
            CommentParser::new_from_language_id("rust", MarkdownOptions::default()).unwrap();
        assert_eq!(residue_count(&separate_comments, &parser), 1);
        let same_line = format!("/* <script> */ let x = 1; /* {link} */");
        assert_eq!(residue_count(&same_line, &parser), 1);
    }

    #[test]
    fn comment_markup_keeps_structure_from_uneditable_lines() {
        let link = "<a href=\"https://example.com/?utm_source=openai\">Docs</a>";
        let cases = [
            (
                "java",
                format!("/**\n * @param value <code>\n * Example\n * {link}\n */"),
            ),
            (
                "javascript",
                format!("/**\n * <!-- {{@link Foo}}\n * {link}\n * -->\n */"),
            ),
            ("lua", format!("-- @param <code>\n-- {link}\n-- </code>")),
        ];
        for (language, text) in cases {
            let parser =
                CommentParser::new_from_language_id(language, MarkdownOptions::default()).unwrap();
            assert_eq!(residue_count(&text, &parser), 0, "{language}: {text}");
        }
    }

    #[test]
    fn fenced_inline_tag_text_does_not_hide_a_later_link() {
        let link = "<a href=\"https://example.com/?utm_source=openai\">Docs</a>";
        for language in ["javascript", "solidity"] {
            let text = format!("/**\n * ```\n * {{@code\n * ```\n * {link}\n */");
            let parser =
                CommentParser::new_from_language_id(language, MarkdownOptions::default()).unwrap();
            assert_eq!(residue_count(&text, &parser), 1, "{language}: {text}");
        }
    }

    #[test]
    fn inline_code_tag_text_does_not_hide_a_later_link() {
        let link = "<a href=\"https://example.com/?utm_source=openai\">Docs</a>";
        for language in ["javascript", "solidity"] {
            let text = format!("/**\n * The literal `{{@code` is shown here.\n * {link}\n */");
            let parser =
                CommentParser::new_from_language_id(language, MarkdownOptions::default()).unwrap();
            assert_eq!(residue_count(&text, &parser), 1, "{language}: {text}");
        }
    }

    #[test]
    fn closed_html_comment_with_inline_tag_allows_a_later_link() {
        let link = "<a href=\"https://example.com/?utm_source=openai\">Docs</a>";
        let text = format!("/**\n * <!-- {{@link Foo}}\n * {link}\n * -->\n * {link}\n */");
        let parser =
            CommentParser::new_from_language_id("javascript", MarkdownOptions::default()).unwrap();
        let source: Vec<char> = text.chars().collect();
        let parsed = parser.parse_with_html_context(&source);
        let marker = text.find("-->").unwrap();
        assert!(
            parsed
                .html_ranges
                .iter()
                .any(|range| { range.start <= marker && marker + 3 <= range.end }),
            "closing marker missing from structural ranges"
        );
        assert_eq!(residue_count(&text, &parser), 1);
    }

    #[test]
    fn literal_html_inside_inline_tags_does_not_hide_later_links() {
        let link = "<a href=\"https://example.com/?utm_source=openai\">Docs</a>";
        for language in ["java", "javascript", "solidity"] {
            let text = format!("/** This is a code sample: {{@code <code>}}. See {link}. */");
            let parser =
                CommentParser::new_from_language_id(language, MarkdownOptions::default()).unwrap();
            assert_eq!(residue_count(&text, &parser), 1, "{language}: {text}");
            let document = Document::new_curated(&text, &parser);
            assert!(
                document.get_tokens().iter().any(|token| {
                    token.kind.is_word() && document.get_span_content_str(&token.span) == "See"
                }),
                "{language}: the prose after an inline tag must remain lintable"
            );
        }
    }

    #[test]
    fn html_comment_closer_after_text_allows_a_later_link() {
        let link = "<a href=\"https://example.com/?utm_source=openai\">Docs</a>";
        for language in ["javascript", "rust", "lua", "solidity"] {
            let (line, first) = if language == "lua" {
                ("--", "--")
            } else if language == "rust" {
                ("///", "///")
            } else {
                (" *", "/**")
            };
            let text = format!("{first} <!--\n{line} Example ends -->\n{line} {link}");
            let parser =
                CommentParser::new_from_language_id(language, MarkdownOptions::default()).unwrap();
            assert_eq!(residue_count(&text, &parser), 1, "{language}: {text}");
        }
    }

    #[test]
    fn inline_code_cannot_close_a_multiline_html_comment() {
        let link = "<a href=\"https://example.com/?utm_source=openai\">Docs</a>";
        for (language, prefix) in [
            ("javascript", " *"),
            ("rust", "///"),
            ("lua", "--"),
            ("solidity", " *"),
        ] {
            let first = if matches!(language, "javascript" | "solidity") {
                "/**"
            } else {
                prefix
            };
            let text = format!("{first} <!--\n{prefix} `-->`\n{prefix} {link}\n{prefix} -->");
            let parser =
                CommentParser::new_from_language_id(language, MarkdownOptions::default()).unwrap();
            assert_eq!(residue_count(&text, &parser), 0, "{language}: {text}");
        }
    }

    #[test]
    fn isolated_english_javadoc_keeps_eligible_html_addresses() {
        let parser = IsolateEnglish::new(
            Box::new(
                CommentParser::new_from_language_id("java", MarkdownOptions::default()).unwrap(),
            ),
            FstDictionary::curated(),
        );
        let english = "/** Read these <a href=\"https://example.com/?utm_source=openai\">project notes and usage details</a> today. */";
        let spanish = "/** Lee estas <a href=\"https://example.com/?utm_source=openai\">notas del proyecto y detalles de uso</a> hoy. */";
        assert_eq!(residue_count(english, &parser), 1);
        assert_eq!(residue_count(spanish, &parser), 0);
        let mixed = "/** Lee estas notas del proyecto y los detalles de uso: <a href=\"https://example.com/?utm_source=openai\">más notas</a>.\n\nRead these project notes and usage details: <a href=\"https://example.com/?utm_source=openai\">Docs</a>. */";
        assert_eq!(residue_count(mixed, &parser), 1);
    }

    #[test]
    fn language_isolation_filters_html_links_by_their_text() {
        let tracked = "https://example.com/?utm_source=openai";
        let spanish = format!("<a href=\"{tracked}\">Este enlace debería quedar sin cambios</a>");
        let english =
            format!("<a href=\"{tracked}\">Read these project notes and usage details</a>");
        let parser = IsolateEnglish::new(Box::new(HtmlParser::default()), FstDictionary::curated());
        assert_eq!(residue_count(&spanish, &parser), 0);
        assert_eq!(residue_count(&english, &parser), 1);
        assert_eq!(residue_count(&format!("{spanish}\n{english}"), &parser), 1);
    }

    #[test]
    fn indented_comment_quotes_survive_code_indent_and_earlier_fences() {
        let parser =
            CommentParser::new_from_language_id("rust", MarkdownOptions::default()).unwrap();
        for source in [
            "fn main() {\n    /*\n    > Maybe that helps.\n    */\n}",
            "/* ``` */\nlet x = 1;\n/*\n    > Maybe that helps.\n*/",
        ] {
            let document = Document::new_curated(source, &parser);
            assert!(
                document
                    .get_tokens()
                    .iter()
                    .zip(document.block_quoted())
                    .any(|(token, quoted)| {
                        quoted && document.get_span_content_str(&token.span) == "Maybe"
                    }),
                "{source}"
            );
        }
    }

    #[test]
    fn language_isolation_keeps_markdown_code_protection() {
        let parser = IsolateEnglish::new(Box::new(Markdown::default()), FstDictionary::curated());
        let link = "<a href=\"https://example.com/?utm_source=openai\">Read the complete instructions for this tool.</a>";
        assert_eq!(residue_count(link, &parser), 1);
        let code = format!("`one` `two` <code>\n\n{link}\n\n</code>");
        assert_eq!(residue_count(&code, &parser), 0);
    }
}
