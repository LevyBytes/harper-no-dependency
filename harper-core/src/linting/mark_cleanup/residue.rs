use crate::linting::{Lint, LintKind, Linter, Suggestion};
use crate::{Document, Span};

/// Text that only a chatbot writes. Each is left over from its interface.
const LITERALS: &[&str] = &[
    "attributableIndex",
    "grok_render_citation_card_json",
    "ppl-ai-file-upload",
    ":::writing",
    "[cite_start]",
    "[start_span]",
    "[end_span]",
];

/// Parameters that a chatbot adds to the links it gives.
const LINK_PARAMETERS: &[&str] = &["utm_source=chatgpt.com", "utm_source=openai"];

fn starts_with(source: &[char], at: usize, text: &str) -> Option<usize> {
    let end = at + text.chars().count();
    (source.get(at..end)?.iter().copied().eq(text.chars())).then_some(end)
}

/// The end of a run of digits that starts at `at`, if there is at least one.
fn digits(source: &[char], at: usize) -> Option<usize> {
    let count = source
        .get(at..)?
        .iter()
        .take_while(|c| c.is_ascii_digit())
        .count();
    (count > 0).then_some(at + count)
}

/// Whether the character can be part of a name, as in `my_name`.
fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The start and the end of the leftover at `at`, and whether it can go without loss. The start
/// is `at`, or the mark before it where a parameter of a link goes together with its mark.
fn residue(source: &[char], at: usize) -> Option<(usize, usize, bool)> {
    let before = at.checked_sub(1).map(|i| source[i]);

    for literal in LITERALS {
        if let Some(end) = starts_with(source, at, literal) {
            // A name inside a longer name, as in "mygrok_render_citation_card_json", is another name.
            let joined_before =
                literal.starts_with(is_name_char) && before.is_some_and(is_name_char);
            let joined_after = literal.ends_with(is_name_char)
                && source.get(end).copied().is_some_and(is_name_char);
            if !joined_before && !joined_after {
                return Some((at, end, literal.starts_with('[')));
            }
        }
    }

    // "contentReference[oaicite:0]{index=0}", with or without the colons before it. A run of
    // colons is counted from its first one only.
    if before != Some(':') {
        let colons = source[at..].iter().take_while(|c| **c == ':').count();
        if let Some(end) = starts_with(source, at + colons, "contentReference[oaicite:")
            && let Some(end) = digits(source, end)
            && let Some(end) = starts_with(source, end, "]")
        {
            let index = starts_with(source, end, "{index=")
                .and_then(|end| digits(source, end))
                .and_then(|end| starts_with(source, end, "}"));
            return Some((at, index.unwrap_or(end), true));
        }
    }
    if let Some(end) = starts_with(source, at, "oaicite")
        && !before.is_some_and(|c| c.is_alphanumeric() || c == '[')
    {
        return Some((at, end, false));
    }

    // "turn0search0"
    if !before.is_some_and(char::is_alphanumeric)
        && let Some(end) = starts_with(source, at, "turn")
        && let Some(end) = digits(source, end)
        && let Some(end) = ["search", "view", "news", "image", "file"]
            .iter()
            .find_map(|kind| starts_with(source, end, kind))
        && let Some(end) = digits(source, end)
    {
        return Some((at, end, false));
    }

    // "[cite: 1, 2]" and "[span_1]"
    if let Some(end) = starts_with(source, at, "[cite:") {
        let list = source[end..]
            .iter()
            .take_while(|c| c.is_ascii_digit() || **c == ',' || **c == ' ')
            .count();
        if let Some(end) = starts_with(source, end + list, "]") {
            return Some((at, end, list > 0));
        }
    }
    if let Some(end) = starts_with(source, at, "[span_")
        && let Some(end) = digits(source, end)
        && let Some(end) = starts_with(source, end, "]")
    {
        return Some((at, end, true));
    }

    link_parameter(source, at)
}

/// The parameter of a link at `at`, as `residue` gives it. A parameter goes with one mark next to
/// it, so that the link stays well formed: "?utm_source=chatgpt.com" at the end of a link,
/// "utm_source=chatgpt.com&" inside one, and "?utm_source=chatgpt.com&" where nothing follows
/// the "&".
fn link_parameter(source: &[char], at: usize) -> Option<(usize, usize, bool)> {
    let before = at.checked_sub(1).map(|i| source[i]);
    // What can follow a link in a sentence or in markup.
    let closes = |c: char| c.is_whitespace() || ")]}>\"'<".contains(c);
    let ends_link = |at: usize| match source.get(at).copied() {
        None => true,
        Some(c) if closes(c) || c == '#' => true,
        // The punctuation of the sentence, as in "the page?utm_source=chatgpt.com."
        Some('.' | ',' | ';' | ':' | '!' | '?') => source.get(at + 1).copied().is_none_or(closes),
        Some(_) => false,
    };

    // In "my_utm_source=openai", the parameter has another name.
    if before.is_some_and(is_name_char) {
        return None;
    }

    for parameter in LINK_PARAMETERS {
        let Some(end) = starts_with(source, at, parameter) else {
            continue;
        };
        let after = source.get(end).copied();
        // A longer value, as in "utm_source=openai+newsletter", is another parameter.
        if after != Some('&') && !ends_link(end) {
            continue;
        }
        return Some(match (before, after) {
            (Some('?'), Some('&')) if ends_link(end + 1) => (at - 1, end + 1, true),
            (Some('?' | '&'), Some('&')) => (at, end + 1, true),
            (Some('?' | '&'), _) => (at - 1, end, true),
            _ => (at, end, false),
        });
    }

    None
}

