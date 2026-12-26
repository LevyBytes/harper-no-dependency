//! Reads treebanks in the [CoNLL-U format](https://universaldependencies.org/format.html).

use std::fmt;
use std::fs::File;
use std::io::{BufRead, BufReader, Lines};
use std::ops::Range;
use std::path::Path;

use crate::UPOS;

#[derive(Debug, PartialEq, Eq)]
pub struct Sentence {
    /// The words, each at its number less one. The lines that repeat several words as they are
    /// written together, such as `1-2`, and those of words that were left out, such as `5.1`, are
    /// not words of the sentence.
    pub tokens: Vec<Token>,
}

/// The fields of a line that training uses.
#[derive(Debug, PartialEq, Eq)]
pub struct Token {
    pub form: String,
    /// The part of speech, if it is given and is one that Harper has.
    pub upos: Option<UPOS>,
    /// The number of the word that this one depends on, or 0 for the root of the sentence.
    pub head: Option<usize>,
    pub deprel: Option<String>,
}

/// A word as Harper reads it.
#[derive(Debug, PartialEq, Eq)]
pub struct Word {
    pub form: String,
    /// The part of speech of its first part.
    pub upos: Option<UPOS>,
    /// The places of its parts in the sentence's tokens.
    pub parts: Range<usize>,
}

impl Sentence {
    /// The words as Harper reads them. The format divides a contraction, such as "don't", which is
    /// a single word for Harper.
    pub fn words(&self) -> Vec<Word> {
        const CONTRACTIONS: &[&str] = &["sn't", "n't", "'ll", "'ve", "'re", "'d", "'m", "'s"];

        let mut words: Vec<Word> = Vec::new();

        for (index, token) in self.tokens.iter().enumerate() {
            match words.last_mut() {
                Some(word) if CONTRACTIONS.contains(&token.form.as_str()) => {
                    word.form.push_str(&token.form);
                    word.parts.end = index + 1;
                }
                _ => words.push(Word {
                    form: token.form.clone(),
                    upos: token.upos,
                    parts: index..index + 1,
                }),
            }
        }

        words
    }
}

/// Produce an iterator over the sentences in a `.conllu` file.
/// Will panic on error, so this should not be used outside of training.
pub fn iter_sentences_in_conllu(path: impl AsRef<Path>) -> impl Iterator<Item = Sentence> {
    let path = path.as_ref().to_path_buf();
    let file = File::open(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));

    Sentences::new(BufReader::new(file))
        .map(move |sentence| sentence.unwrap_or_else(|err| panic!("{}: {err}", path.display())))
}

/// What is wrong with a document, and at which line.
#[derive(Debug)]
struct ConlluError {
    line: usize,
    problem: String,
}

impl fmt::Display for ConlluError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.problem)
    }
}

/// The sentences of a document, up to its first error.
struct Sentences<R> {
    lines: Lines<R>,
    /// The number of lines read.
    line: usize,
}

impl<R: BufRead> Sentences<R> {
    fn new(document: R) -> Self {
        Self {
            lines: document.lines(),
            line: 0,
        }
    }

    /// Read up to the end of a sentence, which is a blank line or the end of the document.
    fn read_sentence(&mut self) -> Result<Option<Sentence>, ConlluError> {
        let mut tokens = Vec::new();

        for line in self.lines.by_ref() {
            self.line += 1;
            let line_number = self.line;
            let error = |problem: String| ConlluError {
                line: line_number,
                problem,
            };
            let line = line.map_err(|err| error(err.to_string()))?;

            if line.trim().is_empty() {
                if tokens.is_empty() {
                    continue;
                }
                break;
            }

            if !line.starts_with('#') {
                tokens.extend(parse_token(&line, tokens.len() + 1).map_err(error)?);
            }
        }

        if tokens.is_empty() {
            Ok(None)
        } else {
            Ok(Some(Sentence { tokens }))
        }
    }
}

impl<R: BufRead> Iterator for Sentences<R> {
    type Item = Result<Sentence, ConlluError>;

    fn next(&mut self) -> Option<Self::Item> {
        self.read_sentence().transpose()
    }
}

