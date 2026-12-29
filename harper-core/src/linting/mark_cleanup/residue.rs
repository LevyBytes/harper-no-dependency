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

/// The end of the leftover that starts at `at`, and whether it can go without loss.
fn residue(source: &[char], at: usize) -> Option<(usize, bool)> {
    let before = at.checked_sub(1).map(|i| source[i]);

    for literal in LITERALS {
        if let Some(end) = starts_with(source, at, literal) {
            return Some((end, literal.starts_with('[')));
        }
    }

    // "contentReference[oaicite:0]{index=0}", with or without the colons before it
    let colons = source[at..].iter().take_while(|c| **c == ':').count();
    if before != Some(':')
        && let Some(end) = starts_with(source, at + colons, "contentReference[oaicite:")
        && let Some(end) = digits(source, end)
        && let Some(end) = starts_with(source, end, "]")
    {
        let index = starts_with(source, end, "{index=")
            .and_then(|end| digits(source, end))
            .and_then(|end| starts_with(source, end, "}"));
        return Some((index.unwrap_or(end), true));
    }
    if colons == 0
        && let Some(end) = starts_with(source, at, "oaicite")
        && !before.is_some_and(|c| c.is_alphanumeric() || c == '[')
    {
        return Some((end, false));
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
        return Some((end, false));
    }

    // "[cite: 1, 2]" and "[span_1]"
    if let Some(end) = starts_with(source, at, "[cite:") {
        let list = source[end..]
            .iter()
            .take_while(|c| c.is_ascii_digit() || **c == ',' || **c == ' ')
            .count();
        if let Some(end) = starts_with(source, end + list, "]") {
            return Some((end, list > 0));
        }
    }
    if let Some(end) = starts_with(source, at, "[span_")
        && let Some(end) = digits(source, end)
        && let Some(end) = starts_with(source, end, "]")
    {
        return Some((end, true));
    }

    // "?utm_source=chatgpt.com" at the end of a link, or "utm_source=chatgpt.com&" inside one
    for parameter in LINK_PARAMETERS {
        let Some(end) = starts_with(source, at, parameter) else {
            continue;
        };
        let after = source.get(end).copied();
        let ends_link = !after.is_some_and(|c| c.is_alphanumeric() || "&=#/_-.%".contains(c));
        return Some(match (before, after) {
            (Some('?' | '&'), _) if ends_link => (end, true),
            (Some('?' | '&'), Some('&')) => (end + 1, true),
            _ => (end, false),
        });
    }

    None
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

        for token in tokens {
            // Code is one token that no rule reads.
            if token.kind.is_unlintable() && token.span.len() > 1 {
                continue;
            }

            for at in token.span.start.max(covered_until)..token.span.end {
                if at < covered_until {
                    continue;
                }
                let Some((end, removable)) = residue(source, at) else {
                    continue;
                };

                // A parameter at the end of a link goes together with the mark before it.
                let is_parameter = LINK_PARAMETERS
                    .iter()
                    .any(|parameter| starts_with(source, at, parameter).is_some());
                let takes_mark_before =
                    is_parameter && removable && !matches!(source.get(end - 1), Some('&'));
                let start = if takes_mark_before { at - 1 } else { at };

                lints.push(Lint {
                    span: Span::new(start, end),
                    lint_kind: LintKind::Formatting,
                    suggestions: if removable {
                        vec![Suggestion::Remove]
                    } else {
                        vec![]
                    },
                    message: "This is left over from a chatbot and is not part of the text."
                        .to_owned(),
                    priority: 63,
                });
                covered_until = end;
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
        ] {
            assert_suggestion_result(text, MarkChatbotResidue, clean);
        }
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

        let document = Document::new_markdown_default_curated(
            "The marker `[cite: 1]` and the token `turn0search0` are leftovers.",
        );
        assert!(MarkChatbotResidue.lint(&document).is_empty());
    }
}
