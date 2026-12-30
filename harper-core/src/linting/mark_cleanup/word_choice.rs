//! A text generator can leave a mark in its choice of words: it prefers, at each place, words
//! that a key picks from the few words before. A reader does not see it, and a program with the
//! key finds it by counting. Another wording at a place changes the count there and for the few
//! words that follow. This rule offers wordings with the same meaning, spaced so that the changes
//! reach as much of the text as they can.

use harper_collections::HashMap;
use std::sync::LazyLock;

use crate::case::copy_casing;
use crate::char_ext::CharExt;
use crate::linting::{Lint, LintKind, Linter, Suggestion};
use crate::{Document, Punctuation, Span, Token, TokenKind};

/// How many tokens after a changed one a mark is counted differently. The published scheme
/// takes the four tokens before a token as its context.
const REACH: usize = 4;

/// A stretch of this many words that no change reaches is worth rewording by hand.
const LONG_STRETCH: usize = 8;

const TABLE: &str = include_str!("rewordings.txt");

/// Verbs that take a clause, with or without "that": "I think it works" and "I think that it works".
const CLAUSE_VERBS: &[&str] = &[
    "think",
    "thinks",
    "thought",
    "believe",
    "believes",
    "believed",
    "know",
    "knows",
    "knew",
    "hope",
    "hopes",
    "hoped",
    "assume",
    "assumes",
    "assumed",
    "suppose",
    "supposes",
    "supposed",
    "guess",
    "guessed",
    "mean",
    "means",
    "meant",
    "say",
    "says",
    "said",
    "feel",
    "feels",
    "felt",
    "expect",
    "expects",
    "expected",
    "realize",
    "realizes",
    "realized",
    "notice",
    "notices",
    "noticed",
    "find",
    "finds",
    "found",
    "suggest",
    "suggests",
    "suggested",
    "show",
    "shows",
    "showed",
    "ensure",
    "ensures",
    "ensured",
    "imagine",
    "imagines",
    "imagined",
    "understand",
    "understands",
    "understood",
    "remember",
    "remembers",
    "remembered",
    "agree",
    "agrees",
    "agreed",
    "claim",
    "claims",
    "claimed",
    "argue",
    "argues",
    "argued",
    "note",
    "notes",
    "noted",
    "report",
    "reports",
    "reported",
    "confirm",
    "confirms",
    "confirmed",
    "indicate",
    "indicates",
    "indicated",
    "conclude",
    "concludes",
    "concluded",
    "decide",
    "decides",
    "decided",
    "discover",
    "discovers",
    "discovered",
    "learn",
    "learns",
    "learned",
    "prove",
    "proves",
    "proved",
];

/// The subjects that can follow such a verb. The second group can also be an object or a place,
/// so "that" is not put before those.
const SUBJECTS: &[&str] = &["he", "she", "they", "we", "i"];
const SUBJECTS_OR_OBJECTS: &[&str] = &["it", "you", "there"];

/// Words with "not" and their short forms.
const NEGATIONS: &[(&str, &str)] = &[
    ("do not", "don't"),
    ("does not", "doesn't"),
    ("did not", "didn't"),
    ("is not", "isn't"),
    ("are not", "aren't"),
    ("was not", "wasn't"),
    ("were not", "weren't"),
    ("has not", "hasn't"),
    ("have not", "haven't"),
    ("had not", "hadn't"),
    ("will not", "won't"),
    ("would not", "wouldn't"),
    ("should not", "shouldn't"),
    ("could not", "couldn't"),
    ("cannot", "can't"),
    ("must not", "mustn't"),
];

/// A subject with a verb, its short form, and both with "not".
const SUBJECT_VERBS: &[(&str, &str, &str)] = &[
    ("we are", "we're", "we aren't"),
    ("they are", "they're", "they aren't"),
    ("you are", "you're", "you aren't"),
    ("it is", "it's", "it isn't"),
    ("that is", "that's", "that isn't"),
    ("there is", "there's", "there isn't"),
    ("he is", "he's", "he isn't"),
    ("she is", "she's", "she isn't"),
];

/// What has to come after a wording for it to be replaced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Before {
    #[default]
    Anything,
    Word,
    Comma,
    Number,
    End,
}

/// Where a wording is replaced.
#[derive(Clone, Debug, Default)]
struct Guard {
    before: Before,
    at_start: bool,
    not_at_start: bool,
    after: Vec<String>,
    not_after: Vec<String>,
    not_before: Vec<String>,
    /// Not in a sentence that ends with a question mark.
    not_in_question: bool,
    /// Not before a word that can be a past participle.
    not_before_participle: bool,
}

/// A wording and the wordings that can take its place. A set phrase has none.
#[derive(Debug)]
struct Entry {
    words: Vec<String>,
    guard: Guard,
    alternatives: Vec<String>,
}

#[derive(Debug, Default)]
struct Table {
    entries: Vec<Entry>,
    /// The entries that start with a word, the longest first.
    by_first: HashMap<String, Vec<usize>>,
}

