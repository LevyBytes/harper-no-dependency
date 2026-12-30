use harper_brill::UPOS;

use crate::{
    CharStringExt, Dialect, Document, Span, Token, TokenStringExt,
    indefinite_article::{InitialSound, starts_with_vowel},
    linting::{Lint, LintKind, Suggestion},
};

/// A complete nominal phrase, including an optional determiner or possessive.
/// Indices are inclusive. `first` excludes the determiner and opening quote and
/// supplies the pronunciation used when choosing an article.
pub(super) struct ArticlePhrase<'a> {
    pub first: &'a Token,
    pub head: &'a Token,
    pub start: usize,
    pub end: usize,
    pub determined: bool,
}

/// Returns the governor immediately before a space-separated phrase.
/// Punctuation is not treated as an implicit grammatical connection.
pub(super) fn previous<'a>(tokens: &'a [Token], phrase: &ArticlePhrase<'_>) -> Option<&'a Token> {
    let index = phrase.start.checked_sub(2)?;
    tokens
        .get(phrase.start - 1)
        .filter(|t| t.kind.is_whitespace())?;
    tokens.get(index)
}

/// Runs a context-specific check over complete noun phrases. Determiners and
/// gerund complements protect their interiors even when no lint is emitted.
/// The callback owns grammatical-context decisions, not phrase scanning.
pub(super) fn lint_phrases(
    document: &Document,
    dialect: Dialect,
    accepts: impl Fn(&[Token], &ArticlePhrase<'_>, &[char]) -> bool,
) -> Vec<Lint> {
    let source = document.get_source();
    let mut lints = Vec::new();
    for sentence in document.iter_sentences() {
        let start = sentence
            .iter()
            .position(|t| !t.kind.is_whitespace())
            .unwrap_or(0);
        let tokens = &sentence[start..];
        let mut covered_until = 0;
        let mut reader = PhraseReader::new(tokens);
        for (index, token) in tokens.iter().enumerate() {
            if index < covered_until || token.kind.is_whitespace() {
                continue;
            }
            let Some(phrase) = reader.phrase(tokens, index) else {
                continue;
            };
            if phrase.determined
                || is_gerund_complement(tokens, &phrase, source)
                || super::bare_uses::allows_bare(tokens, &phrase, source)
            {
                covered_until = phrase.end + 1;
                continue;
            }
            if !is_head(
                phrase.head,
                source,
                token.kind.is_quote(),
                has_count_sense(tokens, &phrase, source),
                phrase.head.kind.is_upos(UPOS::VERB)
                    && !phrase.head.kind.is_adjective()
                    && is_nominal_fallback(tokens, phrase.start, phrase.end),
            ) || phrase.first.kind.is_quantifier()
                || phrase
                    .first
                    .get_ch(source)
                    .eq_any_ignore_ascii_case_str(&["such", "right"])
                || tokens
                    .get(phrase.end + 2)
                    .is_some_and(|t| t.get_ch(source).eq_any_ignore_ascii_case_str(&["enough"]))
                || (tokens
                    .get(phrase.end + 2)
                    .is_some_and(|t| t.kind.is_preposition())
                    && tokens
                        .get(phrase.end + 4)
                        .is_some_and(|t| t.get_ch(source) == phrase.head.get_ch(source)))
            {
                continue;
            }
            if accepts(tokens, &phrase, source)
                && let Some(lint) = suggest_article(tokens, &phrase, source, dialect)
            {
                covered_until = phrase.end + 1;
                lints.push(lint);
            }
        }
    }
    lints
}

/// Builds a dialect-aware insertion, preserving quotes and source spacing.
/// An initial subject instead needs a replacement to transfer capitalization.
pub(super) fn suggest_article(
    tokens: &[Token],
    phrase: &ArticlePhrase<'_>,
    source: &[char],
    dialect: Dialect,
) -> Option<Lint> {
    let first = phrase.first;
    if phrase.start != 0
        && first
            .get_ch(source)
            .first()
            .is_some_and(|c| c.is_uppercase())
        && !first.kind.is_upos(UPOS::ADJ)
    {
        return None;
    }
    let articles: &[&str] = match starts_with_vowel(first.get_ch(source), dialect)? {
        InitialSound::Vowel => &["an "],
        InitialSound::Consonant => &["a "],
        InitialSound::Either => &["a ", "an "],
    };
    Some(Lint {
        span: if phrase.start == 0 {
            first.span
        } else {
            Span::empty(tokens[phrase.start].span.start)
        },
        lint_kind: LintKind::Grammar,
        suggestions: articles
            .iter()
            .map(|article| {
                if phrase.start == 0 {
                    let mut replacement: Vec<char> = article.chars().collect();
                    replacement[0] = replacement[0].to_ascii_uppercase();
                    let mut word = first.get_ch(source).to_vec();
                    if first.kind.is_lowercase() {
                        word[0] = word[0].to_ascii_lowercase();
                    }
                    replacement.extend(word);
                    Suggestion::ReplaceWith(replacement)
                } else {
                    Suggestion::InsertAfter(article.chars().collect())
                }
            })
            .collect(),
        message: "This singular count noun may need `a` or `an`.".to_owned(),
        priority: 30,
    })
}

/// Checks noun metadata and established count senses without mistaking participles for heads.
fn is_head(
    token: &Token,
    source: &[char],
    quoted: bool,
    count_sense: bool,
    inferred: bool,
) -> bool {
    (token.kind.is_upos(UPOS::NOUN) || ((quoted || inferred) && token.kind.is_noun()))
        && token.kind.is_singular_noun()
        && !token.kind.is_plural_noun()
        && token.kind.is_countable_noun()
        && !token.kind.is_comparative_adjective()
        // Mixed count/mass nouns ("work", "water") also permit bare uses.
        && (count_sense
            || (!token.kind.is_mass_noun()
                && !super::count_senses::allows_mass_reading(token.get_ch(source))))
        && (!token.kind.is_proper_noun() || (quoted && token.get_ch(source).iter().all(|c| c.is_lowercase())))
        && !token.kind.is_possessive_noun()
        // Tagging without an article can misread a predicate participle as
        // a noun ("is likely intended", "has finished").
        && !token.kind.is_verb_past_form()
        && !token.kind.is_verb_past_participle_form()
        && !token.kind.is_verb_progressive_form()
        // Roles and certain idioms permit a bare singular noun: "became
        // president", "is home", "had lunch", "have trouble".
        && !token.get_ch(source).eq_any_ignore_ascii_case_str(&[
            "president", "chair", "chairman", "captain", "king", "queen", "head",
            "chief", "mayor", "director", "manager", "treasurer", "secretary", "owner",
            "home", "breakfast", "lunch", "dinner", "supper", "luncheon", "trouble", "part",
            "judge", "jury", "nephew", "niece", "mother", "father", "brother", "sister",
            "son", "daughter", "cousin",
            // These words have bare or predicate uses that are not
            // reliably distinguished by the dictionary and POS tagger.
            "plenty", "practice", "silence", "property", "alert", "operative", "subject",
            "kind", "permission", "flu", "rest", "courage", "exchange", "mode",
        ])
}

/// The most tokens, spaces included, of a nominal phrase that is read at no cost to the
/// allowance of a `PhraseReader`.
const MAX_PHRASE_TOKENS: usize = 40;

/// How many times its own length a run of tokens may spend on the part of its phrases that is
/// past `MAX_PHRASE_TOKENS`.
const LONG_PHRASE_SHARE: usize = 8;

/// Reads the nominal phrases of one run of tokens in time that grows with its length.
///
/// A phrase of any length is read in full while the allowance lasts. Without an allowance, a
/// long run of nouns would be read again from each of its words. Once it is used up, a phrase of
/// more than `MAX_PHRASE_TOKENS` counts as no phrase, unless it starts with a determiner.
pub(super) struct PhraseReader {
    allowance: usize,
}

impl PhraseReader {
    pub(super) fn new(tokens: &[Token]) -> Self {
        Self {
            allowance: tokens.len() * LONG_PHRASE_SHARE,
        }
    }

    /// Reads the phrase that starts at `start`, as `phrase` does.
    pub(super) fn phrase<'a>(
        &mut self,
        tokens: &'a [Token],
        start: usize,
    ) -> Option<ArticlePhrase<'a>> {
        let mut reached = start;
        let limit = MAX_PHRASE_TOKENS + self.allowance;
        let mut found = scan_phrase(tokens, start, limit, &mut reached);

        // A phrase that starts with a determiner is read to its end whatever the allowance, so
        // that its words are never taken for a phrase of their own that lacks an article. This
        // stays linear: a read stops at the next determiner, so no word is read from two of
        // them.
        let is_cut = found.is_none() && reached - start > limit;
        if is_cut
            && tokens[start..]
                .first()
                .is_some_and(|t| t.kind.is_determiner() || t.kind.is_possessive_nominal())
        {
            found = scan_phrase(tokens, start, usize::MAX, &mut reached);
        }
        let past_the_limit = (reached - start).saturating_sub(MAX_PHRASE_TOKENS);
        self.allowance = self.allowance.saturating_sub(past_the_limit);
        found
    }
}

