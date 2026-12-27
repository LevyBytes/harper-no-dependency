use std::num::NonZero;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

pub use harper_pos_utils::{
    BrillChunker, BrillTagger, CachedChunker, Chunker, FreqDict, NeuralChunker, Tagger, UPOS,
};

const BRILL_TAGGER_SOURCE: &str = include_str!("../trained_tagger_model.json");

static BRILL_TAGGER: LazyLock<Arc<BrillTagger<FreqDict>>> =
    LazyLock::new(|| Arc::new(uncached_brill_tagger()));

fn uncached_brill_tagger() -> BrillTagger<FreqDict> {
    harper_json::from_str(BRILL_TAGGER_SOURCE).unwrap()
}

/// Get a copy of a shared, lazily-initialized [`BrillTagger`]. There will be only one instance
/// per-process.
pub fn brill_tagger() -> Arc<BrillTagger<FreqDict>> {
    (*BRILL_TAGGER).clone()
}

const BRILL_CHUNKER_SOURCE: &str = include_str!("../trained_chunker_model.json");

static BRILL_CHUNKER: LazyLock<Arc<BrillChunker>> =
    LazyLock::new(|| Arc::new(uncached_brill_chunker()));

fn uncached_brill_chunker() -> BrillChunker {
    harper_json::from_str(BRILL_CHUNKER_SOURCE).unwrap()
}

/// Get a copy of a shared, lazily-initialized [`BrillChunker`]. There will be only one instance
/// per-process.
pub fn brill_chunker() -> Arc<BrillChunker> {
    (*BRILL_CHUNKER).clone()
}

const NEURAL_CHUNKER_VOCAB: &[u8; 627993] = include_bytes!("../finished_chunker/vocab.json");
const NEURAL_CHUNKER_BIN: &[u8; 806312] = include_bytes!("../finished_chunker/model.mpk");

thread_local! {
    static NEURAL_CHUNKER: Rc<CachedChunker<NeuralChunker>> = Rc::new(uncached_neural_chunker());
}

fn uncached_neural_chunker() -> CachedChunker<NeuralChunker> {
    CachedChunker::new(
        NeuralChunker::load_from_bytes(NEURAL_CHUNKER_BIN, NEURAL_CHUNKER_VOCAB).unwrap(),
        NonZero::new(10000).unwrap(),
    )
}

/// Get a copy of a shared, lazily-initialized [`NeuralChunker`]. There will be only one instance
/// per thread. Since neural net inference is expensive, this chunker is memoized as well.
pub fn neural_chunker() -> Rc<CachedChunker<NeuralChunker>> {
    (NEURAL_CHUNKER).with(|c| c.clone())
}

#[cfg(test)]
mod tests {
    use super::{Chunker, UPOS, uncached_neural_chunker};

    /// Sentences, and what burn 0.19, which ran this model before, decided for each of their words:
    /// `#` is part of a noun phrase. After each word is its tag, or `_` if it has none. The model
    /// does not know words such as "zorble".
    const DECISIONS_OF_BURN: [(&str, &str); 14] = [
        (
            "The/DET old/ADJ man/NOUN gave/VERB his/PRON dog/NOUN a/DET very/ADV large/ADJ bone/NOUN ./PUNCT",
            "###.##..##.",
        ),
        (
            "The/DET zorbleflux/NOUN quickly/ADV ate/VERB seven/NUM green/ADJ blivets/NOUN near/ADP Quuxville/PROPN ./PUNCT",
            "##....#.#.",
        ),
        (
            "What/PRON she/PRON said/VERB about/ADP the/DET new/ADJ rules/NOUN was/AUX not/PART true/ADJ ./PUNCT",
            "##..###....",
        ),
        (
            "I/PRON think/VERB that/SCONJ that/DET that/PRON is/AUX wrong/ADJ",
            "#..##..",
        ),
        (
            "The/DET very/ADV first/ADJ of/ADP the/DET three/NUM most/ADV expensive/ADJ cars/NOUN in/ADP town/NOUN broke/VERB down/ADP",
            "..........#..",
        ),
        (
            "zorble/ADJ flux/NOUN quuxly/ADV blivets/VERB the/DET frobnicated/VERB wug/NOUN",
            "##..#.#",
        ),
        ("He/PRON made/VERB her/PRON duck/VERB", "#.#."),
        ("He/PRON made/VERB her/PRON duck/NOUN", "#.##"),
        (
            "All/DET of/ADP them/PRON left/VERB early/ADV because/SCONJ of/ADP the/DET rain/NOUN and/CCONJ the/DET cold/NOUN ./PUNCT",
            "..#.......##.",
        ),
        (
            "New/PROPN York/PROPN City/PROPN 's/PART mayor/NOUN ,/PUNCT a/DET Democrat/PROPN ,/PUNCT resigned/VERB",
            "###.#.##..",
        ),
        (
            "The/_ old/ADJ man/NOUN gave/_ his/PRON dog/_ a/DET large/_ bone/NOUN ./_",
            "..#.#...#.",
        ),
        (
            "She/PRON sold/VERB zorble/NOUN shells/_ and/CCONJ a/_ quuxly/ADJ wug/NOUN",
            "#.#....#",
        ),
        (
            "Quuxville/PROPN has/VERB two/NUM frobnicated/ADJ bridges/NOUN over/ADP the/DET river/_",
            "#.###...",
        ),
        (
            "the/DET man/_ who/PRON saw/VERB it/_ laughed/VERB",
            "..#...",
        ),
    ];

    #[test]
    fn decides_as_burn_did() {
        let chunker = uncached_neural_chunker();

        for (sentence, expected) in DECISIONS_OF_BURN {
            let (words, tags): (Vec<String>, Vec<Option<UPOS>>) = sentence
                .split(' ')
                .map(|pair| {
                    let (word, tag) = pair.rsplit_once('/').unwrap();
                    let tag =
                        (tag != "_").then(|| harper_json::from_str(&format!("\"{tag}\"")).unwrap());
                    (word.to_string(), tag)
                })
                .unzip();
            let decisions: String = chunker
                .chunk_sentence(&words, &tags)
                .into_iter()
                .map(|inside| if inside { '#' } else { '.' })
                .collect();
            assert_eq!(decisions, expected, "{sentence}");
        }
    }
}