fn word_set(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "@a" => &["a", "an"],
        "@be" => &[
            "is", "are", "was", "were", "be", "been", "being", "am", "isn't", "aren't", "wasn't",
            "weren't", "it's", "that's", "he's", "she's", "there's", "we're", "they're", "you're",
            "i'm", "seems", "seem", "seemed", "becomes", "become", "became",
        ],
        "@cmp" => &["more", "most", "less", "least"],
        "@det" => &[
            "the", "a", "an", "this", "that", "these", "those", "my", "your", "his", "her", "its",
            "our", "their",
        ],
        _ => return None,
    })
}

fn lowered(text: &str) -> String {
    text.chars()
        .map(|c| c.normalized())
        .flat_map(char::to_lowercase)
        .collect()
}

fn word_list(list: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();

    for word in list.split(',').map(str::trim).filter(|w| !w.is_empty()) {
        match word.strip_prefix('@') {
            Some(_) => words.extend(
                word_set(word)
                    .ok_or_else(|| format!("unknown word set {word}"))?
                    .iter()
                    .map(|w| w.to_string()),
            ),
            None => words.push(lowered(word)),
        }
    }

    Ok(words)
}

/// Splits "soon {na:how} {nb:enough}" into its text and its notes.
fn parse_member(member: &str) -> Result<(&str, Guard), String> {
    let (text, mut notes) = match member.find('{') {
        Some(at) => (member[..at].trim(), &member[at..]),
        None => (member.trim(), ""),
    };
    let mut guard = Guard::default();

    while let Some(open) = notes.find('{') {
        let close = notes[open..]
            .find('}')
            .ok_or_else(|| format!("a note is not closed in `{member}`"))?
            + open;
        let note = &notes[open + 1..close];
        notes = &notes[close + 1..];

        match note.split_once(':') {
            None => match note {
                "bw" => guard.before = Before::Word,
                "bc" => guard.before = Before::Comma,
                "bn" => guard.before = Before::Number,
                "end" => guard.before = Before::End,
                "ss" => guard.at_start = true,
                _ => return Err(format!("unknown note {{{note}}} in `{member}`")),
            },
            Some(("a", list)) => guard.after = word_list(list)?,
            Some(("na", list)) => guard.not_after = word_list(list)?,
            Some(("nb", list)) => guard.not_before = word_list(list)?,
            Some(_) => return Err(format!("unknown note {{{note}}} in `{member}`")),
        }
    }

    if text.is_empty() {
        return Err(format!("a wording is missing in `{member}`"));
    }

    Ok((text, guard))
}

impl Table {
    fn add(
        &mut self,
        wording: &str,
        guard: Guard,
        alternatives: Vec<String>,
    ) -> Result<(), String> {
        let words: Vec<String> = wording.split_whitespace().map(lowered).collect();

        if words.is_empty() {
            return Err("a wording is empty".to_string());
        }
        if alternatives
            .iter()
            .any(|other| lowered(other) == words.join(" "))
        {
            return Err(format!("`{wording}` is offered for itself"));
        }
        if self.entries.iter().any(|entry| entry.words == words) {
            return Err(format!("`{wording}` is listed twice"));
        }

        self.by_first
            .entry(words[0].clone())
            .or_default()
            .push(self.entries.len());
        self.entries.push(Entry {
            words,
            guard,
            alternatives,
        });

        Ok(())
    }

    /// Every wording can take the place of every other one.
    fn add_ring(&mut self, members: &[(&str, Guard)]) -> Result<(), String> {
        for (i, (wording, guard)) in members.iter().enumerate() {
            let others = members
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .map(|(_, (other, _))| other.to_string())
                .collect();
            self.add(wording, guard.clone(), others)?;
        }

        Ok(())
    }

    fn add_line(&mut self, line: &str) -> Result<(), String> {
        let (kind, rest) = line
            .split_once(' ')
            .ok_or_else(|| format!("`{line}` has no wording"))?;
        let members = rest
            .split('|')
            .map(parse_member)
            .collect::<Result<Vec<_>, _>>()?;

        match kind {
            "!" => {
                for (wording, _) in members {
                    self.add(wording, Guard::default(), Vec::new())?;
                }
            }
            "=" if members.len() > 1 => self.add_ring(&members)?,
            ">" if members.len() > 1 => {
                let others = members[1..].iter().map(|(w, _)| w.to_string()).collect();
                self.add(members[0].0, members[0].1.clone(), others)?;
            }
            "v=" | "v>" if members.len() > 1 => {
                let forms: Vec<Vec<&str>> = members
                    .iter()
                    .map(|(list, _)| list.split(',').map(str::trim).collect())
                    .collect();
                if forms.iter().any(|list| list.len() != forms[0].len()) {
                    return Err(format!(
                        "the verbs of `{line}` differ in their number of forms"
                    ));
                }

                for form in 0..forms[0].len() {
                    let column: Vec<(&str, Guard)> = forms
                        .iter()
                        .zip(&members)
                        .map(|(list, (_, guard))| (list[form], guard.clone()))
                        .collect();
                    if kind == "v=" {
                        self.add_ring(&column)?;
                    } else {
                        let others = column[1..].iter().map(|(w, _)| w.to_string()).collect();
                        self.add(column[0].0, column[0].1.clone(), others)?;
                    }
                }
            }
            _ => return Err(format!("`{line}` is not a line of the table")),
        }

        Ok(())
    }

