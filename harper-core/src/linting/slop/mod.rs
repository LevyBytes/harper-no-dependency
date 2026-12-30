//! Rules for the habits of text that a language model wrote and nobody edited: stock words, filler,
//! announcements and a few sentence shapes. One of them alone proves nothing about a text, so every
//! rule here is off until a user turns it on.

mod contrast;
mod dashes;
mod phrase_flagger;
mod restatement;
mod self_answered_question;
mod trailing_analysis;

use std::sync::LazyLock;

use super::LintGroup;
use crate::Dialect;
use contrast::SlopContrast;
use dashes::SlopDashes;
use phrase_flagger::{AllPhrases, Entry, PhraseFlagger};
use restatement::SlopRestatement;
use self_answered_question::SlopSelfAnsweredQuestion;
use trailing_analysis::SlopTrailingAnalysis;

/// The names of the rules of this module. All of them are off by default.
pub const RULES: &[&str] = &[
    "SlopContrast",
    "SlopDashes",
    "SlopFiction",
    "SlopFillerPhrases",
    "SlopIntensifiers",
    "SlopJargon",
    "SlopOpeners",
    "SlopPuffery",
    "SlopRestatement",
    "SlopSelfAnsweredQuestion",
    "SlopSignposts",
    "SlopTrailingAnalysis",
    "SlopVagueAttribution",
    "SlopWords",
];

const WORDS: &[Entry] = &[
    ("beacon", &[]),
    ("bolster", &[]),
    ("bolstered", &[]),
    ("bolstering", &[]),
    ("bolsters", &[]),
    ("commendable", &[]),
    ("cutting-edge", &[]),
    ("delve", &[]),
    ("delved", &[]),
    ("delves", &[]),
    ("delving", &[]),
    ("elevate", &[]),
    ("elevated", &[]),
    ("elevates", &[]),
    ("elevating", &[]),
    ("embark", &[]),
    ("embarked", &[]),
    ("embarking", &[]),
    ("embarks", &[]),
    ("empower", &[]),
    ("empowered", &[]),
    ("empowering", &[]),
    ("empowers", &[]),
    ("ever-changing", &[]),
    ("ever-evolving", &[]),
    ("facilitate", &["help"]),
    ("facilitated", &["helped"]),
    ("facilitates", &["helps"]),
    ("facilitating", &["helping"]),
    ("foster", &[]),
    ("fostered", &[]),
    ("fostering", &[]),
    ("fosters", &[]),
    ("garner", &["get"]),
    ("garnered", &["got"]),
    ("garnering", &["getting"]),
    ("garners", &["gets"]),
    ("groundbreaking", &[]),
    ("harnessed", &["used"]),
    ("harnessing", &["using"]),
    ("intricacies", &[]),
    ("intricate", &[]),
    ("leverage", &[]),
    ("leveraged", &[]),
    ("leverages", &[]),
    ("leveraging", &[]),
    ("meticulous", &[]),
    ("meticulously", &[]),
    ("multifaceted", &[]),
    ("paradigm", &[]),
    ("paramount", &[]),
    ("pivotal", &[]),
    ("realm", &[]),
    ("robust", &[]),
    ("seamless", &[]),
    ("seamlessly", &[]),
    ("showcase", &["show"]),
    ("showcased", &["showed"]),
    ("showcases", &["shows"]),
    ("showcasing", &["showing"]),
    ("streamline", &[]),
    ("streamlined", &[]),
    ("streamlines", &[]),
    ("streamlining", &[]),
    ("supercharge", &[]),
    ("supercharged", &[]),
    ("supercharges", &[]),
    ("supercharging", &[]),
    ("synergies", &[]),
    ("synergy", &[]),
    ("tapestry", &[]),
    ("transformative", &[]),
    ("underscore", &[]),
    ("underscored", &[]),
    ("underscores", &[]),
    ("underscoring", &[]),
    ("unleash", &[]),
    ("unleashed", &[]),
    ("unleashes", &[]),
    ("unleashing", &[]),
    ("utilise", &["use"]),
    ("utilised", &["used"]),
    ("utilises", &["uses"]),
    ("utilising", &["using"]),
    ("utilize", &["use"]),
    ("utilized", &["used"]),
    ("utilizes", &["uses"]),
    ("utilizing", &["using"]),
    ("vibrant", &[]),
];

