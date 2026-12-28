//! Methods for extracting nominal phrases from datasets.

use harper_collections::HashSet;

use std::collections::VecDeque;

use crate::UPOS;
use crate::conllu_utils::{Sentence, Token};

/// The words of a sentence as Harper reads them, their parts of speech, and whether each is part of a
/// noun phrase.
pub type FlaggedWords = (Vec<String>, Vec<Option<UPOS>>, Vec<bool>);

pub fn flag_noun_phrases(sent: &Sentence) -> FlaggedWords {
    let flags = flag_tokens(sent);
    let mut flagged = FlaggedWords::default();

    for word in sent.words() {
        flagged.0.push(word.form);
        flagged.1.push(word.upos);
        flagged.2.push(flags[word.parts].contains(&true));
    }

    flagged
}

/// Whether each of the sentence's tokens is part of a noun phrase.
pub fn flag_tokens(sent: &Sentence) -> Vec<bool> {
    let mut flags = vec![false; sent.tokens.len()];
    for index in locate_noun_phrases_in_sent(sent).into_iter().flatten() {
        flags[index] = true;
    }

    flags
}

fn locate_noun_phrases_in_sent(sent: &Sentence) -> Vec<HashSet<usize>> {
    let mut found_noun_phrases = Vec::new();

    for (i, token) in sent.tokens.iter().enumerate() {
        if token.upos.is_some_and(is_root_upos) {
            let noun_phrase = locate_noun_phrase_with_head_at(i, sent);

            found_noun_phrases.push(noun_phrase);
        }
    }

    found_noun_phrases.retain(is_contiguous);

    reduce_to_maximal_nonoverlapping(found_noun_phrases)
}

fn is_contiguous(indices: &HashSet<usize>) -> bool {
    if indices.is_empty() {
        return false;
    }
    let lo = *indices.iter().min().unwrap();
    let hi = *indices.iter().max().unwrap();
    hi - lo + 1 == indices.len()
}

fn reduce_to_maximal_nonoverlapping(mut phrases: Vec<HashSet<usize>>) -> Vec<HashSet<usize>> {
    phrases.sort_by_key(|s| usize::MAX - s.len());
    let mut selected = Vec::new();
    let mut occupied = HashSet::default();

    for p in phrases {
        if p.is_disjoint(&occupied) {
            occupied.extend(&p);
            selected.push(p);
        }
    }

    selected
}

fn locate_noun_phrase_with_head_at(head_index: usize, sent: &Sentence) -> HashSet<usize> {
    let mut children = HashSet::default();
    let mut queue = VecDeque::new();
    queue.push_back(head_index);

    while let Some(c_i) = queue.pop_front() {
        if children.contains(&c_i) {
            continue;
        }

        let tok = &sent.tokens[c_i];

        if is_noun_phrase_constituent(tok) || tok.upos.is_some_and(is_root_upos) {
            children.insert(c_i);
            queue.extend(get_children(sent, c_i));
        }
    }

    children
}

fn is_root_upos(upos: UPOS) -> bool {
    use UPOS::*;
    matches!(upos, NOUN | PROPN | PRON)
}

/// Get the indices of the children of a given node.
fn get_children(sent: &Sentence, of_node: usize) -> impl Iterator<Item = usize> {
    sent.tokens
        .iter()
        .enumerate()
        .filter(move |(_, token)| token.head == Some(of_node + 1))
        .map(|(index, _)| index)
}

fn is_noun_phrase_constituent(token: &Token) -> bool {
    let Some(ref deprel) = token.deprel else {
        return false;
    };

    matches!(
        deprel.as_str(),
        "det" | "amod" | "nummod" | "compound" | "fixed" | "flat" | "acl" | "aux:pass"
    )
}

#[cfg(test)]
mod tests {
    use super::{flag_noun_phrases, flag_tokens};
    use crate::UPOS::{ADJ, AUX, NOUN, PRON, PUNCT, VERB};
    use crate::conllu_utils::tests::read_spaced;

    #[test]
    fn flags_the_words_of_noun_phrases() {
        let sentences = read_spaced(
            "1 They they PRON _ _ 4 nsubj _ _\n\
             2-3 don't _ _ _ _ _ _ _ _\n\
             2 do do AUX _ _ 4 aux _ _\n\
             3 n't not PART _ _ 4 advmod _ _\n\
             4 like like VERB _ _ 0 root _ _\n\
             4.1 any any DET _ _ _ _ _ _\n\
             5 big big ADJ _ _ 6 amod _ _\n\
             6 dogs dog NOUN _ _ 4 obj _ _\n\
             7 . . PUNCT _ _ 4 punct _ _\n",
        )
        .unwrap();

        assert_eq!(
            flag_tokens(&sentences[0]),
            [true, false, false, false, true, true, false]
        );

        let (words, tags, flags) = flag_noun_phrases(&sentences[0]);
        assert_eq!(words, ["They", "don't", "like", "big", "dogs", "."]);
        assert_eq!(tags, [PRON, AUX, VERB, ADJ, NOUN, PUNCT].map(Some));
        assert_eq!(flags, [true, false, false, true, true, false]);
    }
}