    /// The wordings that follow a pattern and need no line each.
    fn add_patterns(&mut self) -> Result<(), String> {
        let before_word = Guard {
            before: Before::Word,
            ..Guard::default()
        };
        let all_subjects = || SUBJECTS.iter().chain(SUBJECTS_OR_OBJECTS);

        for (long, short) in NEGATIONS {
            // "Don't you agree?", "Isn't it?" and "Why don't birds fly?" have no long form with
            // the same order of words. A subject can be any noun, so no question is reworded.
            let short_guard = Guard {
                not_at_start: *short != "don't",
                not_in_question: true,
                not_before: all_subjects()
                    .chain(&["this", "that", "these", "those"])
                    .map(|w| w.to_string())
                    .collect(),
                ..Guard::default()
            };
            self.add_ring(&[(long, Guard::default()), (short, short_guard)])?;
        }

        for (long, short, negated) in SUBJECT_VERBS {
            let verb = long.split(' ').nth(1).unwrap_or_default();
            // "it is not", "it isn't" and "it's not". In "he's not been here", the short form
            // stands for "has", which a participle after it can show.
            let short_guard = Guard {
                not_before_participle: verb == "is",
                ..Guard::default()
            };
            self.add_ring(&[
                (&format!("{long} not"), Guard::default()),
                (negated, Guard::default()),
                (&format!("{short} not"), short_guard),
            ])?;

            // A short form of "is" can also stand for "has", so only those of "are" get longer.
            if verb == "are" {
                self.add_ring(&[(long, before_word.clone()), (short, Guard::default())])?;
            } else {
                self.add(long, before_word.clone(), vec![short.to_string()])?;
            }
        }

        for (long, short) in [
            ("i am", "I'm"),
            ("we will", "we'll"),
            ("you will", "you'll"),
            ("they will", "they'll"),
            ("i will", "I'll"),
        ] {
            let guard = Guard {
                before: Before::Word,
                not_before: vec!["not".to_string()],
                ..Guard::default()
            };
            let long_form = if long.starts_with("i ") {
                format!("I{}", &long[1..])
            } else {
                long.to_string()
            };
            self.add(long, guard, vec![short.to_string()])?;
            self.add(short, Guard::default(), vec![long_form])?;
        }

        for (short, long) in [
            ("we've", "we have"),
            ("they've", "they have"),
            ("you've", "you have"),
            ("i've", "I have"),
        ] {
            self.add(short, Guard::default(), vec![long.to_string()])?;
        }

        for verb in CLAUSE_VERBS {
            for subject in all_subjects() {
                let shown = if *subject == "i" { "I" } else { subject };
                self.add(
                    &format!("{verb} that {subject}"),
                    before_word.clone(),
                    vec![format!("{verb} {shown}")],
                )?;
            }
            for subject in SUBJECTS {
                let shown = if *subject == "i" { "I" } else { subject };
                // "That being said, we left" has no "that" to add.
                let guard = Guard {
                    not_after: vec!["being".to_string()],
                    ..before_word.clone()
                };
                self.add(
                    &format!("{verb} {subject}"),
                    guard,
                    vec![format!("{verb} that {shown}")],
                )?;
            }
        }

        Ok(())
    }

    fn new() -> Result<Self, String> {
        let mut table = Self::default();

        for line in TABLE.lines().map(str::trim) {
            if !line.is_empty() && !line.starts_with('#') {
                table.add_line(line)?;
            }
        }
        table.add_patterns()?;

        let entries = &table.entries;
        for list in table.by_first.values_mut() {
            list.sort_by_key(|entry| std::cmp::Reverse(entries[*entry].words.len()));
        }

        Ok(table)
    }
}

static REWORDINGS: LazyLock<Table> =
    LazyLock::new(|| Table::new().expect("The table of wordings is well formed"));

/// How many tokens of a text generator a token of ours stands for. A long word is more than one.
fn units(token: &Token) -> usize {
    match token.kind {
        TokenKind::Space(_) | TokenKind::Newline(_) => 0,
        TokenKind::Word(_) if token.span.len() > 7 => 2,
        TokenKind::Unlintable => token.span.len().div_ceil(4).clamp(1, 8),
        _ => 1,
    }
}

/// Whether "an" comes before this word. Good enough for the words of the table.
fn takes_an(word: &str) -> bool {
    const SOUNDS_LIKE_A_CONSONANT: &[&str] = &["uni", "use", "usu", "uti", "eu", "one", "once"];
    const SILENT_H: &[&str] = &["hour", "honest", "honor", "heir"];

    match word.chars().next() {
        Some('a' | 'e' | 'i' | 'o' | 'u') => !SOUNDS_LIKE_A_CONSONANT
            .iter()
            .any(|start| word.starts_with(start)),
        Some('h') => SILENT_H.iter().any(|start| word.starts_with(start)),
        _ => false,
    }
}