const INTENSIFIERS: &[Entry] = &[
    ("actually", &[]),
    ("arguably", &[]),
    ("basically", &[]),
    ("crucially", &[]),
    ("deeply", &[]),
    ("essentially", &[]),
    ("fundamentally", &[]),
    ("genuinely", &[]),
    ("honestly", &[]),
    ("importantly", &[]),
    ("inevitably", &[]),
    ("inherently", &[]),
    ("interestingly", &[]),
    ("just", &[]),
    ("literally", &[]),
    ("notably", &[]),
    ("really", &[]),
    ("remarkably", &[]),
    ("simply", &[]),
    ("truly", &[]),
    ("undoubtedly", &[]),
];

const FILLER_PHRASES: &[Entry] = &[
    ("as a matter of fact", &[]),
    ("at its core", &[]),
    ("at the end of the day", &[]),
    ("at this point in time", &["now"]),
    ("due to the fact that", &["because"]),
    ("going forward", &[]),
    ("in a world where", &[]),
    ("in order to", &["to"]),
    ("in terms of", &[]),
    ("in the age of", &[]),
    ("in the world of", &[]),
    ("in today's digital age", &[]),
    ("in today's fast-paced world", &[]),
    ("in today's world", &[]),
    ("it bears mentioning that", &[]),
    ("it goes without saying", &[]),
    ("it is important to note that", &[]),
    ("it is worth noting that", &[]),
    ("it should be noted that", &[]),
    ("it's important to note that", &[]),
    ("it's worth noting", &[]),
    ("it's worth noting that", &[]),
    ("moving forward", &[]),
    ("needless to say", &[]),
    ("the fact of the matter is", &[]),
    ("the reality is", &[]),
    ("the truth is", &[]),
    ("when it comes to", &[]),
    ("with regard to", &["about"]),
];

/// "just" is also an adjective, as in "a just society", so it is flagged and not offered for
/// removal.
const INTENSIFIERS_THAT_STAY: &[&str] = &["just"];

/// Filler phrases that carry what comes after them, as "in a world where" carries a clause. The
/// sentence does not work without them, so they are flagged and not offered for removal.
const FILLERS_THAT_STAY: &[&str] = &[
    "in a world where",
    "in terms of",
    "in the age of",
    "in the world of",
    "it goes without saying",
    "it's worth noting",
    "when it comes to",
];

const OPENERS: &[Entry] = &[
    ("and that's okay", &[]),
    ("buckle up", &[]),
    ("can we talk about", &[]),
    ("here's the deal", &[]),
    ("here's the kicker", &[]),
    ("here's the thing", &[]),
    ("here's what i mean", &[]),
    ("here's what most people miss", &[]),
    ("here's what nobody tells you", &[]),
    ("here's where it gets interesting", &[]),
    ("here's why that matters", &[]),
    ("i'll be honest", &[]),
    ("imagine a world where", &[]),
    ("in this article", &[]),
    ("let me be clear", &[]),
    ("let me walk you through", &[]),
    ("let that sink in", &[]),
    ("let's be clear", &[]),
    ("let's be honest", &[]),
    ("let's break it down", &[]),
    ("let's break this down", &[]),
    ("let's dive in", &[]),
    ("let's dive into", &[]),
    ("let's explore", &[]),
    ("let's take a closer look", &[]),
    ("let's unpack", &[]),
    ("make no mistake", &[]),
    ("plot twist", &[]),
    ("spoiler alert", &[]),
    ("the part everyone misses", &[]),
    ("the part most people skip", &[]),
    ("the uncomfortable truth is", &[]),
    ("think about it", &[]),
    ("think of it as", &[]),
    ("what if i told you", &[]),
    ("what most people get wrong", &[]),
    ("you already know this", &[]),
];