/// Whether `at` is in the address of a Markdown link, which no token holds. `from` is where the
/// text without a token starts. In a file of code, such text is the code around the comments, so
/// only these two forms count: "[text](address" and "[name]: address".
fn in_markdown_address(source: &[char], from: usize, at: usize) -> bool {
    // An address has no spaces, so it starts after the last one before `at`.
    let start = source[from..at]
        .iter()
        .rposition(|c| c.is_whitespace())
        .map_or(from, |i| from + i + 1);
    let address = &source[start..at];
    if address.iter().any(|c| matches!(c, '"' | '\'')) {
        return false;
    }

    // "[text](address" comes right after the text, which can end with the marks of emphasis.
    if start == from
        && let Some(open) = address.windows(2).position(|pair| pair == [']', '('])
        && address[..open].iter().all(|c| matches!(c, '*' | '_' | '~'))
    {
        return true;
    }

    // "[name]: address" is a line of its own.
    let line = source[from..start]
        .iter()
        .rposition(|c| *c == '\n')
        .map_or(from, |i| from + i + 1);
    let mut name = source[line..start]
        .iter()
        .filter(|c| **c != ' ' && **c != '\t');
    name.next() == Some(&'[') && name.next_back() == Some(&':') && name.next_back() == Some(&']')
}

/// Flags text that a chatbot leaves behind when its answer is copied: citation markers, placeholder
/// tokens and the tracking parameter of its links.
pub(super) struct MarkChatbotResidue;

impl Linter for MarkChatbotResidue {
    fn lint(&mut self, document: &Document) -> Vec<Lint> {
        let source = document.get_source();
        let tokens = document.get_tokens();
        let mut lints = Vec::new();
        let mut covered_until = 0;

        let mut read_until = 0;
        let mut found = |(start, end, removable): (usize, usize, bool)| {
            lints.push(Lint {
                span: Span::new(start, end),
                lint_kind: LintKind::Formatting,
                suggestions: if removable {
                    vec![Suggestion::Remove]
                } else {
                    vec![]
                },
                message: "This is left over from a chatbot and is not part of the text.".to_owned(),
                priority: 63,
            });
        };

        // After the last token comes the text that follows it.
        let ends = [Span::empty(source.len())];
        for span in tokens
            .iter()
            .filter(|token| !token.span.is_empty())
            .map(|token| (token.span, token.kind.is_unlintable()))
            .chain(ends.map(|span| (span, false)))
        {
            let (span, is_unlintable) = span;

            // No token holds the address of a Markdown link, which is where its parameters are.
            for at in read_until.max(covered_until)..span.start {
                if at >= covered_until
                    && let Some(leftover) = link_parameter(source, at)
                    && in_markdown_address(source, read_until, at)
                {
                    covered_until = leftover.1;
                    found(leftover);
                }
            }
            read_until = read_until.max(span.end);

            // Code is one token that no rule reads.
            if is_unlintable && span.len() > 1 {
                continue;
            }

            for at in span.start.max(covered_until)..span.end {
                if at >= covered_until
                    && let Some(leftover) = residue(source, at)
                {
                    covered_until = leftover.1;
                    found(leftover);
                }
            }
        }

        lints
    }

    fn description(&self) -> &str {
        "Flags leftovers of a chatbot, such as citation markers and the tracking parameter of its links."
    }
}

#[cfg(test)]
mod tests {
    use super::MarkChatbotResidue;
    use crate::linting::tests::{assert_lint_count, assert_no_lints, assert_suggestion_result};

    #[test]
    fn removes_citation_markers() {
        for (text, clean) in [
            (
                "The cache is fast :contentReference[oaicite:0]{index=0}.",
                "The cache is fast .",
            ),
            ("The cache is fast [cite: 1, 2].", "The cache is fast ."),
            ("[cite_start]The cache is fast.", "The cache is fast."),
            ("The cache [span_12]is fast.", "The cache is fast."),
        ] {
            assert_suggestion_result(text, MarkChatbotResidue, clean);
        }
    }