/// A place where another wording fits.
struct Candidate<'a> {
    first: usize,
    last: usize,
    alternatives: Vec<&'a str>,
}

struct Text<'a> {
    tokens: &'a [Token],
    source: &'a [char],
    quoted: Vec<bool>,
    /// For each token, whether its sentence ends with a question mark.
    in_question: Vec<bool>,
}

impl<'a> Text<'a> {
    fn new(document: &'a Document) -> Self {
        let tokens = document.get_tokens();
        let mut quoted = vec![false; tokens.len()];

        for (i, token) in tokens.iter().enumerate() {
            if let TokenKind::Punctuation(Punctuation::Quote(quote)) = token.kind
                && let Some(twin) = quote.twin_loc
                && twin > i
                && twin < tokens.len()
            {
                quoted[i..=twin].fill(true);
            }
        }

        // A block quotation is somebody else's text, as text in quotation marks is.
        for (quoted, in_block) in quoted.iter_mut().zip(document.block_quoted()) {
            *quoted |= in_block;
        }

        let mut in_question = vec![false; tokens.len()];
        let mut asks = false;
        for (i, token) in tokens.iter().enumerate().rev() {
            if token.kind.is_sentence_terminator() {
                asks = token.kind.as_punctuation() == Some(&Punctuation::Question);
            } else if matches!(
                token.kind,
                TokenKind::ParagraphBreak | TokenKind::HeadingStart
            ) {
                asks = false;
            }
            in_question[i] = asks;
        }

        Self {
            tokens,
            source: document.get_source(),
            quoted,
            in_question,
        }
    }

