use harper_collections::HashMap;

use crate::char_ext::CharExt;
use crate::expr::Expr;
use crate::linting::expr_linter::Chunk;
use crate::linting::{ExprLinter, Lint, LintKind, Suggestion};
use crate::{Span, Token, TokenStringExt};

/// A phrase to flag, and what may take its place.
pub(super) type Entry = (&'static str, &'static [&'static str]);

/// A part of a phrase. A phrase is matched part by part against tokens.
#[derive(Debug, PartialEq, Eq)]
enum Piece {
    Word(Vec<char>),
    Mark(char),
    Space,
}

/// Matches any of a list of phrases, whatever their capital letters and the kind of apostrophe.
/// Whitespace between two words may be a line break.
struct PhraseMatcher {
    phrases: Vec<Vec<Piece>>,
    /// The phrases that start with a word, so that most tokens need one lookup.
    by_first_word: HashMap<Vec<char>, Vec<usize>>,
}

impl PhraseMatcher {
    fn new(phrases: impl IntoIterator<Item = &'static str>) -> Self {
        let phrases: Vec<Vec<Piece>> = phrases.into_iter().map(parse_phrase).collect();
        let mut by_first_word: HashMap<Vec<char>, Vec<usize>> = HashMap::default();

        for (index, phrase) in phrases.iter().enumerate() {
            let Some(Piece::Word(first)) = phrase.first() else {
                panic!("A phrase starts with a word.");
            };
            by_first_word.entry(first.clone()).or_default().push(index);
        }

        Self {
            phrases,
            by_first_word,
        }
    }

    /// The longest phrase that starts at `cursor`: where it ends, and which one it is.
    fn find(&self, tokens: &[Token], cursor: usize, source: &[char]) -> Option<(usize, usize)> {
        let first = tokens.get(cursor)?;
        if !first.kind.is_word() {
            return None;
        }

        self.by_first_word
            .get(&normalized(first.get_ch(source)))?
            .iter()
            .filter_map(|&index| {
                let end = match_pieces(&self.phrases[index], &tokens[cursor..], source)?;
                Some((cursor + end, index))
            })
            .max()
    }
}

impl Expr for PhraseMatcher {
    fn run(&self, cursor: usize, tokens: &[Token], source: &[char]) -> Option<Span<Token>> {
        let (end, _) = self.find(tokens, cursor, source)?;
        Some(Span::new(cursor, end))
    }
}

fn normalized(word: &[char]) -> Vec<char> {
    word.iter()
        .map(|c| c.normalized().to_ascii_lowercase())
        .collect()
}

fn parse_phrase(phrase: &str) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut word = Vec::new();

    for c in phrase.chars() {
        if c.is_alphanumeric() || c == '\'' {
            word.push(c.to_ascii_lowercase());
            continue;
        }
        if !word.is_empty() {
            pieces.push(Piece::Word(std::mem::take(&mut word)));
        }
        pieces.push(if c == ' ' {
            Piece::Space
        } else {
            Piece::Mark(c)
        });
    }
    if !word.is_empty() {
        pieces.push(Piece::Word(word));
    }

    pieces
}

/// The number of tokens that the pieces take, if `tokens` starts with them.
fn match_pieces(pieces: &[Piece], tokens: &[Token], source: &[char]) -> Option<usize> {
    for (piece, token) in pieces
        .iter()
        .zip(tokens.iter().map(Some).chain(std::iter::repeat(None)))
    {
        let token = token?;
        let text = token.get_ch(source);

        let matches = match piece {
            Piece::Space => token.kind.is_whitespace(),
            Piece::Mark(mark) => text == [*mark],
            Piece::Word(word) => {
                token.kind.is_word()
                    && text.len() == word.len()
                    && text
                        .iter()
                        .zip(word)
                        .all(|(a, b)| a.normalized().to_ascii_lowercase() == *b)
            }
        };

        if !matches {
            return None;
        }
    }

    Some(pieces.len())
}

/// Flags the phrases of a list. Each phrase may have replacements, and a phrase without any can be
/// offered for removal.
pub(super) struct PhraseFlagger {
    matcher: PhraseMatcher,
    replacements: Vec<&'static [&'static str]>,
    /// The message. `{}` stands for the phrase that was found.
    message: &'static str,
    description: &'static str,
    /// Whether to offer the removal of a phrase that has no replacement.
    removable: bool,
    /// Whether a phrase counts only where no word of its clause is before it.
    at_start: bool,
}

impl PhraseFlagger {
    pub(super) fn new(
        entries: &'static [Entry],
        message: &'static str,
        description: &'static str,
        removable: bool,
        at_start: bool,
    ) -> Self {
        Self {
            matcher: PhraseMatcher::new(entries.iter().map(|(phrase, _)| *phrase)),
            replacements: entries.iter().map(|(_, with)| *with).collect(),
            message,
            description,
            removable,
            at_start,
        }
    }
}

impl ExprLinter for PhraseFlagger {
    type Unit = Chunk;

    fn expr(&self) -> &dyn Expr {
        &self.matcher
    }

    fn match_to_lint_with_context(
        &self,
        matched_tokens: &[Token],
        source: &[char],
        context: Option<(&[Token], &[Token])>,
    ) -> Option<Lint> {
        if self.at_start
            && context.is_some_and(|(before, _)| before.iter().any(|token| token.kind.is_word()))
        {
            return None;
        }

        let (_, index) = self.matcher.find(matched_tokens, 0, source)?;
        let mut span = matched_tokens.span()?;
        let found = span.get_content(source);
        let message = self
            .message
            .replace("{}", &found.iter().collect::<String>());

        let mut suggestions: Vec<Suggestion> = self.replacements[index]
            .iter()
            .map(|with| Suggestion::replace_with_match_case(with.chars().collect(), found))
            .collect();

        // Inside a clause, the phrase can go together with the space after it. At the start of one,
        // the next word would need the capital letter, so that is left to the writer.
        if suggestions.is_empty()
            && self.removable
            && let Some((before, [space, next, ..])) = context
            && before.last().is_some_and(|t| t.kind.is_whitespace())
            && space.kind.is_whitespace()
            && next.kind.is_word()
        {
            span.end = space.span.end;
            suggestions.push(Suggestion::Remove);
        }

        Some(Lint {
            span,
            lint_kind: LintKind::Style,
            suggestions,
            message,
            priority: 127,
        })
    }

    fn description(&self) -> &str {
        self.description
    }
}

#[cfg(test)]
mod tests {
    use super::{Piece, parse_phrase};

    #[test]
    fn parses_words_marks_and_spaces() {
        assert_eq!(
            parse_phrase("it's ever-evolving"),
            vec![
                Piece::Word("it's".chars().collect()),
                Piece::Space,
                Piece::Word("ever".chars().collect()),
                Piece::Mark('-'),
                Piece::Word("evolving".chars().collect()),
            ]
        );
    }
}
