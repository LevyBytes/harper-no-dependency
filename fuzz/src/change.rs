use std::ops::Range;

use crate::random::Random;

/// Marks that mean something in the formats Harper reads.
const MARKS: &[&str] = &[
    "\"",
    "'",
    "`",
    "```",
    "\"\"\"",
    "'''",
    "\\",
    "\\\n",
    "(",
    ")",
    "[",
    "]",
    "{",
    "}",
    "<",
    ">",
    "</",
    "/>",
    "<!--",
    "-->",
    "/*",
    "*/",
    "//",
    "#",
    "##",
    "#[",
    "#{",
    "${",
    "$",
    "$$",
    "%",
    "&",
    "&amp;",
    "|",
    "|===",
    "*",
    "**",
    "_",
    "~",
    "=",
    "==",
    "=>",
    "->",
    "-",
    "- ",
    "--",
    "---",
    "+",
    ":",
    "::",
    ";",
    ",",
    ".",
    "...",
    "!",
    "![",
    "](",
    "@",
    "^",
    "\n",
    "\n\n",
    "\r\n",
    "\t",
    "    ",
    "0",
    "1.",
    "1.5e3",
    "\u{0}",
    "\u{feff}",
    "\u{a0}",
    "\u{301}",
    "\u{200d}",
    "é",
    "漢",
    "🙂",
    "<<EOF\n",
    "\\begin{",
    "\\end{",
    "#let ",
    "#+BEGIN_SRC",
    "http://",
    "a@b.c",
    "<script>",
];

/// Makes new texts out of others.
pub struct Changes {
    texts: Vec<Vec<char>>,
}

impl Changes {
    pub fn new(mut texts: Vec<Vec<char>>) -> Self {
        // There is always something to start from.
        texts.push("A text.".chars().collect());
        texts.retain(|text| !text.is_empty());
        Self { texts }
    }

    /// Take a piece of one of the texts, and change it in some places.
    pub fn text(&self, random: &mut Random) -> Vec<char> {
        let mut text = self.piece(random, 2_000);
        for _ in 0..=random.below(8) {
            self.change(&mut text, random);
        }
        text
    }

    fn piece(&self, random: &mut Random, limit: usize) -> Vec<char> {
        let text = random.pick(&self.texts);
        text[range(text, random, limit)].to_vec()
    }

    fn change(&self, text: &mut Vec<char>, random: &mut Random) {
        let at = random.below(text.len() + 1);
        match random.below(7) {
            0 => {
                text.drain(range(text, random, 40));
            }
            1 => text.truncate(at),
            2 => {
                let piece = self.piece(random, 200);
                text.splice(at..at, piece);
            }
            // The same mark many times.
            3 => {
                let count = 1 + random.below(200);
                text.splice(at..at, mark(random).repeat(count));
            }
            // Text that is there twice.
            4 => {
                let piece = text[range(text, random, 40)].to_vec();
                text.splice(at..at, piece);
            }
            5 => {
                let place = range(text, random, 3);
                text.splice(place, mark(random));
            }
            _ => {
                text.splice(at..at, mark(random));
            }
        }
    }
}

fn mark(random: &mut Random) -> Vec<char> {
    random.pick(MARKS).chars().collect()
}

/// A place in a text that is not longer than a limit.
fn range(text: &[char], random: &mut Random, limit: usize) -> Range<usize> {
    let start = random.below(text.len() + 1);
    let length = random.below(limit.min(text.len() - start) + 1);
    start..start + length
}

#[cfg(test)]
mod tests {
    use super::Changes;
    use crate::random::Random;

    #[test]
    fn makes_the_same_texts_again() {
        let texts = |seed| {
            let changes = Changes::new(vec!["one\ntwo".chars().collect(), Vec::new()]);
            let mut random = Random::new(seed);
            (0..500)
                .map(|_| changes.text(&mut random))
                .collect::<Vec<_>>()
        };
        assert_eq!(texts(1), texts(1));
        assert_ne!(texts(1), texts(2));
        assert!(texts(1).iter().any(|text| text.is_empty()));
        assert!(texts(1).iter().any(|text| text.len() > 100));
    }
}
