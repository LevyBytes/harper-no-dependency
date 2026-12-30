use std::borrow::Borrow;

use harper_collections::InlineVec;

use crate::{CharString, char_string::CHAR_STRING_INLINE_SIZE};

/// Apply the casing of `template` to `target`.
///
/// If `template` is shorter than `target`, the casing of the last character of `template` will be reused for
/// the rest of the string.
///
/// If `template` is empty, all characters will be lowercased.
///
/// If both hold several words, each word of `target` takes the casing of the word of `template` at
/// the same place, so that "Looks Forwards To" gives "Looks Forward To".
#[must_use]
pub fn copy_casing(
    template: impl IntoIterator<Item = impl Borrow<char>>,
    target: impl IntoIterator<Item = impl Borrow<char>>,
) -> CharString {
    let template: Vec<char> = template.into_iter().map(|c| *c.borrow()).collect();
    let target: Vec<char> = target.into_iter().map(|c| *c.borrow()).collect();

    let template_words: Vec<&[char]> = words(&template).collect();

    if template_words.len() < 2 {
        return copy_casing_by_letter(&template, &target);
    }

    let same_word = |a: &[char], b: &[char]| {
        a.iter()
            .flat_map(|c| c.to_lowercase())
            .eq(b.iter().flat_map(|c| c.to_lowercase()))
    };

    let target_words: Vec<&[char]> = words(&target).collect();
    if target_words.len() < 2 {
        // One word in place of a phrase that has that word, as "a Ransomware" has "ransomware",
        // takes the casing of that word.
        let kept = target_words
            .first()
            .and_then(|word| template_words.iter().find(|other| same_word(other, word)));
        let Some(kept) = kept else {
            return copy_casing_by_letter(&template, &target);
        };
        // A capital that starts the phrase stays at the start.
        let starts_upper = template.iter().get_casing().next() == Some(Case::Upper);
        let mut is_first = true;
        return copy_casing_by_letter(kept, &target)
            .into_iter()
            .flat_map(|c| {
                let case = (is_first && starts_upper && c.is_alphabetic()).then_some(Case::Upper);
                is_first &= !c.is_alphabetic();
                case.map_or_else(
                    || [c].into_iter().collect::<Vec<_>>(),
                    |case| case.apply_to(c).collect(),
                )
            })
            .collect();
    }

    // A template without a cased letter, such as one in Chinese, asks for no capitals.
    let is_all_caps = template.iter().get_casing().next().is_some()
        && template.iter().get_casing().all(|case| case == Case::Upper);
    let is_title = template_words
        .iter()
        .all(|word| word.iter().get_casing().next() == Some(Case::Upper));
    // The words that both phrases end with.
    let shared_end = template_words
        .iter()
        .rev()
        .zip(target_words.iter().rev())
        .take_while(|(a, b)| same_word(a, b))
        .count();
    let target_words = target_words.len();
    // A word written in capitals, such as "BACKOUT", passes them on to the words that replace it.
    let is_shouted = |word: &&[char]| {
        word.iter().get_casing().count() > 1
            && word.iter().get_casing().all(|case| case == Case::Upper)
    };
    let ends_shouted = template_words
        .len()
        .checked_sub(shared_end + 1)
        .and_then(|i| template_words.get(i))
        .is_some_and(is_shouted);

    // A word in capitals with a hyphen after its first letter, such as "E-MAIL", passes its
    // capitals on like any other word in capitals.
    let starts_shouted = template_words.len() > 1
        && template_words[0].len() == 1
        && template_words[0][0].is_uppercase()
        && is_shouted(&template_words[1])
        && template.iter().skip_while(|c| !c.is_alphabetic()).nth(1) == Some(&'-');

    let mut out = CharString::new();
    let mut word = 0;

    for piece in target.split_inclusive(|c| is_word_break(*c)) {
        // The first word takes the casing of the first word. After it, a word that both phrases
        // end with takes the casing of its counterpart, and a word before those takes the casing
        // of the word at the same place from the start. A word that is left over is lowercase
        // unless every word of the template has a capital.
        let template_word = if word == 0 {
            template_words.first()
        } else if word + shared_end >= target_words {
            (template_words.len() + word)
                .checked_sub(target_words)
                // The capital of the first word belongs to the start, not to the word.
                .filter(|i| *i > 0 || is_title || is_shouted(&template_words[0]))
                .and_then(|i| template_words.get(i))
        } else if word + shared_end < template_words.len() {
            template_words.get(word)
        } else {
            None
        };
        // The case of the first letter, which can come after a mark, as in "(a) whole lot".
        let first_letter = piece.iter().position(|c| c.is_alphabetic());
        let first_case = |first: Option<Case>| {
            piece.iter().enumerate().flat_map(move |(i, c)| {
                let case = if Some(i) == first_letter { first } else { None };
                case.unwrap_or(Case::Lower).apply_to(*c)
            })
        };

        match template_word {
            _ if is_all_caps => out.extend(piece.iter().flat_map(|c| Case::Upper.apply_to(*c))),
            None if ends_shouted => out.extend(piece.iter().flat_map(|c| Case::Upper.apply_to(*c))),
            None => out.extend(first_case(is_title.then_some(Case::Upper))),
            Some(_) if word == 0 && starts_shouted => {
                out.extend(piece.iter().flat_map(|c| Case::Upper.apply_to(*c)))
            }
            // After a word of one letter, such as "A", the rest of a longer word is lowercase.
            Some(template_word) if template_word.iter().get_casing().count() == 1 => {
                out.extend(first_case(template_word.iter().get_casing().next()))
            }
            Some(template_word) => out.extend(copy_casing_by_letter(template_word, piece)),
        }

        if piece.iter().any(|c| c.is_alphabetic()) {
            word += 1;
        }
    }

    out
}