    fn chars(&self, token: usize) -> &'a [char] {
        self.tokens[token].span.get_content(self.source)
    }

    fn lowered(&self, token: usize) -> String {
        self.chars(token)
            .iter()
            .map(|c| c.normalized())
            .flat_map(char::to_lowercase)
            .collect()
    }

    fn is_word(&self, token: usize) -> bool {
        self.tokens
            .get(token)
            .is_some_and(|token| token.kind.is_word())
    }

    fn is_gap(&self, token: usize) -> bool {
        self.tokens
            .get(token)
            .is_some_and(|token| token.kind.is_whitespace())
    }

    /// The word that one space or line break parts from this token.
    fn word_after(&self, token: usize) -> Option<usize> {
        (self.is_gap(token + 1) && self.is_word(token + 2)).then_some(token + 2)
    }

    fn word_before(&self, token: usize) -> Option<usize> {
        let before = token.checked_sub(2)?;
        (self.is_gap(token - 1) && self.is_word(before)).then_some(before)
    }

    fn first_char(&self, token: usize) -> Option<char> {
        self.tokens
            .get(token)
            .and_then(|token| self.source.get(token.span.start))
            .map(|c| c.normalized())
    }

    fn is_break(&self, token: usize) -> bool {
        self.tokens.get(token).is_none_or(|token| {
            matches!(
                token.kind,
                TokenKind::ParagraphBreak | TokenKind::HeadingStart
            )
        })
    }

    /// Whether the token starts a sentence, as far as the tokens before it show.
    fn starts_sentence(&self, token: usize) -> bool {
        let mut at = token;

        while at > 0 {
            at -= 1;

            if self.is_gap(at) || matches!(self.first_char(at), Some('(' | '[' | '"' | '\'')) {
                continue;
            }

            return self.is_break(at)
                || self.tokens[at].kind.is_sentence_terminator()
                || self.first_char(at) == Some(':');
        }

        true
    }

    /// Nothing is joined to the wording, as a hyphen or a slash would be.
    fn stands_alone(&self, first: usize, last: usize) -> bool {
        let free_before = first == 0
            || self.is_gap(first - 1)
            || self.is_break(first - 1)
            || matches!(self.first_char(first - 1), Some('(' | '[' | '"'));
        // A mark that a word follows at once joins the two, as the period of "notes.md" does.
        let joins_next = !self.is_gap(last + 1)
            && self
                .tokens
                .get(last + 2)
                .is_some_and(|token| token.kind.is_word() || token.kind.is_number());
        let free_after = last + 1 >= self.tokens.len()
            || self.is_gap(last + 1)
            || self.is_break(last + 1)
            || (!joins_next
                && matches!(
                    self.first_char(last + 1),
                    Some(',' | '.' | ';' | ':' | '!' | '?' | ')' | ']' | '"')
                ));

        free_before && free_after
    }

    /// Lowercase, but for a capital that starts a sentence and for the word "I". A wording with
    /// other capitals is a name or a heading.
    fn has_plain_casing(&self, first: usize, last: usize) -> bool {
        (first..=last).step_by(2).all(|token| {
            let chars = self.chars(token);
            let is_i = chars.first().is_some_and(|c| *c == 'I')
                && chars.get(1).is_none_or(|c| !c.is_alphabetic());

            is_i || chars.iter().enumerate().all(|(i, c)| {
                !c.is_uppercase() || (i == 0 && token == first && self.starts_sentence(first))
            })
        })
    }

    fn passes(&self, guard: &Guard, first: usize, last: usize) -> bool {
        let next = self.word_after(last).map(|token| self.lowered(token));
        let previous = self.word_before(first).map(|token| self.lowered(token));
        let next_char = self.first_char(last + 1);

        let before = match guard.before {
            Before::Anything => true,
            Before::Word => next.is_some(),
            Before::Comma => next_char == Some(','),
            Before::Number => {
                self.is_gap(last + 1)
                    && self
                        .tokens
                        .get(last + 2)
                        .is_some_and(|token| token.kind.is_number())
            }
            Before::End => {
                self.is_break(last + 1)
                    || matches!(next_char, Some(',' | '.' | ';' | ':' | '!' | '?' | ')'))
            }
        };
        let has = |list: &[String], word: &Option<String>| {
            word.as_ref().is_some_and(|word| list.contains(word))
        };

        before
            && (!guard.at_start || self.starts_sentence(first))
            && (!guard.not_at_start || !self.starts_sentence(first))
            && (guard.after.is_empty() || has(&guard.after, &previous))
            && !has(&guard.not_after, &previous)
            && !has(&guard.not_before, &next)
            && !(guard.not_in_question && self.in_question[first])
            && !(guard.not_before_participle
                && self.word_after(last).is_some_and(|next| {
                    let kind = &self.tokens[next].kind;
                    kind.is_verb_past_participle_form() || kind.is_verb_past_form()
                }))
    }

    /// The last token of the entry's words, if they start at this token.
    fn end_of(&self, entry: &Entry, first: usize) -> Option<usize> {
        let mut last = first;

        for word in &entry.words[1..] {
            last = self.word_after(last)?;
            if self.lowered(last) != *word {
                return None;
            }
        }

        Some(last)
    }

    /// The wording that starts at this token: its last token, and what can take its place.
    /// A set phrase gives nothing to offer, and still takes its words.
    fn wording_at(
        &self,
        table: &'static Table,
        first: usize,
    ) -> Option<(usize, Vec<&'static str>)> {
        if !self.is_word(first) {
            return None;
        }

        for entry in table.by_first.get(&self.lowered(first))?.iter() {
            let entry = &table.entries[*entry];
            let Some(last) = self.end_of(entry, first) else {
                continue;
            };

            if entry.alternatives.is_empty() {
                return Some((last, Vec::new()));
            }

            if self.quoted[first..=last].iter().any(|quoted| *quoted)
                || !self.stands_alone(first, last)
                || !self.has_plain_casing(first, last)
                || !self.passes(&entry.guard, first, last)
            {
                continue;
            }

            // After "a" or "an", only a wording that takes the same article.
            let article = self
                .word_before(first)
                .map(|token| self.lowered(token))
                .filter(|word| word == "a" || word == "an");
            let alternatives: Vec<&str> = entry
                .alternatives
                .iter()
                .map(String::as_str)
                .filter(|other| {
                    article.is_none() || takes_an(&lowered(other)) == takes_an(&entry.words[0])
                })
                .collect();

            if !alternatives.is_empty() {
                return Some((last, alternatives));
            }
        }

        None
    }

    fn candidates(&self, table: &'static Table) -> Vec<Candidate<'static>> {
        let mut found = Vec::new();
        let mut token = 0;

        while token < self.tokens.len() {
            match self.wording_at(table, token) {
                Some((last, alternatives)) => {
                    if !alternatives.is_empty() {
                        found.push(Candidate {
                            first: token,
                            last,
                            alternatives,
                        });
                    }
                    token = last + 1;
                }
                None => token += 1,
            }
        }

        found
    }

    /// The wording with the casing of the text it replaces.
    fn cased(&self, wording: &str, span: Span<char>) -> Vec<char> {
        let template = span.get_content(self.source);
        let lowered: Vec<char> = wording.chars().flat_map(char::to_lowercase).collect();
        let mut cased: Vec<char> = copy_casing(template, &lowered).into_iter().collect();

        // "I" keeps its capital wherever it stands.
        for i in 0..cased.len() {
            let starts_word = i == 0 || cased[i - 1].is_whitespace();
            let ends_word = cased
                .get(i + 1)
                .is_none_or(|c| c.is_whitespace() || *c == '\'');
            if cased[i] == 'i' && starts_word && ends_word {
                cased[i] = 'I';
            }
        }

        cased
    }
}

