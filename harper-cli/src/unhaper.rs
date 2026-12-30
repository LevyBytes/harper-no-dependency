//! Makes a text a little worse on purpose, the reverse of what Harper does, for
//! `harper-cli lint --unhaper`: a typo here, a slip there, a filler word, and now and then a
//! letter of another script that looks the same. The edits are the small ones that people make. They change the
//! tokens of a text where no rewording does, which also breaks up a statistical mark in the
//! choice of words.
//!
//! The name is "unharper" with a typo, on purpose.

use harper_core::linting::mark_cleanup::reached_tokens;
use harper_core::spell::{Dictionary, FstDictionary};
use harper_core::{Document, Punctuation, Span, Token, TokenKind};

/// What `--unhaper` was given.
#[derive(Debug, Clone, Copy)]
pub struct Unhaper {
    /// How many words of a hundred get an edit.
    pub percent: usize,
    /// Another seed gives other edits for the same text.
    pub seed: u64,
}

/// The most and the fewest words of a hundred that may get an edit.
pub const MAX_PERCENT: usize = 50;
pub const MIN_PERCENT: usize = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A misspelled word.
    Typo,
    /// A word for one that sounds the same, a lost apostrophe, a doubled word or a lost comma.
    Slip,
    /// A word or phrase that adds nothing, as "Well," before a sentence or "actually" after "is".
    Filler,
    /// A letter of another script that looks the same.
    Lookalike,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub span: Span<char>,
    pub replacement: Vec<char>,
    pub kind: Kind,
}

/// A word that allows a slip gets it one time in this many.
const SLIP_ODDS: usize = 2;

/// One in this many of the other edits is a letter of another script. It is by far the rarest
/// edit, as it is the one that people do not make.
const LOOKALIKE_ODDS: usize = 25;

/// One edit in this many waits for the next place that allows a filler, for at most
/// `FILLER_PATIENCE` words. Without that, few edits would fall due at such a place.
const FILLER_SHARE: usize = 4;
const FILLER_PATIENCE: usize = 12;

/// An edit that does not wait for a filler still becomes one this often at a place that allows
/// it, and this often at the end of a sentence.
const FILLER_ODDS: usize = 2;
const CLOSING_FILLER_ODDS: usize = 4;

/// The fewest words of a sentence that gets a filler at its end.
const WORDS_FOR_A_CLOSING_FILLER: usize = 6;

/// One comma in this many that are due for an edit is dropped.
const COMMA_ODDS: usize = 4;

/// Words that people often misspell, and how.
const MISSPELLINGS: &[(&str, &str)] = &[
    ("about", "abotu"),
    ("accommodate", "accomodate"),
    ("across", "accross"),
    ("address", "adress"),
    ("argument", "arguement"),
    ("basically", "basicly"),
    ("because", "becuase"),
    ("beginning", "begining"),
    ("believe", "beleive"),
    ("calendar", "calender"),
    ("could", "coudl"),
    ("definitely", "definately"),
    ("different", "diffrent"),
    ("environment", "enviroment"),
    ("example", "exmaple"),
    ("existence", "existance"),
    ("finally", "finaly"),
    ("friend", "freind"),
    ("government", "goverment"),
    ("guarantee", "garantee"),
    ("have", "ahve"),
    ("height", "heigth"),
    ("however", "howver"),
    ("immediately", "immediatly"),
    ("independent", "independant"),
    ("just", "jsut"),
    ("language", "langauge"),
    ("length", "lenght"),
    ("library", "libary"),
    ("maintenance", "maintainance"),
    ("necessary", "neccessary"),
    ("occasionally", "occasionaly"),
    ("occurred", "occured"),
    ("people", "poeple"),
    ("probably", "probaly"),
    ("publicly", "publically"),
    ("really", "realy"),
    ("receive", "recieve"),
    ("recommend", "reccomend"),
    ("referred", "refered"),
    ("separate", "seperate"),
    ("should", "shoudl"),
    ("something", "somethign"),
    ("successful", "succesful"),
    ("that", "taht"),
    ("the", "teh"),
    ("their", "thier"),
    ("thing", "thign"),
    ("this", "tihs"),
    ("tomorrow", "tommorow"),
    ("truly", "truely"),
    ("until", "untill"),
    ("usually", "usualy"),
    ("weird", "wierd"),
    ("what", "waht"),
    ("which", "wich"),
    ("with", "wiht"),
    ("would", "woudl"),
];