/// What a read of at most `MAX_PHRASE_TOKENS` found.
pub(super) enum Reading<'a> {
    Phrase(ArticlePhrase<'a>),
    NoPhrase,
    /// The tokens go on as a phrase past the limit, so its head is not known.
    PastTheLimit,
}

/// Reads the phrase that starts at `start` without a `PhraseReader`, which keeps a caller that
/// reads the same tokens many times in linear time.
pub(super) fn read_phrase<'a>(tokens: &'a [Token], start: usize) -> Reading<'a> {
    let mut reached = start;
    match scan_phrase(tokens, start, MAX_PHRASE_TOKENS, &mut reached) {
        Some(phrase) => Reading::Phrase(phrase),
        None if reached.saturating_sub(start) > MAX_PHRASE_TOKENS => Reading::PastTheLimit,
        None => Reading::NoPhrase,
    }
}

/// Reads a complete nominal phrase, preserving determiner and possessive scope
/// across coordinated modifiers, adverbs, and participles. Coordination is only
/// joined before a nominal head, never across a new clause or a noun list.
///
/// A phrase of more than `limit` tokens after its first one counts as no phrase. `reached` is
/// set to the last token that was read, also when no phrase is found.
fn scan_phrase<'a>(
    tokens: &'a [Token],
    start: usize,
    limit: usize,
    reached: &mut usize,
) -> Option<ArticlePhrase<'a>> {
    let mut cursor = start;
    let determined =
        tokens.get(cursor)?.kind.is_determiner() || tokens[cursor].kind.is_possessive_nominal();
    if determined {
        if !tokens.get(cursor + 1)?.kind.is_whitespace() {
            return None;
        }
        cursor += 2;
    }
    if tokens.get(cursor)?.kind.is_quote() {
        cursor += 1;
    }
    let first = tokens.get(cursor)?;
    loop {
        *reached = cursor;
        if cursor - start > limit {
            return None;
        }
        let token = tokens.get(cursor)?;
        if token.kind.is_upos(UPOS::ADV)
            && !tokens.get(cursor + 2).is_some_and(|t| {
                t.kind.is_upos(UPOS::ADJ)
                    || (determined
                        && (t.kind.is_adjective() || t.kind.is_verb_past_participle_form()))
            })
        {
            return None;
        }
        let nominal = token.kind.is_upos(UPOS::NOUN)
            || (token.kind.is_upos(UPOS::PROPN) && token.kind.is_noun())
            || token.kind.is_upos(UPOS::ADJ)
            || token.kind.is_upos(UPOS::ADV)
            || token.kind.is_verb_past_participle_form()
            || (token.kind.is_verb_past_form() && token.kind.is_adjective())
            || token.kind.is_verb_progressive_form()
            || (determined
                && (is_modifier(token) || (token.kind.is_noun() && token.kind.is_verb_lemma())))
            || is_nominal_fallback(tokens, start, cursor);
        if !nominal
            || token.kind.is_determiner()
            || token.kind.is_possessive_noun()
            || token.kind.is_comparative_adjective()
            || (!determined
                && token.kind.is_proper_noun()
                && !token.kind.is_upos(UPOS::ADJ)
                && !is_hyphen_modifier(tokens, cursor))
        {
            return None;
        }
        if (determined
            || cursor
                .checked_sub(1)
                .is_some_and(|i| tokens[i].kind.is_hyphen()))
            && (is_modifier(token)
                || token.kind.is_adjective()
                || is_hyphen_modifier(tokens, cursor))
            && let Some(next) = coordinated_modifier(tokens, cursor)
        {
            cursor = next;
            continue;
        }
        let next = cursor + 2;
        let continues = tokens
            .get(cursor + 1)
            .is_some_and(|t| t.kind.is_whitespace() || t.kind.is_hyphen() || t.kind.is_slash())
            && tokens.get(next).is_some_and(|t| {
                t.kind.is_upos(UPOS::NOUN)
                    || (is_nominal_fallback(tokens, start, next)
                        && !(t.kind.is_preposition()
                            && tokens[cursor + 1].kind.is_whitespace()
                            && !tokens
                                .get(next + 4)
                                .is_some_and(|after| after.kind.is_upos(UPOS::NOUN))))
                    || t.kind.is_upos(UPOS::ADJ)
                    || (t.kind.is_upos(UPOS::PROPN) && (determined || t.kind.is_lowercase()))
                    || (determined
                        && is_modifier(t)
                        && (is_modifier(token)
                            || tokens[cursor + 1].kind.is_hyphen()
                            || cursor
                                .checked_sub(1)
                                .is_some_and(|i| tokens[i].kind.is_hyphen())))
                    || (token.kind.is_upos(UPOS::ADV)
                        && (t.kind.is_adjective()
                            || t.kind.is_verb_past_form()
                            || t.kind.is_verb_past_participle_form()
                            || t.kind.is_verb_progressive_form()))
            });
        // A postnominal adjective describes a completed plural phrase rather
        // than becoming a new singular head ("imperfections characteristic of").
        let postnominal = token.kind.is_plural_noun()
            && tokens.get(next).is_some_and(|t| {
                t.kind.is_adjective()
                    && !t.kind.is_verb()
                    && (t.kind.is_upos(UPOS::ADJ) || !t.kind.is_np_member())
            });
        if !continues || postnominal {
            // Do not truncate a hyphenated modifier at an uncertain token.
            if tokens.get(cursor + 1).is_some_and(|t| t.kind.is_hyphen()) {
                return None;
            }
            return Some(ArticlePhrase {
                first,
                head: token,
                start,
                end: cursor,
                determined,
            });
        }
        cursor = next;
    }
}