const PUFFERY: &[Entry] = &[
    ("a beacon of", &[]),
    ("a pivotal moment", &[]),
    ("a symphony of", &[]),
    ("a testament to", &[]),
    ("define the next era", &[]),
    ("ever-evolving landscape", &[]),
    ("functions as a", &["is a"]),
    ("functions as an", &["is an"]),
    ("game changer", &[]),
    ("game-changer", &[]),
    ("nothing short of", &[]),
    ("paradigm shift", &[]),
    ("plays a crucial role", &[]),
    ("plays a pivotal role", &[]),
    ("plays a vital role", &[]),
    ("rich tapestry", &[]),
    ("serves as a", &["is a"]),
    ("serves as an", &["is an"]),
    ("solidifies its position", &[]),
    ("solidifying its position", &[]),
    ("stands as a", &["is a"]),
    ("stands as an", &["is an"]),
    ("the consequences are real", &[]),
    ("the implications are significant", &[]),
    ("the reasons are structural", &[]),
    ("the stakes are high", &[]),
    ("this changes everything", &[]),
    ("underscores its significance", &[]),
    ("underscores the importance", &[]),
    ("will fundamentally reshape", &[]),
];

const JARGON: &[Entry] = &[
    ("circle back", &["return"]),
    ("circled back", &["returned"]),
    ("circling back", &["returning"]),
    ("deep dive", &["analysis"]),
    ("double down", &["commit"]),
    ("double down on", &["commit to"]),
    ("doubled down", &["committed"]),
    ("doubled down on", &["committed to"]),
    ("doubling down", &["committing"]),
    ("doubling down on", &["committing to"]),
    ("lean into", &["accept", "embrace"]),
    ("leaning into", &["accepting", "embracing"]),
    ("move the needle", &["make a difference"]),
    ("on the same page", &["agreed"]),
    ("pain points", &["problems"]),
    ("take a step back", &["reconsider"]),
    ("take a step back from", &["reconsider"]),
    ("thought leader", &[]),
    ("thought leaders", &[]),
    ("thought leadership", &[]),
    ("touch base", &["talk"]),
    ("value add", &[]),
];

const VAGUE_ATTRIBUTION: &[Entry] = &[
    ("critics argue", &[]),
    ("experts agree", &[]),
    ("experts argue", &[]),
    ("experts believe", &[]),
    ("experts say", &[]),
    ("industry reports suggest", &[]),
    ("it is believed that", &[]),
    ("it is often said", &[]),
    ("it is widely believed", &[]),
    ("many argue", &[]),
    ("many believe", &[]),
    ("observers note", &[]),
    ("one might argue", &[]),
    ("research shows", &[]),
    ("research suggests", &[]),
    ("some argue", &[]),
    ("studies show", &[]),
    ("studies suggest", &[]),
    ("widely regarded as", &[]),
];

const SIGNPOSTS: &[Entry] = &[
    ("all in all", &[]),
    ("challenges and future prospects", &[]),
    ("despite its challenges", &[]),
    ("despite these challenges", &[]),
    ("in a nutshell", &[]),
    ("in closing", &[]),
    ("in conclusion", &[]),
    ("in essence", &[]),
    ("in summary", &[]),
    ("to sum up", &[]),
    ("to summarise", &[]),
    ("to summarize", &[]),
];

const FICTION: &[Entry] = &[
    ("a breath he didn't know he was holding", &[]),
    ("a breath she didn't know she was holding", &[]),
    ("a mix of excitement and", &[]),
    ("barely above a whisper", &[]),
    ("ethereal glow", &[]),
    ("eyes glinted", &[]),
    ("heart pounded in her chest", &[]),
    ("heart pounded in his chest", &[]),
    ("heart pounding in her chest", &[]),
    ("heart pounding in his chest", &[]),
    ("palpable tension", &[]),
    ("sent shivers down", &[]),
    ("shiver down her spine", &[]),
    ("shiver down his spine", &[]),
    ("shivers down her spine", &[]),
    ("shivers down his spine", &[]),
    ("the tension was palpable", &[]),
];

/// A rule for phrases: its name, its phrases, its message, its description, whether a phrase can be
/// offered for removal, and whether it counts only at the start of a clause.
type PhraseRule = (
    &'static str,
    &'static [Entry],
    &'static str,
    &'static str,
    Option<&'static [&'static str]>,
    bool,
);