/// The fewest candidates whose changes reach as many tokens as the candidates can reach.
fn spaced(candidates: Vec<Candidate<'static>>, tokens: &[Token]) -> Vec<Candidate<'static>> {
    let mut unit_at = Vec::with_capacity(tokens.len() + 1);
    let mut total = 0;
    for token in tokens {
        unit_at.push(total);
        total += units(token);
    }
    unit_at.push(total);

    let starts = |candidate: &Candidate| unit_at[candidate.first];
    let reaches = |candidate: &Candidate| unit_at[candidate.last + 1] + REACH;

    let mut chosen = vec![false; candidates.len()];
    let mut need = 0;
    let mut next = 0;
    let mut best: Option<usize> = None;

    loop {
        while next < candidates.len() && starts(&candidates[next]) <= need {
            if best.is_none_or(|best| reaches(&candidates[next]) >= reaches(&candidates[best])) {
                best = Some(next);
            }
            next += 1;
        }

        match best.take() {
            Some(best) if reaches(&candidates[best]) > need => {
                need = reaches(&candidates[best]);
                chosen[best] = true;
            }
            _ => match candidates.get(next) {
                Some(candidate) => need = starts(candidate),
                None => break,
            },
        }
    }

    candidates
        .into_iter()
        .zip(chosen)
        .filter_map(|(candidate, chosen)| chosen.then_some(candidate))
        .collect()
}

/// Offers another wording with the same meaning at spaced places of a text.
pub(super) struct MarkWordChoice;

impl Linter for MarkWordChoice {
    fn lint(&mut self, document: &Document) -> Vec<Lint> {
        let text = Text::new(document);
        let candidates = text.candidates(&REWORDINGS);

        spaced(candidates, text.tokens)
            .into_iter()
            .map(|candidate| {
                let span = Span::new(
                    text.tokens[candidate.first].span.start,
                    text.tokens[candidate.last].span.end,
                );
                let found: String = span.get_content(text.source).iter().collect();

                Lint {
                    span,
                    lint_kind: LintKind::WordChoice,
                    suggestions: candidate
                        .alternatives
                        .iter()
                        .map(|wording| Suggestion::ReplaceWith(text.cased(wording, span)))
                        .collect(),
                    message: format!(
                        "Another wording of `{found}` means the same. A change here breaks up a statistical mark that a text generator may have left in the choice of words."
                    ),
                    priority: 127,
                }
            })
            .collect()
    }

    fn description(&self) -> &str {
        "Offers another wording with the same meaning at spaced places of a text. Each change breaks up a statistical mark that a text generator can leave in its choice of words, for the few words around it."
    }
}

/// How much of a text its changes reach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordReach {
    /// The words of the text.
    pub words: usize,
    /// The words that are changed or follow a change closely enough to be counted differently.
    pub reached: usize,
    /// The longer stretches that no change reaches, with their number of words, longest first.
    pub untouched: Vec<(Span<char>, usize)>,
}

/// For each token of a text, whether a change at one of the given places reaches it: the token is
/// changed, or it is one of the few tokens after a change.
///
/// A place without length is an insertion. It changes the token that starts there and the one
/// that ends there.
pub fn reached_tokens(document: &Document, changed: &[Span<char>]) -> Vec<bool> {
    let mut changed = changed.to_vec();
    changed.sort_by_key(|span| (span.start, span.end));

    let mut next_change = 0;
    let mut left = 0;

    document
        .get_tokens()
        .iter()
        .map(|token| {
            while changed.get(next_change).is_some_and(|span| {
                span.end < token.span.start || (span.end == token.span.start && !span.is_empty())
            }) {
                next_change += 1;
            }
            let is_changed = changed.get(next_change).is_some_and(|span| {
                span.start < token.span.end || (span.is_empty() && span.start == token.span.end)
            });
            let is_reached = is_changed || (left > 0 && units(token) > 0);

            if is_changed {
                left = REACH;
            } else if is_reached {
                left = left.saturating_sub(units(token));
            }
            is_reached
        })
        .collect()
}

/// Counts the words that changes at the given places of a text reach.
///
/// A mark in the choice of words is counted from each token and the few tokens before it, so a
/// change also counts for the tokens that follow it. This is an estimate: the tokens of a text
/// generator are not the tokens of this parser, and only the holder of the key can count the mark.
pub fn word_reach(document: &Document, changed: &[Span<char>]) -> WordReach {
    let reached = reached_tokens(document, changed);

    let mut reach = WordReach {
        words: 0,
        reached: 0,
        untouched: Vec::new(),
    };
    let mut stretch: Option<(Span<char>, usize)> = None;

    for (token, is_reached) in document.get_tokens().iter().zip(reached) {
        if token.kind.is_word() {
            reach.words += 1;
            reach.reached += usize::from(is_reached);
        }

        let ends_stretch = is_reached
            || matches!(
                token.kind,
                TokenKind::ParagraphBreak | TokenKind::HeadingStart
            )
            || (token.kind.is_unlintable() && token.span.len() > 1);

        if ends_stretch {
            reach.untouched.extend(stretch.take());
        } else if token.kind.is_word() {
            stretch = Some(match stretch {
                Some((span, words)) => (Span::new(span.start, token.span.end), words + 1),
                None => (token.span, 1),
            });
        }
    }
    reach.untouched.extend(stretch);

    reach.untouched.retain(|(_, words)| *words >= LONG_STRETCH);
    reach
        .untouched
        .sort_by_key(|(span, words)| (std::cmp::Reverse(*words), span.start));

    reach
}