/// Identifies attributive modifiers without treating a noun head as a modifier
/// merely because it also has an adjective sense ("a dog, cat").
fn is_modifier(token: &Token) -> bool {
    token.kind.is_upos(UPOS::ADJ)
        || (token.kind.is_adjective() && !token.kind.is_noun())
        || token.kind.is_upos(UPOS::ADV)
        || token.kind.is_verb_past_participle_form()
        || token.kind.is_verb_past_form()
        || token.kind.is_verb_progressive_form()
}

/// Finds a comma- or conjunction-linked modifier, including leading adverbs.
/// A pronoun, determiner, or finite verb ends the shared determiner's scope.
fn coordinated_modifier(tokens: &[Token], cursor: usize) -> Option<usize> {
    let mut next = cursor + 1;
    if tokens.get(next)?.kind.is_comma() {
        next += 1;
    }
    if !tokens.get(next)?.kind.is_whitespace() {
        return None;
    }
    next += 1;
    if tokens.get(next)?.kind.is_upos(UPOS::CCONJ) {
        next += 1;
        if !tokens.get(next)?.kind.is_whitespace() {
            return None;
        }
        next += 1;
    } else if !tokens.get(cursor + 1)?.kind.is_comma() {
        return None;
    }
    let modifier_start = next;
    while tokens.get(next)?.kind.is_upos(UPOS::ADV) {
        if !(tokens.get(next + 1)?.kind.is_whitespace() || tokens.get(next + 1)?.kind.is_hyphen()) {
            return None;
        }
        next += 2;
    }
    (is_modifier(tokens.get(next)?) || is_hyphen_modifier(tokens, next)).then_some(modifier_start)
}