/// Words that people write for one another.
const MIXUPS: &[(&str, &str)] = &[
    ("their", "there"),
    ("there", "their"),
    ("your", "you're"),
    ("you're", "your"),
    ("its", "it's"),
    ("it's", "its"),
    ("then", "than"),
    ("than", "then"),
    ("affect", "effect"),
    ("effect", "affect"),
    ("lose", "loose"),
    ("whose", "who's"),
    ("who's", "whose"),
    ("too", "to"),
    ("that's", "thats"),
];

/// Fillers that open a sentence, as in "Well, the plan works."
const OPENING_FILLERS: &[&str] = &[
    "Well",
    "Honestly",
    "Actually",
    "Basically",
    "So",
    "I mean",
    "Look",
    "To be fair",
    "In fact",
];

/// Fillers after a form of "be", as in "The plan is actually good."
const INNER_FILLERS: &[&str] = &[
    "actually",
    "really",
    "basically",
    "just",
    "simply",
    "kind of",
    "sort of",
    "pretty much",
];

/// Fillers that close a sentence, as in "The plan works, you know."
const CLOSING_FILLERS: &[&str] = &["really", "you know", "I think", "honestly", "to be honest"];

/// Words that start a sentence and can follow an opening filler. All but "I" lose their capital.
const OPENERS: &[&str] = &[
    "The", "This", "That", "These", "Those", "It", "We", "You", "They", "He", "She", "There", "A",
    "An", "In", "On", "At", "For", "When", "If", "As", "To", "Some", "Many", "Most", "Each",
    "Every", "All", "Our", "My", "Your", "Their", "His", "Her", "Its", "One", "Then", "Here", "I",
];

const BE_FORMS: &[&str] = &["is", "are", "was", "were"];

/// After these, a form of "be" belongs to a question or a comparison, where no filler fits.
const NO_FILLER_AFTER: &[&str] = &[
    "what", "how", "where", "why", "who", "when", "which", "whose", "whom", "as", "than", "so",
    "nor", "neither",
];

/// Before these, a form of "be" has its subject after it, or has a filler already.
const NO_FILLER_BEFORE: &[&str] = &[
    "it",
    "he",
    "she",
    "they",
    "we",
    "you",
    "i",
    "this",
    "that",
    "there",
    "these",
    "those",
    "not",
    "actually",
    "really",
    "basically",
    "just",
    "simply",
    "kind",
    "sort",
    "pretty",
];

/// Short words that people type twice.
const DOUBLED: &[&str] = &["the", "a", "to", "of", "in", "is", "and", "that", "it"];

/// Latin letters and the Cyrillic letters that look like them.
const LOOKALIKES: &[(char, char)] = &[
    ('a', '\u{0430}'),
    ('c', '\u{0441}'),
    ('e', '\u{0435}'),
    ('i', '\u{0456}'),
    ('o', '\u{043E}'),
    ('p', '\u{0440}'),
    ('x', '\u{0445}'),
    ('y', '\u{0443}'),
];

/// The keys next to a key.
fn neighbors(key: char) -> &'static str {
    match key {
        'a' => "sqz",
        'b' => "vgn",
        'c' => "xdv",
        'd' => "sfe",
        'e' => "wrd",
        'f' => "dgr",
        'g' => "fht",
        'h' => "gjy",
        'i' => "uok",
        'j' => "hku",
        'k' => "jli",
        'l' => "kop",
        'm' => "nk",
        'n' => "bmh",
        'o' => "ipl",
        'p' => "ol",
        'q' => "wa",
        'r' => "etf",
        's' => "adw",
        't' => "ryg",
        'u' => "yij",
        'v' => "cbf",
        'w' => "qes",
        'x' => "zcs",
        'y' => "tuh",
        'z' => "xa",
        _ => "",
    }
}

/// A small generator of numbers that gives the same ones for the same seed.
struct Random(u64);

impl Random {
    fn new(seed: u64, text: &[char]) -> Self {
        // The text takes part, so two texts do not get their edits at the same places.
        let mut state = seed ^ 0xCBF2_9CE4_8422_2325;
        for c in text {
            state = (state ^ *c as u64).wrapping_mul(0x0000_0100_0000_01B3);
        }
        Self(state)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number below `bound`, which is not zero.
    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound.max(1) as u64) as usize
    }
}

