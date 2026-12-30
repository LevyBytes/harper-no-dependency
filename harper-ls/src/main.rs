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
        parsers::{MarkdownOptions, Parser},
        spell::FstDictionary,
    };
    use harper_git_commit::GitCommitParser;
    use harper_html::HtmlParser;
    use harper_jjdescription::JJDescriptionParser;
    use harper_literate_haskell::LiterateHaskellParser;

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
}