/// A preposition can be part of a hyphenated adjective ("built-in", "on-call")
/// without turning a following noun into a separate prepositional object.
fn is_hyphen_modifier(tokens: &[Token], index: usize) -> bool {
    (tokens[index].kind.is_adjective()
        || tokens[index].kind.is_preposition()
        || tokens[index].kind.is_noun()
        || tokens[index]
            .kind
            .as_word()
            .and_then(|m| m.as_ref())
            .and_then(|m| m.affix)
            .is_some_and(|a| a.is_prefix == Some(true)))
        && (index
            .checked_sub(1)
            .and_then(|i| tokens.get(i))
            .is_some_and(|t| t.kind.is_hyphen())
            || tokens.get(index + 1).is_some_and(|t| t.kind.is_hyphen()))
}

/// Recovers dictionary-backed compound members missed by the POS tagger.
/// Verb-tagged words require a preceding noun in a governed object, not a
/// sentence subject. Base verbs are only recovered at the end of a sentence;
/// this distinguishes "need latency monitor" from "latency affects users".
fn is_nominal_fallback(tokens: &[Token], start: usize, index: usize) -> bool {
    let Some(token) = tokens.get(index) else {
        return false;
    };
    if is_hyphen_modifier(tokens, index)
        || (token.kind.is_upos(UPOS::VERB) && token.kind.is_adjective() && !token.kind.is_verb())
    {
        return true;
    }
    if token
        .kind
        .as_word()
        .and_then(|m| m.as_ref())
        .is_some_and(|m| m.pos_tag.is_none())
    {
        return index > start && (token.kind.is_noun() || token.kind.is_adjective());
    }
    if !token.kind.is_upos(UPOS::VERB)
        || !token.kind.is_noun()
        || !token.kind.is_verb()
        || token.kind.is_preposition()
        || index <= start
    {
        return false;
    }
    let governed = start
        .checked_sub(2)
        .and_then(|i| tokens.get(i))
        .is_some_and(|t| {
            t.kind.is_upos(UPOS::VERB)
                || t.kind.is_upos(UPOS::AUX)
                || t.kind.is_upos(UPOS::ADP)
                || (t.kind.is_preposition() && t.kind.is_upos(UPOS::SCONJ))
        });
    let previous_noun = index
        .checked_sub(2)
        .and_then(|i| tokens.get(i))
        .is_some_and(|t| t.kind.is_singular_noun() && !t.kind.is_plural_noun());
    let terminal = tokens
        .get(index + 1)
        .is_none_or(|t| t.kind.is_sentence_terminator());
    let nominal_modifier = index
        .checked_sub(2)
        .and_then(|i| tokens.get(i))
        .is_some_and(|t| !t.kind.is_verb_progressive_form() && !t.kind.is_mass_noun());
    if previous_noun
        && tokens
            .get(index + 2)
            .is_some_and(|t| t.kind.is_upos(UPOS::AUX))
    {
        return true;
    }
    governed
        && previous_noun
        && ((nominal_modifier && token.kind.is_plural_noun())
            || (tokens
                .get(index + 2)
                .is_some_and(|t| t.kind.is_plural_noun())
                && (token.kind.is_mass_noun() || tokens[index - 2].kind.is_mass_noun()))
            || token.kind.is_verb_progressive_form()
            || ((terminal
                || tokens
                    .get(index + 2)
                    .is_some_and(|t| t.kind.is_upos(UPOS::AUX)))
                && token.kind.is_verb_lemma()))
}

