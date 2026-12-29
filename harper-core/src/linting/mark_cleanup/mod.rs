//! Rules for marks that a tool left in a text and a reader does not see: invisible characters,
//! spaces that are not the ordinary one, letters of another script that look like Latin ones, and
//! leftovers of a chatbot, and a mark in the choice of words. Each fix but that of the last rule
//! leaves the words as they are.
//! Every rule here is off until a user turns it on.

mod characters;
mod lookalike_letters;
mod residue;
mod word_choice;

use super::LintGroup;
use characters::{MarkInvisibleCharacters, MarkOddSpaces};
use lookalike_letters::MarkLookalikeLetters;
use residue::MarkChatbotResidue;
use word_choice::MarkWordChoice;
pub use word_choice::{WordReach, reached_tokens, word_reach};

/// The names of the rules of this module. All of them are off by default.
pub const RULES: &[&str] = &[
    "MarkChatbotResidue",
    "MarkInvisibleCharacters",
    "MarkLookalikeLetters",
    "MarkOddSpaces",
    "MarkWordChoice",
];

pub fn lint_group() -> LintGroup {
    let mut group = LintGroup::empty();

    group.add("MarkChatbotResidue", MarkChatbotResidue);
    group.add("MarkInvisibleCharacters", MarkInvisibleCharacters);
    group.add("MarkLookalikeLetters", MarkLookalikeLetters);
    group.add("MarkOddSpaces", MarkOddSpaces);
    group.add("MarkWordChoice", MarkWordChoice);

    group.set_all_rules_to(Some(true));

    group
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{RULES, lint_group};
    use crate::linting::LintGroup;
    use crate::spell::FstDictionary;
    use crate::{Dialect, Document};

    #[test]
    fn rules_are_listed() {
        let group = lint_group();
        let names: BTreeSet<&str> = group.iter_keys().collect();
        assert_eq!(names, RULES.iter().copied().collect());
    }

    #[test]
    fn off_by_default() {
        let mut group = LintGroup::new_curated(FstDictionary::curated(), Dialect::American);
        for rule in RULES {
            assert!(!group.config.is_rule_enabled(rule), "{rule}");
        }

        let document =
            Document::new_plain_english_curated("A zero\u{200B}width space and a\u{202F}space.");
        let lints = group.organized_lints(&document);
        assert!(lints.keys().all(|rule| !RULES.contains(&rule.as_str())));
    }
}
