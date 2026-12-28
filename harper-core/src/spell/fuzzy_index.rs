/// The longest text that is searched for quickly, which has a bit for every place in it and one for its start.
const LONGEST: usize = u64::BITS as usize - 1;

/// Finds the words of a list that are only a few edits away from a text.
///
/// The words are in order, so the beginning that a word shares with the one before it was already
/// compared with the text. When a beginning is too far away, so is every word that has it.
pub struct FuzzyIndex {
    words: Vec<Word>,
    /// What every word adds to the beginning it shares with the word before it.
    endings: String,
}

struct Word {
    /// The number of characters shared with the word before it.
    shared: u32,
    /// Where the rest of the word ends in `endings`. It starts where that of the word before ends.
    end: u32,
}

/// Which places in the text can be reached with every number of edits. The bit `n` of a number is
/// set when the word so far, after that many edits or fewer, is the first `n` characters of the text.
type Places<const N: usize> = [u64; N];

impl FuzzyIndex {
    /// The words have to be in order, without duplicates.
    pub fn new<'a>(words: impl IntoIterator<Item = &'a [char]>) -> Self {
        let mut index = Self {
            words: Vec::new(),
            endings: String::new(),
        };

        let mut last: &[char] = &[];
        for word in words {
            debug_assert!(
                index.words.is_empty() || last < word,
                "the words are in order"
            );
            let shared = last.iter().zip(word).take_while(|(a, b)| a == b).count();
            index.endings.extend(&word[shared..]);
            index.words.push(Word {
                shared: shared as u32,
                end: index.endings.len() as u32,
            });
            last = word;
        }

        index
    }

    /// The numbers of the words that `text` becomes with at most `max_edits` edits, and how many it
    /// takes. An edit adds, removes or replaces a character, or swaps two that are next to each
    /// other.
    pub fn search(&self, text: &[char], max_edits: u8) -> Vec<(usize, u8)> {
        match max_edits {
            _ if text.len() > LONGEST => self.compare_all(text, max_edits),
            0 => self.search_places::<1>(text),
            1 => self.search_places::<2>(text),
            2 => self.search_places::<3>(text),
            3 => self.search_places::<4>(text),
            4 => self.search_places::<5>(text),
            _ => self.compare_all(text, max_edits),
        }
    }

    /// The same as [`Self::search`], for texts of any length and any number of edits. It takes
    /// longer, which does not matter for what people write.
    fn compare_all(&self, text: &[char], max_edits: u8) -> Vec<(usize, u8)> {
        let mut found = Vec::new();
        let mut current = Vec::new();
        let mut begin = 0;
        for (number, word) in self.words.iter().enumerate() {
            let ending = begin..word.end as usize;
            begin = ending.end;
            current.truncate(word.shared as usize);
            current.extend(self.endings[ending].chars());

            if current.len().abs_diff(text.len()) <= usize::from(max_edits)
                && let Ok(edits) = u8::try_from(edits(text, &current))
                && edits <= max_edits
            {
                found.push((number, edits));
            }
        }
        found
    }

    fn search_places<const N: usize>(&self, text: &[char]) -> Vec<(usize, u8)> {
        let pattern = Pattern::new(text);
        let mut found = Vec::new();

        // The places after every character of the current word, from before the first one on, each
        // with that character's own places in the text.
        let start = std::array::from_fn(|edits| (2 << edits) - 1);
        let mut path: Vec<(Places<N>, u64)> = vec![(start, 0)];
        // The number of characters that a word shares with one that is too far away.
        let mut dead = usize::MAX;
        let mut begin = 0;

        for (number, word) in self.words.iter().enumerate() {
            let ending = begin..word.end as usize;
            begin = ending.end;
            let shared = word.shared as usize;
            if shared >= dead {
                continue;
            }
            dead = usize::MAX;
            path.truncate(shared + 1);

            for c in self.endings[ending].chars() {
                let own = pattern.places_of(c);
                let (last, last_own) = path[path.len() - 1];
                let before_last = path.len().checked_sub(2).map(|i| path[i].0);

                let mut next = [0; N];
                next[0] = (last[0] << 1) & own;
                for edits in 1..N {
                    // The same character, or one that the text does not have, or another one, or one
                    // that is only in the text.
                    next[edits] = (last[edits] << 1) & own
                        | last[edits - 1]
                        | last[edits - 1] << 1
                        | next[edits - 1] << 1;
                    if let Some(before_last) = before_last {
                        next[edits] |= (before_last[edits - 1] << 2) & (own << 1) & last_own;
                    }
                }

                path.push((next, own));
                if next[N - 1] & pattern.all == 0 {
                    dead = path.len() - 1;
                    break;
                }
            }

            let (places, _) = path[path.len() - 1];
            if let Some(edits) = places.iter().position(|places| places & pattern.end != 0) {
                found.push((number, edits as u8));
            }
        }

        found
    }
}

/// How many edits it takes to get from one text to the other.
fn edits(from: &[char], to: &[char]) -> usize {
    // The edits between the beginnings of both, for the last two characters of `from` and this one.
    let mut before_last = vec![0; to.len() + 1];
    let mut last: Vec<usize> = (0..=to.len()).collect();
    let mut row = vec![0; to.len() + 1];

    for (i, c) in from.iter().enumerate() {
        row[0] = i + 1;
        for (j, other) in to.iter().enumerate() {
            let mut least = (last[j] + usize::from(c != other))
                .min(last[j + 1] + 1)
                .min(row[j] + 1);
            if i > 0 && j > 0 && *c == to[j - 1] && from[i - 1] == *other {
                least = least.min(before_last[j - 1] + 1);
            }
            row[j + 1] = least;
        }
        std::mem::swap(&mut before_last, &mut last);
        std::mem::swap(&mut last, &mut row);
    }

    last[to.len()]
}