#[cfg(test)]
mod tests {
    use super::{MarkWordChoice, REACH, REWORDINGS, Table, lowered, takes_an, word_reach};
    use crate::linting::Linter;
    use crate::linting::tests::assert_lint_count;
    use crate::spell::{Dictionary, FstDictionary};
    use crate::{Document, Span};

    /// The text with the first wording of every lint.
    fn reworded(text: &str) -> String {
        let document = Document::new_markdown_default_curated(text);
        let mut chars: Vec<char> = text.chars().collect();
        let mut lints = MarkWordChoice.lint(&document);
        lints.sort_by_key(|lint| std::cmp::Reverse(lint.span.start));

        for lint in lints {
            lint.suggestions[0].apply(lint.span, &mut chars);
        }

        chars.into_iter().collect()
    }

    #[test]
    fn the_table_is_well_formed() {
        let table = Table::new().unwrap();
        assert!(table.entries.len() > 1500, "{}", table.entries.len());
    }

    #[test]
    fn the_words_of_the_table_are_words() {
        let dictionary = FstDictionary::curated();

        for entry in &REWORDINGS.entries {
            let wordings = entry.alternatives.iter().map(|w| lowered(w));
            for wording in wordings.chain([entry.words.join(" ")]) {
                for word in wording.split(' ') {
                    let known = [word.to_string(), word.replace("i'", "I'")]
                        .iter()
                        .chain(&[if word == "i" {
                            "I".to_string()
                        } else {
                            word.to_string()
                        }])
                        .any(|form| dictionary.contains_word_str(form));
                    assert!(known, "`{word}` in `{wording}`");
                }
            }
        }
    }

    #[test]
    fn no_wording_is_one_the_slop_rules_flag() {
        let mut slop = crate::linting::slop::lint_group(crate::Dialect::American);
        let mut flagged = Vec::new();

        for entry in &REWORDINGS.entries {
            for wording in &entry.alternatives {
                let text = format!("We met them and, {wording}, they stayed for it.");
                let document = Document::new_plain_english_curated(&text);
                let lints = slop.organized_lints(&document);
                if lints.values().any(|lints| !lints.is_empty()) && !flagged.contains(wording) {
                    flagged.push(wording.clone());
                }
            }
        }

        assert!(flagged.is_empty(), "{flagged:?}");
    }

    #[test]
    fn articles() {
        assert!(takes_an("enormous") && takes_an("hour") && takes_an("entire"));
        assert!(!takes_an("huge") && !takes_an("useful") && !takes_an("whole"));
    }

    #[test]
    fn rewords_phrases() {
        assert_eq!(
            reworded("We did it in order to save time."),
            "We did it to save time."
        );
        assert_eq!(
            reworded("In order to save time, we stopped."),
            "To save time, we stopped."
        );
        assert_eq!(
            reworded("However, the test fails."),
            "Nevertheless, the test fails."
        );
        assert_eq!(
            reworded("The tool does not start."),
            "The tool doesn't start."
        );
        assert_eq!(reworded("It can't start."), "It cannot start.");
    }

    #[test]
    fn keeps_capitals_and_the_word_i() {
        assert_eq!(reworded("Maybe that helps."), "Perhaps that helps.");
        assert_eq!(
            reworded("In my opinion, that helps."),
            "In my view, that helps."
        );
        assert_eq!(
            reworded("The plan, in my view, helps."),
            "The plan, in my opinion, helps."
        );
        assert_eq!(reworded("You know I am here."), "You know that I am here.");
    }

    #[test]
    fn takes_and_adds_that() {
        assert_eq!(reworded("We know that it works."), "We know it works.");
        assert_eq!(
            reworded("They said he left early."),
            "They said that he left early."
        );
        // "it" can be what is known, so nothing is added.
        assert_lint_count("They know it well.", MarkWordChoice, 0);
    }

    #[test]
    fn keeps_a_contraction_in_a_question() {
        for text in [
            "Why don't birds fly?",
            "Why doesn't the plan work?",
            "So the tests didn't run?",
        ] {
            assert_lint_count(text, MarkWordChoice, 0);
        }
        assert_eq!(
            reworded("Why not? The plan doesn't work."),
            "Why not? The plan does not work."
        );
    }

    #[test]
    fn keeps_a_contraction_that_means_has() {
        for text in ["He's not been here.", "It's not worked since Monday."] {
            assert_lint_count(text, MarkWordChoice, 0);
        }
        assert_eq!(reworded("He isn't here."), "He is not here.");
        assert_eq!(reworded("She's not here."), "She is not here.");
        assert_eq!(reworded("They're not done."), "They are not done.");
    }

    #[test]
    fn leaves_block_quotations_alone() {
        assert_lint_count("> Maybe that helps.", MarkWordChoice, 0);
        assert_lint_count("> She said so.\n> Maybe that helps.\n", MarkWordChoice, 0);
        assert_lint_count("> She said so.\nMaybe that helps.\n", MarkWordChoice, 0);
        assert_eq!(
            reworded("> She said so.\n\nMaybe that helps."),
            "> She said so.\n\nPerhaps that helps."
        );
    }