fn pair<'a>(table: &'a [(&str, &str)], word: &str) -> Option<&'a str> {
    table
        .iter()
        .find(|(from, _)| *from == word)
        .map(|(_, to)| *to)
}

/// A misspelling of the word that is no word itself, and keeps its first and its last letter.
fn typo(word: &str, random: &mut Random, dictionary: &impl Dictionary) -> Option<String> {
    if let Some(known) = pair(MISSPELLINGS, word) {
        return Some(known.to_string());
    }

    let letters: Vec<char> = word.chars().collect();
    if letters.len() < 5 || !letters.iter().all(char::is_ascii_lowercase) {
        return None;
    }
    let inner = letters.len() - 2;

    for _ in 0..8 {
        let mut changed = letters.clone();
        let at = 1 + random.below(inner);

        match random.below(4) {
            // Two letters change places.
            0 if at + 1 < letters.len() - 1 => changed.swap(at, at + 1),
            // A letter is lost, one of a pair if there is a pair.
            1 => {
                let double = (1..letters.len() - 1).find(|i| letters[*i] == letters[*i - 1]);
                changed.remove(double.unwrap_or(at));
            }
            // A letter comes twice.
            2 => changed.insert(at, letters[at]),
            // The key next to the right one.
            _ => {
                let near: Vec<char> = neighbors(letters[at]).chars().collect();
                if near.is_empty() {
                    continue;
                }
                changed[at] = near[random.below(near.len())];
            }
        }

        let changed: String = changed.into_iter().collect();
        if changed != word && !dictionary.contains_word_str(&changed) {
            return Some(changed);
        }
    }

    None
}

/// Another word that sounds the same, the word without its apostrophe, or the word twice.
fn slip(word: &str) -> Option<String> {
    if let Some(other) = pair(MIXUPS, word) {
        return Some(other.to_string());
    }
    if word.ends_with("n't") {
        return Some(word.replace('\'', ""));
    }
    if DOUBLED.contains(&word) {
        return Some(format!("{word} {word}"));
    }

    None
}

/// The word with one letter of another script that looks the same.
fn lookalike(word: &str, random: &mut Random) -> Option<String> {
    let letters: Vec<char> = word.chars().collect();
    let places: Vec<(usize, char)> = letters
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            LOOKALIKES
                .iter()
                .find(|(latin, _)| latin == c)
                .map(|(_, other)| (i, *other))
        })
        .collect();

    if letters.len() < 4 || places.is_empty() || !letters.iter().all(char::is_ascii_lowercase) {
        return None;
    }

    let (at, other) = places[random.below(places.len())];
    let mut changed = letters;
    changed[at] = other;
    Some(changed.into_iter().collect())
}

/// The tokens that are between quotation marks or in a heading.
fn kept_as_written(document: &Document) -> Vec<bool> {
    let tokens = document.get_tokens();
    // A block quotation is somebody else's text, as text in quotation marks is.
    let mut kept = document.block_quoted();
    let mut in_heading = false;

    for (i, token) in tokens.iter().enumerate() {
        match token.kind {
            TokenKind::HeadingStart => in_heading = true,
            // A heading can have several lines, so it ends with its paragraph.
            TokenKind::ParagraphBreak => in_heading = false,
            TokenKind::Punctuation(Punctuation::Quote(quote)) => {
                if let Some(twin) = quote.twin_loc
                    && twin > i
                    && twin < tokens.len()
                {
                    kept[i..=twin].fill(true);
                }
            }
            _ => {}
        }
        kept[i] |= in_heading;
    }

    kept
}

/// Whether nothing is joined to the token, as a hyphen, a slash or a file ending would be.
fn stands_alone(tokens: &[Token], source: &[char], at: usize) -> bool {
    let first_char = |token: &Token| source.get(token.span.start).copied();
    let is_free = |token: Option<&Token>, marks: &[char]| {
        token.is_none_or(|token| {
            token.kind.is_whitespace()
                || matches!(token.kind, TokenKind::ParagraphBreak)
                || first_char(token).is_some_and(|c| marks.contains(&c))
        })
    };

    // A mark that a word follows at once joins the two, as the period of "notes.md" does.
    let joins_next = tokens
        .get(at + 1)
        .is_some_and(|token| !token.kind.is_whitespace())
        && tokens
            .get(at + 2)
            .is_some_and(|token| token.kind.is_word() || token.kind.is_number());

    !joins_next
        && is_free(at.checked_sub(1).and_then(|i| tokens.get(i)), &['(', '['])
        && is_free(
            tokens.get(at + 1),
            &[',', '.', ';', ':', '!', '?', ')', ']'],
        )
}