fn is_word_break(c: char) -> bool {
    c.is_whitespace() || c == '-'
}

/// The words of a phrase that have letters.
fn words(phrase: &[char]) -> impl Iterator<Item = &[char]> {
    phrase
        .split(|c| is_word_break(*c))
        .filter(|word| word.iter().any(|c| c.is_alphabetic()))
}

fn copy_casing_by_letter(template: &[char], target: &[char]) -> CharString {
    target
        .iter()
        .scan(
            (template.iter().get_casing(), Case::Lower),
            |(template, prev_case), c| {
                // Skip non-alphabetic characters in `target` without advancing `template`.
                if c.is_alphabetic()
                    && let Some(template_case) = template.next()
                {
                    *prev_case = template_case;
                };
                Some(prev_case.apply_to(*c))
            },
        )
        .flatten()
        .collect()
}

/// Apply the casing of `template`, a phrase, to `target`, the one word that takes its place.
///
/// A capital letter that starts a later word of `template` is not copied into the middle of `target`:
/// "Jail Break" gives "Jailbreak". If `template` starts with a capital letter, `target` keeps the capital
/// letters it has itself, as in "DevOps".
#[must_use]
pub fn copy_casing_to_one_word(template: &[char], target: &[char]) -> CharString {
    let mut casing = template.get_casing();

    match casing.next() {
        Some(Case::Upper) if casing.all(|case| case == Case::Upper) => copy_casing(['A'], target),
        Some(Case::Upper) => target
            .iter()
            .enumerate()
            .flat_map(|(i, c)| {
                let is_upper = i == 0 || c.is_uppercase();
                if is_upper { Case::Upper } else { Case::Lower }.apply_to(*c)
            })
            .collect(),
        _ => copy_casing(['a'], target),
    }
}

/// Represents the casing of a character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Case {
    Upper,
    Lower,
}

impl Case {
    /// Apply the casing to a provided character.
    ///
    /// This essentially calls [`char::to_uppercase()`] or [`char::to_lowercase()`] depending on
    /// the state of `self`. Similarly to those functions, it returns an iterator of the resulting
    /// character(s).
    pub fn apply_to(&self, char: char) -> impl Iterator<Item = char> + use<> {
        match self {
            Self::Upper => char.to_uppercase().collect::<InlineVec<char, 3>>(),
            Self::Lower => char.to_lowercase().collect::<InlineVec<char, 3>>(),
        }
        .into_iter()
    }
}