    #[test]
    fn removes_link_parameters() {
        for (text, clean) in [
            (
                "See https://example.com/page?utm_source=chatgpt.com for more.",
                "See https://example.com/page for more.",
            ),
            (
                "See https://example.com/page?id=4&utm_source=chatgpt.com for more.",
                "See https://example.com/page?id=4 for more.",
            ),
            (
                "See https://example.com/page?utm_source=chatgpt.com&id=4 for more.",
                "See https://example.com/page?id=4 for more.",
            ),
            (
                "See https://example.com/page?utm_source=chatgpt.com& for more.",
                "See https://example.com/page for more.",
            ),
            (
                "See https://example.com/page?id=4&utm_source=chatgpt.com&x=1 for more.",
                "See https://example.com/page?id=4&x=1 for more.",
            ),
            (
                "See https://example.com/page?utm_source=chatgpt.com#top for more.",
                "See https://example.com/page#top for more.",
            ),
            (
                "It is on https://example.com/page?utm_source=chatgpt.com.",
                "It is on https://example.com/page.",
            ),
            (
                "It is there (https://example.com/page?utm_source=openai).",
                "It is there (https://example.com/page).",
            ),
        ] {
            assert_suggestion_result(text, MarkChatbotResidue, clean);
        }
    }

    #[test]
    fn removes_the_parameter_of_a_markdown_link() {
        for (text, clean) in [
            (
                "See [the docs](https://example.com/?utm_source=chatgpt.com).",
                "See [the docs](https://example.com/).",
            ),
            (
                "See [the docs](https://example.com/page?id=4&utm_source=chatgpt.com \"Docs\") and go.",
                "See [the docs](https://example.com/page?id=4 \"Docs\") and go.",
            ),
            (
                "See [the docs][1].\n\n[1]: https://example.com/page?utm_source=chatgpt.com&id=4\n",
                "See [the docs][1].\n\n[1]: https://example.com/page?id=4\n",
            ),
            (
                "![A chart](https://example.com/chart.png?utm_source=openai)",
                "![A chart](https://example.com/chart.png)",
            ),
        ] {
            assert_suggestion_result(text, MarkChatbotResidue, clean);
        }
    }

    #[test]
    fn allows_a_longer_value_of_a_parameter() {
        for text in [
            "See https://example.com/?utm_source=openai+newsletter for more.",
            "See https://example.com/?utm_source=openai-newsletter&id=4 for more.",
            "See https://example.com/?utm_source=chatgpt.community for more.",
            "See [the docs](https://example.com/?utm_source=openai+newsletter).",
        ] {
            assert_no_lints(text, MarkChatbotResidue);
        }
    }

    #[test]
    fn allows_literals_inside_longer_names() {
        for text in [
            "The mygrok_render_citation_card_json function is ours.",
            "The grok_render_citation_card_json2 function is ours.",
        ] {
            assert_no_lints(text, MarkChatbotResidue);
        }
        assert_lint_count(
            "The grok_render_citation_card_json function was left here.",
            MarkChatbotResidue,
            1,
        );
    }

    #[test]
    fn reads_a_long_run_of_colons_once() {
        let colons = ":".repeat(200_000);
        assert_no_lints(&format!("{colons} The cache is fast."), MarkChatbotResidue);
        assert_lint_count(
            &format!("{colons}contentReference[oaicite:0]{{index=0}} was left here."),
            MarkChatbotResidue,
            1,
        );
    }

    #[test]
    fn flags_placeholder_tokens() {
        for text in [
            "The cache is fast. turn0search0",
            "The cache is fast (oaicite:3).",
            "grok_render_citation_card_json was left here.",
            ":::writing",
        ] {
            assert_lint_count(text, MarkChatbotResidue, 1);
        }
    }

    #[test]
    fn allows_plain_text() {
        for text in [
            "Cite: 1 source was used [1].",
            "We turn 0 searches into results.",
            "The return5search2 function is ours.",
            "See https://example.com/page?utm_source=newsletter for more.",
        ] {
            assert_no_lints(text, MarkChatbotResidue);
        }
    }

    #[test]
    fn leaves_markdown_code_alone() {
        use crate::Document;
        use crate::linting::Linter;

        for text in [
            "The marker `[cite: 1]` and the token `turn0search0` are leftovers.",
            "The link `https://example.com/?utm_source=chatgpt.com` is an example.",
            "An example:\n\n```\ncurl https://example.com/?utm_source=chatgpt.com\n```\n",
            "An example:\n\n    curl https://example.com/?utm_source=chatgpt.com\n",
        ] {
            let document = Document::new_markdown_default_curated(text);
            assert!(MarkChatbotResidue.lint(&document).is_empty(), "{text}");
        }
    }
}
