use harper_collections::HashMap;

use crate::char_ext::CharExt;
use crate::expr::Expr;
use crate::indefinite_article::{InitialSound, starts_with_vowel};
use crate::linting::expr_linter::Chunk;
use crate::linting::{ExprLinter, Lint, LintKind, Suggestion};
use crate::{Dialect, Span, Token, TokenStringExt};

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

/// How many phrases in a row are looked at to tell whether the first of them changes.
const MAX_PHRASES_IN_A_ROW: usize = 32;

/// A list of phrases, those of them that stay where the list has removals, and whether its
/// phrases count at the start of a clause only.
pub(super) type PhraseList = (&'static [Entry], Option<&'static [&'static str]>, bool);

/// The phrases of all lists, to tell what a fix does to the phrase after another one.
pub(super) struct AllPhrases {
    matcher: PhraseMatcher,
    /// For each phrase, whether it has a replacement.
    replaced: Vec<bool>,
    /// For each phrase, whether its removal is offered when it has no replacement.
    removable: Vec<bool>,
}

impl AllPhrases {
    /// Each list comes with the phrases that stay, as `PhraseFlagger::new` takes them, and with
    /// whether its phrases count at the start of a clause only. Such a phrase is not flagged
    /// after another phrase, so it does not change there.
    pub(super) fn new(lists: &[PhraseList]) -> Self {
        let entries = || {
            lists.iter().flat_map(|(entries, removable, at_start)| {
                entries
                    .iter()
                    .map(move |entry| (entry, *removable, *at_start))
            })
        };

        Self {
            matcher: PhraseMatcher::new(entries().map(|((phrase, _), ..)| *phrase)),
            replaced: entries()
                .map(|((_, with), _, at_start)| !at_start && !with.is_empty())
                .collect(),
            removable: entries()
                .map(|((phrase, _), removable, at_start)| {
                    !at_start && removable.is_some_and(|stay| !stay.contains(phrase))
                })
                .collect(),
        }
    }

    /// Whether a fix changes the phrase that starts at the token: it is replaced, or it is
    /// removed. A phrase is removed only before a word that is not itself a phrase that changes,
    /// so of removable phrases in a row every second one goes, counted from the last.
    fn changes(&self, tokens: &[Token], mut at: usize, source: &[char]) -> bool {
        // The phrases in a row that are removed if the one after them does not change.
        let mut open = 0;

        let last_changes = loop {
            let Some((end, index)) = self.matcher.find(tokens, at, source) else {
                break false;
            };
            if self.replaced[index] {
                break true;
            }
            let before_a_word = tokens.get(end).is_some_and(|t| t.kind.is_whitespace())
                && tokens.get(end + 1).is_some_and(|t| t.kind.is_word());
            if !self.removable[index] || !before_a_word {
                break false;
            }
            if open == MAX_PHRASES_IN_A_ROW {
                break true;
            }
            open += 1;
            at = end + 1;
        };

        last_changes ^ (open % 2 == 1)
    }
}

/// Flags the phrases of a list. Each phrase may have replacements, and a phrase without any can be
/// offered for removal.
///
/// `removable` is `None` for a list without removals. Otherwise it holds the phrases of the list
/// that stay.
pub(super) struct PhraseFlagger {
    matcher: PhraseMatcher,
    replacements: Vec<&'static [&'static str]>,
    /// The message. `{}` stands for the phrase that was found.
    message: &'static str,
    description: &'static str,
    /// For each phrase, whether to offer its removal when it has no replacement.
    removable: Vec<bool>,
    /// Whether a phrase counts only where no word of its clause is before it.
    at_start: bool,
    all: &'static AllPhrases,
    /// The dialect decides between "a" and "an" before some words, such as "herbal".
    dialect: Dialect,
}

impl PhraseFlagger {
    pub(super) fn new(
        entries: &'static [Entry],
        message: &'static str,
        description: &'static str,
        removable: Option<&'static [&'static str]>,
        at_start: bool,
        all: &'static AllPhrases,
        dialect: Dialect,
    ) -> Self {
        Self {
            matcher: PhraseMatcher::new(entries.iter().map(|(phrase, _)| *phrase)),
            replacements: entries.iter().map(|(_, with)| *with).collect(),
            message,
            description,
            removable: entries
                .iter()
                .map(|(phrase, _)| removable.is_some_and(|stay| !stay.contains(phrase)))
                .collect(),
            at_start,
            all,
            dialect,
        }
    }
}