/// Read the line of the word with the given number, or nothing if the line is not about a word.
fn parse_token(line: &str, number: usize) -> Result<Option<Token>, String> {
    let fields: Vec<&str> = line.split('\t').collect();
    let &[id, form, _, upos, _, _, head, deprel, _, _] = fields.as_slice() else {
        return Err(format!(
            "expected 10 fields divided by tabs, found {}",
            fields.len()
        ));
    };

    match parse_id(id)? {
        None => return Ok(None),
        Some(found) if found != number => {
            return Err(format!("expected word {number}, found word {found}"));
        }
        Some(_) => {}
    }

    Ok(Some(Token {
        form: form.to_owned(),
        upos: match upos {
            "_" | "X" => None,
            _ => Some(
                upos.parse::<UPOS>()
                    .map_err(|_| format!("{upos:?} is not a part of speech"))?,
            ),
        },
        head: match head {
            "_" => None,
            _ => Some(
                parse_number(head)
                    .ok_or_else(|| format!("{head:?} is not the number of a word"))?,
            ),
        },
        deprel: (deprel != "_").then(|| deprel.to_owned()),
    }))
}

/// The number of the word that a line is about, counted from 1. There is none for several words that
/// are written as one, such as `1-2`, and for a word that was left out, such as `5.1`.
fn parse_id(id: &str) -> Result<Option<usize>, String> {
    let parsed = if let Some((first, last)) = id.split_once('-') {
        parse_number(first)
            .zip(parse_number(last))
            .filter(|(first, last)| (1..=*last).contains(first))
            .map(|_| None)
    } else if let Some((word, left_out)) = id.split_once('.') {
        parse_number(word).zip(parse_number(left_out)).map(|_| None)
    } else {
        parse_number(id).map(Some)
    };

    parsed.ok_or_else(|| format!("{id:?} is not an ID"))
}

