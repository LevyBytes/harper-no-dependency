//! Changes a text in place: the first suggestion of each lint for `harper-cli lint --fix`, and
//! the edits of `--unhaper`.

use std::collections::BTreeMap;
use std::path::Path;

use harper_core::{
    Document, Span,
    linting::{Lint, mark_cleanup::word_reach},
};
use harper_error::message;

use crate::lint_reporter::char_index_to_line_col;
use crate::unhaper::{Edit, Kind, Unhaper, edits};

/// How many stretches without a change the summary names.
const NAMED_STRETCHES: usize = 5;

/// What to do with a text.
pub struct FixOptions<'a> {
    /// Apply the first suggestion of each lint.
    pub fix: bool,
    /// `MarkWordChoice` is among the rules, so the summary says how far the changes reach.
    pub word_choice: bool,
    /// Make the edits of `--unhaper`.
    pub unhaper: Option<&'a Unhaper>,
}

/// Writes the changed text back to its file, or prints it if it has none, and says on standard
/// error what was done. For `MarkWordChoice` and `--unhaper`, the summary also says how much of
/// the text the changes reach and names the longest stretches that they do not reach.
pub fn fix_one_input(
    shown_path: &str,
    file: Option<&Path>,
    document: &Document,
    named_lints: &BTreeMap<String, Vec<Lint>>,
    options: FixOptions,
) -> harper_error::Result<()> {
    let mut fixes: Vec<(&str, &Lint)> = named_lints
        .iter()
        .flat_map(|(rule, lints)| lints.iter().map(move |lint| (rule.as_str(), lint)))
        .filter(|(_, lint)| !lint.suggestions.is_empty())
        .collect();
    fixes.sort_by_key(|(_, lint)| (lint.span.start, lint.span.end));

    // Of fixes that overlap, the first one is applied.
    let mut applied: Vec<(&str, &Lint)> = Vec::new();
    for fix in fixes {
        if applied
            .last()
            .is_none_or(|(_, last)| last.span.end <= fix.1.span.start)
        {
            applied.push(fix);
        }
    }

    // The edits of `--unhaper` keep away from the fixes, so no two changes overlap.
    let mut spans: Vec<Span<char>> = applied.iter().map(|(_, lint)| lint.span).collect();
    let edits = options
        .unhaper
        .map(|unhaper| edits(document, &spans, unhaper))
        .unwrap_or_default();
    spans.extend(edits.iter().map(|edit| edit.span));

    let source = document.get_source();
    let mut fixed = source.to_vec();
    let mut changes: Vec<(Span<char>, Option<&Lint>, Option<&Edit>)> = applied
        .iter()
        .map(|(_, lint)| (lint.span, Some(*lint), None))
        .chain(edits.iter().map(|edit| (edit.span, None, Some(edit))))
        .collect();
    changes.sort_by_key(|(span, ..)| std::cmp::Reverse(span.start));
    for (span, lint, edit) in changes {
        if let Some(lint) = lint {
            lint.suggestions[0].apply(span, &mut fixed);
        } else if let Some(edit) = edit {
            fixed.splice(span.start..span.end, edit.replacement.iter().copied());
        }
    }
    let fixed: String = fixed.into_iter().collect();

    match file {
        Some(path) if !spans.is_empty() => std::fs::write(path, &fixed)
            .map_err(|error| message!("Failed to write {}: {error}", path.display()))?,
        Some(_) => {}
        None => print!("{fixed}"),
    }

    if options.fix {
        let mut by_rule: BTreeMap<&str, usize> = BTreeMap::new();
        for (rule, _) in &applied {
            *by_rule.entry(rule).or_default() += 1;
        }
        let rules: Vec<String> = by_rule
            .iter()
            .map(|(rule, count)| format!("{rule} {count}"))
            .collect();
        let detail = if rules.is_empty() {
            String::new()
        } else {
            format!(": {}", rules.join(", "))
        };
        eprintln!("{shown_path}: {} fixes applied{detail}", applied.len());
    }

    if options.unhaper.is_some() {
        let count = |kind: Kind| edits.iter().filter(|edit| edit.kind == kind).count();
        eprintln!(
            "{shown_path}: {} edits made by --unhaper: typos {}, slips {}, letters of another script {}",
            edits.len(),
            count(Kind::Typo),
            count(Kind::Slip),
            count(Kind::Lookalike)
        );
    }

    if options.word_choice || options.unhaper.is_some() {
        let reach = word_reach(document, &spans);
        let percent = (reach.reached * 100).checked_div(reach.words).unwrap_or(0);
        eprintln!(
            "{shown_path}: the changes reach {} of {} words ({percent}%), counting the four tokens after each change. This is an estimate.",
            reach.reached, reach.words
        );

        for (span, words) in reach.untouched.iter().take(NAMED_STRETCHES) {
            let (line, column) = char_index_to_line_col(source, span.start);
            eprintln!("{shown_path}:{line}:{column}: {words} words in a row without a change");
        }
    }

    Ok(())
}