pub fn lint_group(dialect: Dialect) -> LintGroup {
    let mut group = LintGroup::empty();

    const PHRASE_RULES: [PhraseRule; 9] = [
        (
            "SlopWords",
            WORDS,
            "`{}` is a stock word of machine-written text. A plainer word usually says more.",
            "Flags words that language models overuse, such as `delve`, `tapestry` and `utilize`.",
            None,
            false,
        ),
        (
            "SlopIntensifiers",
            INTENSIFIERS,
            "`{}` often adds nothing here. Keep it only if it carries emphasis, doubt or contrast.",
            "Flags adverbs that are often empty, such as `really`, `truly` and `fundamentally`.",
            Some(INTENSIFIERS_THAT_STAY),
            false,
        ),
        (
            "SlopFillerPhrases",
            FILLER_PHRASES,
            "`{}` delays the point. The sentence usually works without it.",
            "Flags filler phrases, such as `it's worth noting that` and `at the end of the day`.",
            Some(FILLERS_THAT_STAY),
            false,
        ),
        (
            "SlopOpeners",
            OPENERS,
            "`{}` announces a point instead of making it. State the point.",
            "Flags phrases that announce what comes next, such as `here's the thing` and `let's dive in`.",
            None,
            true,
        ),
        (
            "SlopPuffery",
            PUFFERY,
            "`{}` claims importance without showing it. State the fact and let the reader judge.",
            "Flags phrases that inflate importance, such as `stands as a testament` and `plays a vital role`.",
            None,
            false,
        ),
        (
            "SlopJargon",
            JARGON,
            "`{}` is business jargon. Plain words are clearer.",
            "Flags business jargon, such as `deep dive` and `circle back`.",
            None,
            false,
        ),
        (
            "SlopVagueAttribution",
            VAGUE_ATTRIBUTION,
            "`{}` names no source. Name who said it, or drop the claim.",
            "Flags claims with an unnamed source, such as `experts agree` and `studies show`.",
            None,
            false,
        ),
        (
            "SlopSignposts",
            SIGNPOSTS,
            "`{}` announces a summary. End on the last concrete point.",
            "Flags phrases that announce a conclusion, such as `in conclusion` and `to sum up`.",
            None,
            true,
        ),
        (
            "SlopFiction",
            FICTION,
            "`{}` is a stock phrase of machine-written stories.",
            "Flags stock phrases of machine-written fiction, such as `barely above a whisper`.",
            None,
            false,
        ),
    ];

    static ALL: LazyLock<AllPhrases> = LazyLock::new(|| {
        AllPhrases::new(
            &PHRASE_RULES
                .map(|(_, entries, _, _, removable, at_start)| (entries, removable, at_start)),
        )
    });

    for (name, entries, message, description, removable, at_start) in PHRASE_RULES {
        group.add_chunk_expr_linter(
            name,
            PhraseFlagger::new(
                entries,
                message,
                description,
                removable,
                at_start,
                &ALL,
                dialect,
            ),
        );
    }

    group.add("SlopContrast", SlopContrast);
    group.add("SlopDashes", SlopDashes);
    group.add("SlopRestatement", SlopRestatement);
    group.add("SlopSelfAnsweredQuestion", SlopSelfAnsweredQuestion);
    group.add("SlopTrailingAnalysis", SlopTrailingAnalysis);

    group.set_all_rules_to(Some(true));

    group
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::RULES;
    use crate::linting::tests::{assert_lint_count, assert_no_lints, assert_suggestion_result};
    use crate::linting::{LintGroup, Linter};
    use crate::spell::FstDictionary;
    use crate::{Dialect, Document};

    fn lint_group() -> LintGroup {
        super::lint_group(Dialect::American)
    }

    #[test]
    fn fits_the_article_to_the_dialect() {
        let text = "It is an inherently herbal remedy.";
        assert_suggestion_result(text, lint_group(), "It is an herbal remedy.");
        assert_suggestion_result(
            text,
            super::lint_group(Dialect::British),
            "It is a herbal remedy.",
        );
    }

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

        let document = Document::new_plain_english_curated(
            "Let's delve into it. It's worth noting that experts agree.",
        );
        let lints = group.organized_lints(&document);
        assert!(lints.keys().all(|rule| !RULES.contains(&rule.as_str())));
    }

    #[test]
    fn replaces_words() {
        assert_suggestion_result(
            "We Utilize the cache, and it facilitates reuse.",
            lint_group(),
            "We Use the cache, and it helps reuse.",
        );
    }

    #[test]
    fn flags_words_without_replacement() {
        assert_lint_count("We delve into a tapestry.", lint_group(), 2);
    }

    #[test]
    fn removes_filler_inside_a_clause() {
        assert_suggestion_result(
            "The cache is really fast and it is truly small.",
            lint_group(),
            "The cache is fast and it is small.",
        );
    }

    #[test]
    fn replaces_filler() {
        assert_suggestion_result(
            "We cache it in order to save time.",
            lint_group(),
            "We cache it to save time.",
        );
    }

    #[test]
    fn flags_filler_at_the_start_without_removal() {
        let document = Document::new_plain_english_curated("Honestly, it works.");
        let lints = lint_group().lint(&document);
        assert_eq!(lints.len(), 1);
        assert!(lints[0].suggestions.is_empty());
    }

    #[test]
    fn matches_curly_apostrophes_capitals_and_line_breaks() {
        for text in [
            "Here\u{2019}s the thing about caches.",
            "HERE'S THE THING about caches.",
            "Here's the\n    thing about caches.",
        ] {
            assert_lint_count(text, lint_group(), 1);
        }
    }

    #[test]
    fn replaces_puffery_and_jargon() {
        assert_suggestion_result(
            "The app serves as a hub. We will circle back.",
            lint_group(),
            "The app is a hub. We will return.",
        );
    }

    #[test]
    fn keeps_the_article_right() {
        for (text, fixed) in [
            (
                "The report contains a deep dive.",
                "The report contains an analysis.",
            ),
            (
                "A deep dive is in the report.",
                "An analysis is in the report.",
            ),
            (
                "The Report Contains A Deep Dive.",
                "The Report Contains An Analysis.",
            ),
            (
                "The report contains the deep dive.",
                "The report contains the analysis.",
            ),
            ("It is an inherently big risk.", "It is a big risk."),
            ("It is a really old house.", "It is an old house."),
            ("It is a really big house.", "It is a big house."),
        ] {
            assert_suggestion_result(text, lint_group(), fixed);
        }
    }

    #[test]
    fn the_article_keeps_title_case() {
        for (text, fixed) in [
            ("It Is A Really Old House.", "It Is An Old House."),
            ("IT IS A REALLY OLD HOUSE.", "IT IS AN OLD HOUSE."),
            ("An inherently big risk is here.", "A big risk is here."),
            ("It is a really old house.", "It is an old house."),
        ] {
            assert_suggestion_result(text, lint_group(), fixed);
        }
    }

    #[test]
    fn a_phrase_in_capitals_gives_one_word_one_capital() {
        assert_suggestion_result(
            "We Did The Deep Dive Today.",
            lint_group(),
            "We Did The Analysis Today.",
        );
    }

    #[test]
    fn takes_the_preposition_with_the_phrase() {
        for (text, fixed) in [
            ("We double down on testing.", "We commit to testing."),
            ("We doubled down on testing.", "We committed to testing."),
            (
                "We are doubling down on testing.",
                "We are committing to testing.",
            ),
            ("We double down.", "We commit."),
            (
                "We take a step back from the problem.",
                "We reconsider the problem.",
            ),
            ("We take a step back.", "We reconsider."),
        ] {
            assert_suggestion_result(text, lint_group(), fixed);
        }
    }

    #[test]
    fn keeps_filler_that_carries_the_sentence() {
        for phrase in super::FILLERS_THAT_STAY {
            assert!(
                super::FILLER_PHRASES
                    .iter()
                    .any(|(filler, _)| filler == phrase),
                "{phrase}"
            );
        }

        for text in [
            "We live in a world where bugs exist.",
            "We work in the world of software.",
            "It is fast in terms of speed.",
        ] {
            let document = Document::new_plain_english_curated(text);
            let lints = lint_group().lint(&document);
            assert_eq!(lints.len(), 1, "{text}");
            assert!(lints[0].suggestions.is_empty(), "{text}");
        }
    }

    #[test]
    fn two_removals_in_a_row_keep_the_article() {
        let once = fixed("It is a really deeply old house.");
        assert_eq!(once, "It is a really old house.");
        assert_eq!(fixed(&once), "It is an old house.");
    }

    /// The text with the first suggestion of every lint, as `harper-cli lint --fix` applies
    /// them.
    fn fixed(text: &str) -> String {
        let document = Document::new_plain_english_curated(text);
        let mut fixed: Vec<char> = text.chars().collect();
        for lint in lint_group().lint(&document).iter().rev() {
            if let Some(suggestion) = lint.suggestions.first() {
                suggestion.apply(lint.span, &mut fixed);
            }
        }
        fixed.iter().collect()
    }

    #[test]
    fn keeps_just() {
        for text in [
            "A just society protects everyone.",
            "The ruling is just and fair.",
        ] {
            let document = Document::new_plain_english_curated(text);
            let lints = lint_group().lint(&document);
            assert_eq!(lints.len(), 1, "{text}");
            assert!(lints[0].suggestions.is_empty(), "{text}");
        }
    }

    #[test]
    fn a_removal_before_a_replacement_keeps_the_article() {
        // "deep dive" is replaced, so "really" stays until that is done.
        let once = fixed("That was a really deep dive.");
        assert_eq!(once, "That was a really analysis.");
        assert_eq!(fixed(&once), "That was an analysis.");
        assert_eq!(fixed("That was a deep dive."), "That was an analysis.");
        // A phrase that is flagged and stays as it is does not hold the removal back.
        assert_eq!(
            fixed("It is a really seamless old house."),
            "It is a seamless old house."
        );
    }

    #[test]
    fn removes_the_first_when_the_second_stays() {
        // "deeply" ends the clause and "just" has no removal, so each stays.
        assert_eq!(fixed("It matters really deeply."), "It matters deeply.");
        assert_eq!(fixed("It is really just old."), "It is just old.");
        // Of three in a row, the first and the last go.
        assert_eq!(
            fixed("It is a really deeply truly old house."),
            "It is a deeply old house."
        );
    }

    #[test]
    fn removes_filler_after_a_comma() {
        assert_suggestion_result(
            "It is nothing special, simply an everyday thing.",
            lint_group(),
            "It is nothing special, an everyday thing.",
        );
    }

    #[test]
    fn keeps_filler_that_starts_a_sentence_after_another() {
        for text in [
            "Ready. It is worth noting that caching helps.",
            "Ready. Really big caches help.",
        ] {
            let document = Document::new_plain_english_curated(text);
            let lints = lint_group().lint(&document);
            assert!(
                lints.iter().all(|lint| lint.suggestions.is_empty()),
                "{text}: {lints:?}"
            );
        }
    }

    #[test]
    fn flags_each_phrase_kind() {
        for text in [
            "Experts agree on this.",
            "In conclusion, it works.",
            "Her voice was barely above a whisper.",
            "The launch plays a vital role.",
            "Let's dive in.",
        ] {
            assert_lint_count(text, lint_group(), 1);
        }
    }

    #[test]
    fn openers_and_signposts_count_at_the_start_of_a_clause() {
        for text in [
            "It is hard to think about it because the code is long.",
            "The plot twist was a surprise.",
            "ICER was counted to summarize the cost of two regimens.",
        ] {
            assert_no_lints(text, lint_group());
        }
        for text in [
            "Think about it: the code is long.",
            "Well, here's the thing about caches.",
            "To summarize, the cost is low.",
        ] {
            assert_lint_count(text, lint_group(), 1);
        }
    }

    #[test]
    fn allows_plain_text() {
        for text in [
            "The team shipped the cache on Tuesday.",
            "It cut the review time from 30 minutes to 8.",
            "A justice of the peace signed it.",
            "The test harness runs each case.",
        ] {
            assert_no_lints(text, lint_group());
        }
    }
}