/// The edits for a text, apart from the places that are taken by other changes.
///
/// About `percent` of a hundred words get one, at places that the seed and the text decide. A
/// place that another change reaches, which is the change and the few tokens after it, gets none
/// and starts the count to the next edit again.
pub fn edits(document: &Document, taken: &[Span<char>], options: &Unhaper) -> Vec<Edit> {
    let tokens = document.get_tokens();
    let source = document.get_source();
    let dictionary = FstDictionary::curated();
    let kept = kept_as_written(document);

    let reached = reached_tokens(document, taken);

    let gap = (100 / options.percent.clamp(MIN_PERCENT, MAX_PERCENT)).max(2);
    let mut random = Random::new(options.seed, source);
    // How many words to the next edit, and whether it waits for a place that allows a filler.
    let wait_for = |random: &mut Random| {
        (
            gap / 2 + 1 + random.below(gap),
            random.below(FILLER_SHARE) == 0,
        )
    };
    let (mut wait, mut waits_for_filler) = (1 + random.below(gap), false);
    let mut overdue = 0;
    let mut found = Vec::new();

    let lowered = |token: &Token| -> String {
        token
            .span
            .get_content(source)
            .iter()
            .flat_map(|c| c.to_lowercase())
            .collect()
    };
    let mut at_start = true;
    let mut sentence_words = 0;

    for (i, token) in tokens.iter().enumerate() {
        // Where the sentence stands at this token, before the token counts.
        let starts_sentence = at_start;
        let words_before = sentence_words;
        if matches!(
            token.kind,
            TokenKind::ParagraphBreak | TokenKind::HeadingStart
        ) || token.kind.is_sentence_terminator()
        {
            at_start = true;
            sentence_words = 0;
        } else if !token.kind.is_whitespace() {
            at_start = false;
            sentence_words += usize::from(token.kind.is_word());
        }

        if reached[i] {
            (wait, waits_for_filler) = wait_for(&mut random);
            continue;
        }

        let is_comma = token.kind.is_comma();
        let is_period = token.span.len() == 1 && source[token.span.start] == '.';
        if !(token.kind.is_word() || is_comma || is_period) {
            continue;
        }
        if wait > 0 {
            wait -= usize::from(token.kind.is_word());
            overdue = 0;
        } else {
            overdue += usize::from(token.kind.is_word());
        }
        if wait > 0 || kept[i] {
            continue;
        }
        let wants_filler = waits_for_filler && overdue <= FILLER_PATIENCE;

        if is_comma {
            // A comma before a word, as in "first, we", and not one in a number or a list of code.
            let before_word = tokens.get(i + 1).is_some_and(|t| t.kind.is_whitespace())
                && tokens.get(i + 2).is_some_and(|t| t.kind.is_word());
            let after_word = i > 0 && tokens[i - 1].kind.is_word();
            if !wants_filler && before_word && after_word && random.below(COMMA_ODDS) == 0 {
                found.push(Edit {
                    span: token.span,
                    replacement: Vec::new(),
                    kind: Kind::Slip,
                });
                (wait, waits_for_filler) = wait_for(&mut random);
            }
            continue;
        }

        if is_period {
            // The period of a sentence of some length: a known word before it, and after it
            // the end of the text, of the paragraph, or a capital letter.
            let after_word = i > 0 && matches!(tokens[i - 1].kind, TokenKind::Word(Some(_)));
            let ends_sentence = match (tokens.get(i + 1), tokens.get(i + 2)) {
                (None, _) => true,
                (Some(next), _) if matches!(next.kind, TokenKind::ParagraphBreak) => true,
                (Some(next), after) if next.kind.is_whitespace() => after.is_none_or(|after| {
                    matches!(after.kind, TokenKind::ParagraphBreak)
                        || source[after.span.start].is_uppercase()
                }),
                _ => false,
            };
            if after_word
                && ends_sentence
                && words_before >= WORDS_FOR_A_CLOSING_FILLER
                && (wants_filler || random.below(CLOSING_FILLER_ODDS) == 0)
            {
                let filler = CLOSING_FILLERS[random.below(CLOSING_FILLERS.len())];
                found.push(Edit {
                    span: token.span,
                    replacement: format!(", {filler}.").chars().collect(),
                    kind: Kind::Filler,
                });
                (wait, waits_for_filler) = wait_for(&mut random);
            }
            continue;
        }

        // Only a word that the dictionary knows, in lowercase, so that names stay as they are.
        let is_known = matches!(token.kind, TokenKind::Word(Some(_)));
        let word: String = token
            .span
            .get_content(source)
            .iter()
            .map(|c| {
                if matches!(c, '\u{2019}' | '\u{2018}') {
                    '\''
                } else {
                    *c
                }
            })
            .collect();
        if !is_known || !stands_alone(tokens, source, i) {
            continue;
        }

        // A filler before the first word of a sentence, or after a form of "be" that has its
        // subject before it and what is said of the subject after it.
        let next_word = tokens
            .get(i + 2)
            .filter(|next| tokens[i + 1].kind.is_whitespace() && next.kind.is_word())
            .map(lowered);
        let previous_word = (i >= 2 && tokens[i - 1].kind.is_whitespace())
            .then(|| &tokens[i - 2])
            .filter(|previous| previous.kind.is_word())
            .map(lowered);
        let filler = if starts_sentence && OPENERS.contains(&word.as_str()) && next_word.is_some() {
            let opening = OPENING_FILLERS[random.below(OPENING_FILLERS.len())];
            let first = if word == "I" {
                word.clone()
            } else {
                word.to_lowercase()
            };
            Some(format!("{opening}, {first}"))
        } else if BE_FORMS.contains(&word.as_str())
            && previous_word.is_some_and(|previous| !NO_FILLER_AFTER.contains(&previous.as_str()))
            && next_word.is_some_and(|next| !NO_FILLER_BEFORE.contains(&next.as_str()))
        {
            Some(format!(
                "{word} {}",
                INNER_FILLERS[random.below(INNER_FILLERS.len())]
            ))
        } else {
            None
        };
        if let Some(filler) = filler
            && (wants_filler || random.below(FILLER_ODDS) == 0)
        {
            found.push(Edit {
                span: token.span,
                replacement: filler.chars().collect(),
                kind: Kind::Filler,
            });
            (wait, waits_for_filler) = wait_for(&mut random);
            continue;
        }

        let is_plain = word.chars().all(|c| c.is_ascii_lowercase() || c == '\'');
        if !is_plain || wants_filler {
            continue;
        }

        // A word that has no edit of the kind drawn stays as it is, and the next word is tried.
        let slip = slip(&word).filter(|_| random.below(SLIP_ODDS) == 0);
        let (kind, edit) = if let Some(slip) = slip {
            (Kind::Slip, Some(slip))
        } else if random.below(LOOKALIKE_ODDS) == 0 {
            (Kind::Lookalike, lookalike(&word, &mut random))
        } else {
            (Kind::Typo, typo(&word, &mut random, &*dictionary))
        };

        if let Some(edit) = edit {
            found.push(Edit {
                span: token.span,
                replacement: edit.chars().collect(),
                kind,
            });
            (wait, waits_for_filler) = wait_for(&mut random);
        }
    }

    found
}