impl TryFrom<char> for Case {
    type Error = ();

    /// Try to get the casing from the given character.
    ///
    /// This fails if the character is neither uppercase nor lowercase.
    fn try_from(value: char) -> Result<Self, Self::Error> {
        if value.is_uppercase() {
            Ok(Self::Upper)
        } else if value.is_lowercase() {
            Ok(Self::Lower)
        } else {
            Err(())
        }
    }
}

// TODO: maybe move this functionality to CharStringExt if and when CharStringExt can be
// generalized to work with char iterators.
pub trait CaseIterExt {
    fn get_casing(self) -> impl Iterator<Item = Case>;
    fn get_casing_unfiltered(self) -> InlineVec<Option<Case>, CHAR_STRING_INLINE_SIZE>;
}
impl<I: IntoIterator<Item = T>, T: Borrow<char>> CaseIterExt for I {
    /// Get an iterator of [`Case`] from a collection of characters. Note that this will not
    /// include cases for characters that are neither uppercase nor lowercase.
    fn get_casing(self) -> impl Iterator<Item = Case> {
        self.into_iter()
            .filter_map(|char| (*char.borrow()).try_into().ok())
    }

    /// Get casing for the provided string. Unlike [`Self::get_casing`], the output will always
    /// be the same length as the input string. If a character is neither uppercase nor lowercase,
    /// its corresponding case will be `None`.
    fn get_casing_unfiltered(self) -> InlineVec<Option<Case>, CHAR_STRING_INLINE_SIZE> {
        self.into_iter()
            .map(|c| Case::try_from(*c.borrow()).ok())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::copy_casing;

    #[test]
    fn a_hyphenated_word_in_capitals() {
        for (template, target, expected) in [
            ("E-MAIL address", "email address", "EMAIL address"),
            ("e-mail address", "email address", "email address"),
            ("E-mail address", "email address", "Email address"),
            ("A-Z list", "a to z list", "A to Z list"),
        ] {
            let got: String = copy_casing(template.chars(), target.chars())
                .into_iter()
                .collect();
            assert_eq!(got, expected, "{template}");
        }
    }

    #[test]
    fn phrases_word_by_word() {
        for (template, target, expected) in [
            ("Looks Forwards To", "looks forward to", "Looks Forward To"),
            ("looks forwards to", "looks forward to", "looks forward to"),
            ("Looks forwards to", "looks forward to", "Looks forward to"),
            ("LOOKS FORWARDS TO", "looks forward to", "LOOKS FORWARD TO"),
            ("A Lots", "a lot", "A Lot"),
            ("Alot Of", "a lot of", "A Lot Of"),
            ("Look-A-Like", "look-alike", "Look-Alike"),
            ("a Ransomware", "ransomware", "Ransomware"),
            ("An Infrastructure", "infrastructure", "Infrastructure"),
            ("IN FACT", "actually", "ACTUALLY"),
            ("a lot of", "many", "many"),
            ("Most biggest", "biggest", "Biggest"),
            ("the The", "the", "the"),
            ("I AM", "i am not", "I AM NOT"),
            ("were Gus", "was a Gus", "was a Gus"),
            (
                "a Ransomware",
                "a piece of ransomware",
                "a piece of Ransomware",
            ),
            ("A Couple Of More", "a couple more", "A Couple More"),
            ("\u{4F60} \u{597D}", "hello world", "hello world"),
            ("A lot", "(a) whole lot", "(A) whole lot"),
            ("A Lot", "(a) whole lot", "(A) Whole Lot"),
            // One word on either side keeps the casing by letter.
            ("You're", "you are", "You are"),
            ("Stack Overflow", "stackoverflow", "StackOverflow"),
        ] {
            let result: String = copy_casing(template.chars(), target.chars())
                .iter()
                .collect();
            assert_eq!(result, expected, "{template:?}");
        }
    }
}