/// Where every character is in a text. The bit `n` is set when it is character `n`, counting from 1.
struct Pattern {
    ascii: [u64; 128],
    others: Vec<(char, u64)>,
    /// The bit of the end of the text.
    end: u64,
    /// The bits of all places in the text.
    all: u64,
}

impl Pattern {
    fn new(text: &[char]) -> Self {
        let mut pattern = Self {
            ascii: [0; 128],
            others: Vec::new(),
            end: 1 << text.len(),
            all: u64::MAX >> (LONGEST - text.len()),
        };

        for (i, &c) in text.iter().enumerate() {
            let place = 2 << i;
            if let Some(places) = pattern.ascii.get_mut(c as usize) {
                *places |= place;
            } else if let Some((_, places)) = pattern.others.iter_mut().find(|(o, _)| *o == c) {
                *places |= place;
            } else {
                pattern.others.push((c, place));
            }
        }

        pattern
    }

    fn places_of(&self, c: char) -> u64 {
        match self.ascii.get(c as usize) {
            Some(places) => *places,
            None => self
                .others
                .iter()
                .find(|(other, _)| *other == c)
                .map_or(0, |(_, places)| *places),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::FuzzyIndex;
    use crate::property::check;

    /// The number of edits, from a table of all beginnings of both words.
    fn edits_in_table(a: &[char], b: &[char]) -> usize {
        let mut table = vec![vec![0; b.len() + 1]; a.len() + 1];
        for i in 0..=a.len() {
            for j in 0..=b.len() {
                table[i][j] = if i == 0 || j == 0 {
                    i + j
                } else {
                    let mut least = (table[i - 1][j] + 1)
                        .min(table[i][j - 1] + 1)
                        .min(table[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]));
                    if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                        least = least.min(table[i - 2][j - 2] + 1);
                    }
                    least
                };
            }
        }
        table[a.len()][b.len()]
    }

    fn index(words: &[&str]) -> (FuzzyIndex, Vec<Vec<char>>) {
        let mut words: Vec<Vec<char>> = words.iter().map(|word| word.chars().collect()).collect();
        words.sort();
        words.dedup();
        (FuzzyIndex::new(words.iter().map(Vec::as_slice)), words)
    }

    fn search(words: &[&str], text: &str, max_edits: u8) -> Vec<(String, u8)> {
        let (index, words) = index(words);
        let text: Vec<char> = text.chars().collect();
        let found = index.search(&text, max_edits);
        found
            .into_iter()
            .map(|(number, edits)| (words[number].iter().collect(), edits))
            .collect()
    }

    #[test]
    fn counts_every_kind_of_edit_as_one() {
        for word in ["wofo", "woo", "woofs", "waof", "oof", "swoof", "owof"] {
            assert_eq!(search(&[word], "woof", 1), [(word.to_owned(), 1)]);
            assert_eq!(search(&[word], "woof", 0), []);
        }
        // A character between two swapped ones needs an edit of its own.
        assert_eq!(search(&["acb"], "ba", 2), []);
        assert_eq!(search(&["acb"], "ba", 3), [("acb".to_owned(), 3)]);
    }

    #[test]
    fn finds_words_with_a_shared_beginning() {
        let words = ["car", "card", "cards", "care", "cat", "dog", "zebra"];
        let found = [("car", 1), ("card", 0), ("cards", 1), ("care", 1)]
            .map(|(word, edits)| (word.to_owned(), edits));
        assert_eq!(search(&words, "card", 1), found);
        assert_eq!(
            search(&words, "", 3),
            [("car", 3), ("cat", 3), ("dog", 3)].map(|(word, edits)| (word.to_owned(), edits))
        );
    }

    #[test]
    fn has_no_limits() {
        let (index, words) = index(&["a", &"é".repeat(63), &"é".repeat(66)]);
        assert_eq!(index.search(&words[1], 3), [(1, 0), (2, 3)]);
        assert_eq!(index.search(&words[2], 3), [(1, 3), (2, 0)]);
        assert_eq!(index.search(&['b'], 5), [(0, 1)]);
        assert_eq!(index.search(&['b'], u8::MAX), [(0, 1), (1, 63), (2, 66)]);
        assert_eq!(FuzzyIndex::new([]).search(&['a'], 3), []);
    }

    #[test]
    fn counts_like_a_table() {
        check(
            |random| {
                let mut word = || -> Vec<char> {
                    (0..random.below(7))
                        .map(|_| ['a', 'b', 'c', 'é', 'ß'][random.below(5)])
                        .collect()
                };
                let mut words: Vec<_> = (0..30).map(|_| word()).collect();
                words.sort();
                words.dedup();
                let text = word();
                // A long beginning that all have does not change the number of edits.
                let long = vec!['d'; [0, 0, 60, 70][random.below(4)]];
                let words: Vec<_> = words
                    .iter()
                    .map(|word| [&long[..], word].concat())
                    .collect();
                (words, [long, text].concat())
            },
            |(words, text)| {
                let index = FuzzyIndex::new(words.iter().map(Vec::as_slice));
                for max_edits in 0..=7 {
                    let expected: Vec<_> = words
                        .iter()
                        .map(|word| edits_in_table(word, &text) as u8)
                        .enumerate()
                        .filter(|(_, edits)| *edits <= max_edits)
                        .collect();
                    assert_eq!(index.search(&text, max_edits), expected);
                }
            },
        );
    }
}