#[cfg(test)]
mod tests {
    use harper_core::linting::mark_cleanup::reached_tokens;
    use harper_core::spell::{Dictionary, FstDictionary};
    use harper_core::{Document, Span};

    use super::{Edit, Kind, LOOKALIKES, MISSPELLINGS, MIXUPS, Unhaper, edits};

    const PARAGRAPH: &str = "the team wanted a simple report, and their manager asked for it before the meeting. \
        it doesn't take long to write something useful when people believe that the numbers are right. \
        however, nobody could remember which version of the document was the latest one, so they checked again. \
        then the whole group agreed that a different approach would probably work better than the first one. ";

    fn text() -> String {
        PARAGRAPH.repeat(6)
    }

    fn edits_of(text: &str, percent: usize, seed: u64) -> Vec<Edit> {
        let document = Document::new_markdown_default_curated(text);
        edits(&document, &[], &Unhaper { percent, seed })
    }

    fn applied(text: &str, edits: &[Edit]) -> String {
        let mut chars: Vec<char> = text.chars().collect();
        for edit in edits.iter().rev() {
            chars.splice(
                edit.span.start..edit.span.end,
                edit.replacement.iter().copied(),
            );
        }
        chars.into_iter().collect()
    }

    #[test]
    fn the_tables_hold_words_and_misspellings() {
        let dictionary = FstDictionary::curated();

        for (word, misspelled) in MISSPELLINGS {
            assert!(dictionary.contains_word_str(word), "{word}");
            assert!(!dictionary.contains_word_str(misspelled), "{misspelled}");
        }
        for (word, _) in MIXUPS {
            assert!(dictionary.contains_word_str(word), "{word}");
        }
    }