/// "a" or "an", when it comes right before the phrase.
fn article_before<'a>(before: &'a [Token], source: &[char]) -> Option<&'a Token> {
    match before {
        [.., article, space] if space.kind.is_whitespace() => matches!(
            article.span.get_content(source),
            ['a' | 'A'] | ['a' | 'A', 'n' | 'N']
        )
        .then_some(article),
        _ => None,
    }
}

/// The article that goes before the word, where its first sound decides that.
fn article_for(word: &[char], dialect: Dialect) -> Option<&'static str> {
    match starts_with_vowel(word, dialect)? {
        InitialSound::Vowel => Some("an"),
        InitialSound::Consonant => Some("a"),
        InitialSound::Either => None,
    }
}

fn first_word(phrase: &str) -> Vec<char> {
    phrase.chars().take_while(|c| c.is_alphanumeric()).collect()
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

        // "a" or "an" before the phrase has to fit what takes the place of the phrase, so that
        // "a deep dive" becomes "an analysis". Where it would not fit, it is replaced as well.
        let article = context.and_then(|(before, _)| article_before(before, source));
        let unfit_article = |next: &[char]| {
            let article = article?.span.get_content(source);
            article_for(next, self.dialect)
                .filter(|fit| !fit.chars().eq(article.iter().map(char::to_ascii_lowercase)))
        };
        let with_article = Span::new(article.map_or(span.start, |a| a.span.start), span.end);

        let replacements = self.replacements[index];
        let mut suggestions: Vec<Suggestion> = if replacements
            .iter()
            .any(|with| unfit_article(&first_word(with)).is_some())
        {
            let found = with_article.get_content(source);
            let suggestions = replacements
                .iter()
                .map(|with| {
                    let article: String = unfit_article(&first_word(with)).map_or_else(
                        || found.iter().take_while(|c| c.is_alphabetic()).collect(),
                        str::to_owned,
                    );
                    Suggestion::replace_phrase_with_match_case(
                        format!("{article} {with}").chars().collect(),
                        found,
                    )
                })
                .collect();
            span = with_article;
            suggestions
        } else {
            replacements
                .iter()
                .map(|with| {
                    Suggestion::replace_phrase_with_match_case(with.chars().collect(), found)
                })
                .collect()
        };

        // Inside a clause, the phrase can go together with the space after it. Where it starts a
        // sentence, the next word would need its capital letter, so that is left to the writer.
        if suggestions.is_empty()
            && self.removable[index]
            && let Some((before, after @ [space, next, ..])) = context
            // The article before the phrase is fitted to the word after it, so that word has to
            // stay as it is: "a really deeply old house" is not left as "a old house", and "a
            // really deep dive" not as "a analysis". The phrase goes where the next one stays.
            && !self.all.changes(after, 1, source)
            && before.last().is_some_and(|t| t.kind.is_whitespace())
            && (before.iter().any(|t| t.kind.is_word())
                || found.first().is_some_and(|c| c.is_lowercase()))
            && space.kind.is_whitespace()
            && next.kind.is_word()
        {
            span.end = space.span.end;
            suggestions.push(match unfit_article(next.span.get_content(source)) {
                // "an extremely big house" becomes "a big house".
                // The article is one word, so it takes the casing of one word: "A Really Old
                // House" becomes "An Old House", and "A REALLY OLD HOUSE" becomes "AN OLD HOUSE".
                Some(fit) => {
                    span.start = with_article.start;
                    let is_shouted = found.iter().filter(|c| c.is_alphabetic()).count() > 1
                        && found.iter().all(|c| !c.is_lowercase());
                    let starts_upper = source[span.start].is_uppercase();
                    let article: String = fit
                        .chars()
                        .enumerate()
                        .map(|(i, c)| {
                            if is_shouted || (i == 0 && starts_upper) {
                                c.to_ascii_uppercase()
                            } else {
                                c
                            }
                        })
                        .collect();
                    Suggestion::ReplaceWith(format!("{article} ").chars().collect())
                }
                None => Suggestion::Remove,
            });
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