/// Establishes selected count senses from the governor and modifiers, not countability defaults alone.
fn has_count_sense(tokens: &[Token], phrase: &ArticlePhrase<'_>, source: &[char]) -> bool {
    let Some(previous) = phrase.start.checked_sub(2).and_then(|i| tokens.get(i)) else {
        return false;
    };
    let head = phrase.head.get_ch(source);
    let modifier = phrase.first.get_ch(source);
    let governor = previous.get_ch(source);
    if super::count_senses::selected(head, governor, modifier) {
        return true;
    }
    let nominal_predicate = governor
        .eq_any_ignore_ascii_case_str(&["am", "is", "are", "was", "were", "be", "been", "being"])
        && phrase.first.kind.is_upos(UPOS::ADJ);
    // A copular "waste of ..." names an instance, unlike material waste.
    if head.eq_any_ignore_ascii_case_str(&["waste"])
        && governor.eq_any_ignore_ascii_case_str(&[
            "am", "is", "are", "was", "were", "be", "been", "being",
        ])
        && tokens
            .get(phrase.end + 2)
            .is_some_and(|t| t.get_ch(source).eq_any_ignore_ascii_case_str(&["of"]))
    {
        return true;
    }
    if phrase.first.span == phrase.head.span {
        return false;
    }
    // Event-selecting verbs distinguish an individual activity or ceremony
    // from aggregate activity and the provision of a public service.
    if head.eq_any_ignore_ascii_case_str(&["activity", "service"]) {
        return governor.eq_any_ignore_ascii_case_str(&[
            "plan",
            "plans",
            "planned",
            "schedule",
            "schedules",
            "scheduled",
            "organize",
            "organizes",
            "organized",
            "organise",
            "organises",
            "organised",
            "attend",
            "attends",
            "attended",
        ]);
    }
    if head.eq_any_ignore_ascii_case_str(&["room", "place"]) {
        return phrase.first.kind.is_verb_progressive_form()
            || governor.eq_any_ignore_ascii_case_str(&["in", "inside", "within"]);
    }
    if head.eq_any_ignore_ascii_case_str(&["creation"]) {
        return nominal_predicate
            || governor.eq_any_ignore_ascii_case_str(&[
                "buy",
                "buys",
                "bought",
                "display",
                "displays",
                "displayed",
            ]);
    }
    if head.eq_any_ignore_ascii_case_str(&["engagement"]) {
        return governor.eq_any_ignore_ascii_case_str(&["attend", "attends", "attended"])
            || governor.eq_any_ignore_ascii_case_str(&["have", "has", "had"])
                && modifier.eq_any_ignore_ascii_case_str(&[
                    "prior",
                    "previous",
                    "scheduled",
                    "upcoming",
                ]);
    }
    head.eq_any_ignore_ascii_case_str(&["definition"])
        && phrase.first.kind.is_upos(UPOS::ADJ)
        && (nominal_predicate
            || governor.eq_any_ignore_ascii_case_str(&[
                "need", "needs", "needed", "want", "wants", "wanted", "provide", "provides",
                "provided",
            ]))
}