    #[test]
    fn the_same_seed_gives_the_same_edits() {
        let text = text();
        assert_eq!(edits_of(&text, 10, 7), edits_of(&text, 10, 7));
        assert_ne!(edits_of(&text, 10, 7), edits_of(&text, 10, 8));
    }

    #[test]
    fn the_rate_sets_how_many_words_change() {
        let text = text();
        let words = text.split_whitespace().count();

        let few = edits_of(&text, 2, 1).len();
        let many = edits_of(&text, 20, 1).len();

        assert!(few >= 1 && few <= words * 5 / 100, "{few} of {words}");
        assert!(
            many > few * 3 && many <= words * 35 / 100,
            "{many} of {words}"
        );
    }

    #[test]
    fn a_typo_is_no_word_and_keeps_its_first_letter() {
        let text = text();
        let dictionary = FstDictionary::curated();
        let document = Document::new_markdown_default_curated(&text);
        let typos: Vec<Edit> = (0..20)
            .flat_map(|seed| edits_of(&text, 25, seed))
            .filter(|edit| edit.kind == Kind::Typo)
            .collect();

        assert!(typos.len() > 100);
        for typo in typos {
            let old = typo.span.get_content_string(document.get_source());
            let new: String = typo.replacement.iter().collect();
            assert!(!dictionary.contains_word_str(&new), "{old} gave {new}");
            assert_eq!(old.chars().next(), new.chars().next(), "{old} gave {new}");
        }
    }

    #[test]
    fn letters_of_another_script_are_the_rarest_edit() {
        let text = text();
        let all: Vec<Edit> = (0..20).flat_map(|seed| edits_of(&text, 25, seed)).collect();
        let count = |kind: Kind| all.iter().filter(|edit| edit.kind == kind).count();

        assert!(count(Kind::Lookalike) > 0 && count(Kind::Slip) > 0);
        assert!(count(Kind::Lookalike) * 8 < count(Kind::Typo));
        assert!(count(Kind::Lookalike) * 2 < count(Kind::Slip));

        for edit in all.iter().filter(|edit| edit.kind == Kind::Lookalike) {
            let other = edit
                .replacement
                .iter()
                .filter(|c| LOOKALIKES.iter().any(|(_, other)| other == *c))
                .count();
            assert_eq!(other, 1);
        }
    }

    #[test]
    fn names_quotations_code_and_headings_stay() {
        let text = "# the report about their people\n\nShe wrote \"their people believe that\" and ran `their people believe` with Berlin and Their-People for file.their today.";
        for seed in 0..40 {
            let edits = edits_of(text, 50, seed);
            let changed = applied(text, &edits);
            assert!(
                changed.starts_with("# the report about their people\n"),
                "{changed}"
            );
            assert!(
                changed.contains("\"their people believe that\""),
                "{changed}"
            );
            assert!(changed.contains("`their people believe`"), "{changed}");
            assert!(changed.contains("Berlin"), "{changed}");
            assert!(changed.contains("Their-People"), "{changed}");
            assert!(changed.contains("file.their"), "{changed}");
        }
    }

    #[test]
    fn a_block_quotation_stays() {
        let quotation =
            "> their people believe that their simple report\n> about their work is their people\n";
        let text = format!(
            "{quotation}\nShe wrote that their people believe their simple report about their work today.\n"
        );
        let mut edited = 0;

        for seed in 0..40 {
            let edits = edits_of(&text, 50, seed);
            let changed = applied(&text, &edits);
            assert!(changed.starts_with(quotation), "{changed}");
            edited += edits.len();
        }
        // The text after the quotation is not part of it.
        assert!(edited > 0);
    }