    #[test]
    fn keeps_plainly() {
        // "plainly" can mean "simply", and "clearly" can mean "so that it can be heard".
        assert_lint_count("She was plainly dressed.", MarkWordChoice, 0);
        assert_lint_count("He spoke clearly.", MarkWordChoice, 0);
    }

    #[test]
    fn keeps_quantity_apart_from_distance() {
        assert_lint_count("Eat as much as possible.", MarkWordChoice, 0);
        assert_lint_count("Go as far as possible.", MarkWordChoice, 0);
    }

    #[test]
    fn follows_the_notes() {
        // "however" as "in whatever way" has no comma.
        assert_lint_count("Do it however you like.", MarkWordChoice, 0);
        // Only before a number.
        assert_eq!(
            reworded("It has more than 40 rules."),
            "It has over 40 rules."
        );
        assert_lint_count("The team was more than happy.", MarkWordChoice, 0);
        // A question has no long form with the same order.
        assert_lint_count("Why don't you try?", MarkWordChoice, 0);
        assert_lint_count("Isn't the plan good?", MarkWordChoice, 0);
        assert_lint_count("Why don't birds fly?", MarkWordChoice, 0);
        assert_lint_count("Why doesn't the plan work?", MarkWordChoice, 0);
        assert_eq!(reworded("Birds don't fly here."), "Birds do not fly here.");
        // A set phrase stays.
        assert_lint_count("The plan as a whole works.", MarkWordChoice, 0);
        assert_lint_count("It works as well as the old one.", MarkWordChoice, 0);
        // "is needed to" is not "is had to", and "the need to" is not "the have to".
        assert_lint_count("A key is needed to open it.", MarkWordChoice, 0);
        assert_lint_count("The need to rest grew.", MarkWordChoice, 0);
        assert_eq!(reworded("You need to rest."), "You have to rest.");
        assert_lint_count("That being said we left.", MarkWordChoice, 0);
        // "besides" and "apart from" can add or leave out, so they do not stand for wordings
        // that only add, and nothing stands for them.
        assert_eq!(
            reworded("In addition to Alice, the group left."),
            "Along with Alice, the group left."
        );
        assert_lint_count("Apart from Alice, the group left.", MarkWordChoice, 0);
        assert_lint_count("Aside from Alice, the group left.", MarkWordChoice, 0);
        assert_eq!(
            reworded("The group left, except for Alice."),
            "The group left, apart from Alice."
        );
    }

    #[test]
    fn keeps_the_article_right() {
        assert_eq!(reworded("It read an entire file."), "It read a whole file.");
        assert_eq!(reworded("It was a huge file."), "It was a massive file.");
        assert_eq!(
            reworded("It read the entire file."),
            "It read the whole file."
        );
    }

    #[test]
    fn leaves_names_quotes_code_and_joined_words() {
        assert_lint_count("See the page Maybe Later for it.", MarkWordChoice, 0);
        assert_lint_count("He wrote \"maybe later\" on it.", MarkWordChoice, 0);
        assert_lint_count("Run `maybe` and then stop.", MarkWordChoice, 0);
        assert_lint_count("A maybe-later list is here.", MarkWordChoice, 0);
        assert_lint_count("IN ORDER TO SAVE TIME", MarkWordChoice, 0);
        assert_lint_count("Open maybe.txt and then stop.", MarkWordChoice, 0);
    }

    #[test]
    fn matches_across_a_line_break() {
        assert_eq!(
            reworded("We did it in order\n  to save time."),
            "We did it to save time."
        );
    }

    #[test]
    fn spaces_its_changes() {
        // Two wordings are within reach of the first change. The later one reaches further, so
        // the one between them is left as it is.
        let text = "Maybe everyone often left the old gray house on the hill.";
        let document = Document::new_plain_english_curated(text);
        let lints = MarkWordChoice.lint(&document);
        let found: Vec<String> = lints
            .iter()
            .map(|lint| lint.span.get_content_string(document.get_source()))
            .collect();
        assert_eq!(found, ["Maybe", "often"]);
    }

    #[test]
    fn a_fixed_text_has_wordings_of_the_table_again() {
        // Every wording of a ring is in the table, so the rule never runs out of changes.
        let once = reworded("Maybe everyone tries to help.");
        assert_ne!(once, "Maybe everyone tries to help.");
        assert_ne!(reworded(&once), once);
    }

    #[test]
    fn counts_the_reach_of_changes() {
        let text =
            "One two three four five six seven eight nine ten eleven twelve thirteen fourteen.";
        let document = Document::new_plain_english_curated(text);

        let none = word_reach(&document, &[]);
        assert_eq!((none.words, none.reached), (14, 0));
        assert_eq!(none.untouched.len(), 1);
        assert_eq!(none.untouched[0].1, 14);

        // "two" and the words within the reach after it.
        let one = word_reach(&document, &[Span::new(4, 7)]);
        assert_eq!(one.reached, 1 + REACH);
        assert_eq!(one.untouched.len(), 1);
        assert_eq!(one.untouched[0].1, 8);
    }
}