/// Distinguishes gerund complements from nominal compounds using their governor and phrase membership.
fn is_gerund_complement(tokens: &[Token], phrase: &ArticlePhrase<'_>, source: &[char]) -> bool {
    if !phrase.first.kind.is_verb_progressive_form() || phrase.first.span == phrase.head.span {
        return false;
    }
    // "Sewing" has mass/progressive metadata even in the lexical compound
    // "sewing machine"; its head is not an object of the verb "sew".
    if phrase
        .first
        .get_ch(source)
        .eq_any_ignore_ascii_case_str(&["sewing"])
        && phrase
            .head
            .get_ch(source)
            .eq_any_ignore_ascii_case_str(&["machine"])
    {
        return false;
    }
    let Some(previous) = phrase.start.checked_sub(2).and_then(|i| tokens.get(i)) else {
        return false;
    };
    if previous.get_ch(source).eq_any_ignore_ascii_case_str(&[
        "consider",
        "considers",
        "considered",
        "considering",
        "love",
        "loves",
        "loved",
        "loving",
        "like",
        "likes",
        "liked",
        "liking",
        "enjoy",
        "enjoys",
        "enjoyed",
        "enjoying",
        "avoid",
        "avoids",
        "avoided",
        "avoiding",
        "finish",
        "finishes",
        "finished",
        "finishing",
    ]) {
        return true;
    }
    previous.kind.is_preposition()
        && (!phrase.first.kind.is_noun()
            || !phrase.head.kind.is_np_member()
            || (phrase.first.kind.is_mass_noun()
                && !phrase.first.kind.is_np_member()
                && previous.get_ch(source).eq_any_ignore_ascii_case_str(&[
                    "for", "by", "without", "before", "after", "from", "of", "in", "on", "while",
                    "towards", "toward", "at",
                ])))
}