fn parse_number(digits: &str) -> Option<usize> {
    // `parse` alone also takes a plus sign.
    if digits.bytes().all(|byte| byte.is_ascii_digit()) {
        digits.parse().ok()
    } else {
        None
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{ConlluError, Sentence, Sentences, Token, Word, parse_id};
    use crate::UPOS;

    /// The first example of the format's own documentation, with spaces in place of its tabs.
    const EXAMPLE: &str = "\
# sent_id = 1
# text = They buy and sell books.
1 They they PRON PRP Case=Nom|Number=Plur 2 nsubj 2:nsubj|4:nsubj _
2 buy buy VERB VBP Number=Plur|Person=3|Tense=Pres 0 root 0:root _
3 and and CCONJ CC _ 4 cc 4:cc _
4 sell sell VERB VBP Number=Plur|Person=3|Tense=Pres 2 conj 0:root|2:conj _
5 books book NOUN NNS Number=Plur 2 obj 2:obj|4:obj SpaceAfter=No
6 . . PUNCT . _ 2 punct 2:punct _

# sent_id = 2
# text = I have no clue.
1 I I PRON PRP Case=Nom|Number=Sing|Person=1 2 nsubj _ _
2 have have VERB VBP Number=Sing|Person=1|Tense=Pres 0 root _ _
3 no no DET DT PronType=Neg 4 det _ _
4 clue clue NOUN NN Number=Sing 2 obj _ SpaceAfter=No
5 . . PUNCT . _ 2 punct _ _
";

    fn read(document: &[u8]) -> Result<Vec<Sentence>, String> {
        Sentences::new(document)
            .collect::<Result<Vec<Sentence>, ConlluError>>()
            .map_err(|err| err.to_string())
    }

    /// Reads a document whose fields are divided by spaces.
    pub(crate) fn read_spaced(document: &str) -> Result<Vec<Sentence>, String> {
        read(document.replace(' ', "\t").as_bytes())
    }

    fn forms(sentence: &Sentence) -> Vec<&str> {
        sentence
            .tokens
            .iter()
            .map(|token| token.form.as_str())
            .collect()
    }

    #[test]
    fn reads_the_documented_example() {
        let sentences = read_spaced(EXAMPLE).unwrap();

        assert_eq!(sentences.len(), 2);
        assert_eq!(
            forms(&sentences[0]),
            ["They", "buy", "and", "sell", "books", "."]
        );
        assert_eq!(forms(&sentences[1]), ["I", "have", "no", "clue", "."]);
        assert_eq!(
            sentences[0].tokens[0],
            Token {
                form: "They".to_owned(),
                upos: Some(UPOS::PRON),
                head: Some(2),
                deprel: Some("nsubj".to_owned()),
            }
        );
        assert_eq!(sentences[0].tokens[1].head, Some(0));
    }

    #[test]
    fn joined_and_left_out_words_are_not_words() {
        let sentences = read_spaced(
            "1-2 vámonos _ _ _ _ _ _ _ _\n\
             1 vamos ir VERB _ _ 0 root _ _\n\
             2 nos nosotros PRON _ _ 1 obj _ _\n\
             2.1 hoy hoy ADV _ _ _ _ 1:advmod _\n\
             3 ay ay X _ _ 1 _ _ _\n",
        )
        .unwrap();
        let tokens = &sentences[0].tokens;

        assert_eq!(sentences.len(), 1);
        assert_eq!(forms(&sentences[0]), ["vamos", "nos", "ay"]);
        assert_eq!(
            tokens[1],
            Token {
                form: "nos".to_owned(),
                upos: Some(UPOS::PRON),
                head: Some(1),
                deprel: Some("obj".to_owned()),
            }
        );
        // `X` is for words with no other part of speech, and Harper has no name for that.
        assert_eq!(tokens[2].upos, None);
        assert_eq!(tokens[2].deprel, None);
    }

    #[test]
    fn contractions_are_one_word() {
        let sentences = read_spaced(
            "1 They they PRON _ _ 4 nsubj _ _\n\
             2-3 don't _ _ _ _ _ _ _ _\n\
             2 do do AUX _ _ 4 aux _ _\n\
             3 n't not PART _ _ 4 advmod _ _\n\
             4 bark bark VERB _ _ 0 root _ _\n",
        )
        .unwrap();
        let word = |form: &str, upos, parts| Word {
            form: form.to_owned(),
            upos: Some(upos),
            parts,
        };

        assert_eq!(
            sentences[0].words(),
            [
                word("They", UPOS::PRON, 0..1),
                word("don't", UPOS::AUX, 1..3),
                word("bark", UPOS::VERB, 3..4),
            ]
        );
    }

    #[test]
    fn blank_lines_divide_sentences() {
        let word = "1 so so ADV _ _ 0 root _ _";
        let expected = [vec!["so"], vec!["so"]];

        for document in [
            format!("{word}\n\n{word}\n\n"),
            // The last line is not finished.
            format!("{word}\n\n{word}"),
            // More blank lines than needed, and comments with no sentence after them.
            format!("\n\n# a\n\n{word}\n\n\n# b\n{word}\n\n# c\n\n"),
            // As a checkout on Windows can have it.
            format!("{word}\r\n\r\n{word}\r\n\r\n"),
        ] {
            let sentences = read_spaced(&document).unwrap();
            let forms: Vec<_> = sentences.iter().map(forms).collect();

            assert_eq!(forms, expected, "{document:?}");
        }

        assert!(read(b"").unwrap().is_empty());
        assert!(read(b"# only a comment\n\n").unwrap().is_empty());
    }

    #[test]
    fn errors_name_the_line() {
        let first = "# a\n1 so so ADV _ _ 0 root _ _\n\n";

        for (line, problem) in [
            ("1 so", "expected 10 fields divided by tabs, found 2"),
            (
                "1 so so ADV _ _ 0 root _ _ _",
                "expected 10 fields divided by tabs, found 11",
            ),
            ("one so so ADV _ _ 0 root _ _", "\"one\" is not an ID"),
            (
                "1 so so ADVERB _ _ 0 root _ _",
                "\"ADVERB\" is not a part of speech",
            ),
            (
                "1 so so ADV _ _ so root _ _",
                "\"so\" is not the number of a word",
            ),
            (
                "2 so so ADV _ _ 0 root _ _",
                "expected word 1, found word 2",
            ),
        ] {
            assert_eq!(
                read_spaced(&format!("{first}{line}\n")),
                Err(format!("line 4: {problem}"))
            );
        }

        let error = read(b"# a\n\xff\n").unwrap_err();
        assert!(error.starts_with("line 2: "), "{error}");
    }

    #[test]
    fn reads_ids() {
        assert_eq!(parse_id("0"), Ok(Some(0)));
        assert_eq!(parse_id("12"), Ok(Some(12)));
        assert_eq!(parse_id("1-2"), Ok(None));
        assert_eq!(parse_id("9-11"), Ok(None));
        assert_eq!(parse_id("0.1"), Ok(None));
        assert_eq!(parse_id("5.1"), Ok(None));

        for id in [
            "", " 1", "+1", "-1", "1-", "1.", ".1", "2-1", "0-1", "1-2-3", "4-5.1", "4.1-5", "a",
        ] {
            assert!(parse_id(id).is_err(), "{id:?}");
        }
    }
}