    #[test]
    fn a_heading_of_two_lines_stays() {
        let heading = "the report about their people\ntheir people believe that\n---\n";
        let text = format!(
            "{heading}\nShe wrote that their people believe their simple report about their work today.\n"
        );
        let mut edited = 0;

        for seed in 0..40 {
            let edits = edits_of(&text, 50, seed);
            let changed = applied(&text, &edits);
            assert!(changed.starts_with(heading), "{changed}");
            edited += edits.len();
        }
        // The text after the heading is not part of it.
        assert!(edited > 0);
    }

    #[test]
    fn fillers_open_a_sentence_follow_be_or_close_a_sentence() {
        let text = "The team wanted a simple report before the meeting on that day. It was ready in time for all of them. This plan is good for the whole group of people here. We know what is needed for the next release of it. ".repeat(6);
        let document = Document::new_markdown_default_curated(&text);
        let source = document.get_source();
        let fillers: Vec<Edit> = (0..30)
            .flat_map(|seed| edits_of(&text, 25, seed))
            .filter(|edit| edit.kind == Kind::Filler)
            .collect();
        let mut places = [0; 3];

        for filler in &fillers {
            let old = filler.span.get_content_string(source);
            let new: String = filler.replacement.iter().collect();

            if old == "." {
                assert!(new.starts_with(", ") && new.ends_with('.'), "{new}");
                places[2] += 1;
            } else if ["is", "was"].contains(&old.as_str()) {
                assert!(new.starts_with(&format!("{old} ")), "{new}");
                // "what is needed" asks for no filler.
                let before: String = source[filler.span.start - 5..filler.span.start]
                    .iter()
                    .collect();
                assert_ne!(before, "what ");
                places[1] += 1;
            } else {
                assert!(new.ends_with(&format!(", {}", old.to_lowercase())), "{new}");
                places[0] += 1;
            }
        }

        assert!(places.iter().all(|count| *count > 0), "{places:?}");
    }

    #[test]
    fn the_word_i_keeps_its_capital_after_a_filler() {
        let text = "I wanted a simple report before the meeting on that day. ".repeat(20);
        let openings: Vec<String> = (0..30)
            .flat_map(|seed| edits_of(&text, 25, seed))
            .filter(|edit| edit.kind == Kind::Filler && edit.span.len() == 1)
            .map(|edit| edit.replacement.iter().collect())
            .filter(|new: &String| new != ".")
            .collect();

        assert!(
            openings.iter().any(|new| new.ends_with(", I")),
            "{openings:?}"
        );
        assert!(
            openings
                .iter()
                .all(|new| new.ends_with(", I") || new.ends_with('.')),
            "{openings:?}"
        );
    }

    #[test]
    fn taken_places_are_left_alone() {
        let text = text();
        let document = Document::new_markdown_default_curated(&text);
        let everything = Span::new(0, document.get_source().len());
        let options = Unhaper {
            percent: 50,
            seed: 3,
        };

        assert!(edits(&document, &[everything], &options).is_empty());

        let half = Span::new(0, document.get_source().len() / 2);
        let rest = edits(&document, &[half], &options);
        assert!(!rest.is_empty());
        assert!(rest.iter().all(|edit| edit.span.start >= half.end));
    }

    #[test]
    fn keeps_out_of_the_reach_of_a_fix() {
        let text = text();
        let document = Document::new_markdown_default_curated(&text);
        let words: Vec<Span<char>> = document
            .get_tokens()
            .iter()
            .filter(|token| token.kind.is_word())
            .map(|token| token.span)
            .collect();
        // Every tenth word is changed, and so is the start of a word, where a fix inserts.
        let mut taken: Vec<Span<char>> = words.iter().step_by(10).copied().collect();
        taken.extend(
            words
                .iter()
                .skip(5)
                .step_by(10)
                .map(|word| Span::new(word.start, word.start)),
        );
        let reached = reached_tokens(&document, &taken);

        for seed in 0..20 {
            let options = Unhaper { percent: 50, seed };
            let found = edits(&document, &taken, &options);
            assert!(!found.is_empty());

            // Each edit is the span of one token.
            for edit in found {
                let at = document
                    .get_tokens()
                    .iter()
                    .position(|token| token.span == edit.span)
                    .unwrap();
                assert!(!reached[at], "{edit:?}");
            }
        }
    }

    #[test]
    fn edits_do_not_overlap() {
        let text = text();
        let edits = edits_of(&text, 50, 5);
        assert!(
            edits
                .windows(2)
                .all(|pair| pair[0].span.end <= pair[1].span.start)
        );
    }
}
