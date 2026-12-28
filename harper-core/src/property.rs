//! Checks, for tests, that a property holds for any input, on random inputs that are new on every
//! run.
//!
//! A check that fails prints the input and its seed. With the environment variable
//! `HARPER_PROPERTY_SEED` set to that seed, the test starts with the same input. With
//! `HARPER_PROPERTY_CASES` set to a number, [`check`] tries that many inputs instead of 100.

use std::fmt::Debug;
use std::hash::{BuildHasher, RandomState};
use std::ops::RangeInclusive;

const CASES_VARIABLE: &str = "HARPER_PROPERTY_CASES";
const SEED_VARIABLE: &str = "HARPER_PROPERTY_SEED";

/// Characters that text handling often gets wrong.
static HOSTILE_CHARACTERS: [RangeInclusive<char>; 14] = [
    // Control characters, the line breaks and the tab among them.
    '\0'..='\u{1f}',
    '\u{7f}'..='\u{9f}',
    // The no-break space, currency signs, fractions and other symbols of Latin-1.
    '\u{a0}'..='\u{bf}',
    // Marks that combine with the character before them.
    '\u{300}'..='\u{36f}',
    // Hebrew and Arabic, written from right to left.
    '\u{590}'..='\u{6ff}',
    // Letters whose case changes their length, such as "ẞ".
    '\u{1e96}'..='\u{1e9e}',
    // Zero-width characters and direction marks.
    '\u{200b}'..='\u{200f}',
    // Dashes, curly quotes, line separators and direction overrides.
    '\u{2010}'..='\u{202e}',
    // Invisible operators and direction isolates.
    '\u{2060}'..='\u{206f}',
    // Chinese punctuation, then Japanese syllables.
    '\u{3000}'..='\u{30ff}',
    // Variation selectors.
    '\u{fe00}'..='\u{fe0f}',
    // The byte order mark, wide Latin letters, the replacement character and noncharacters.
    '\u{feff}'..='\u{ffff}',
    // Flags, which take two characters each.
    '\u{1f1e6}'..='\u{1f1ff}',
    // Emoji, with the skin tones that combine with them.
    '\u{1f300}'..='\u{1f64f}',
];

/// What a property says about one input.
pub enum Outcome {
    /// The property holds. When it does not, it panics.
    Checked,
    /// The property does not apply to this input, which then does not count.
    Discarded,
}

impl From<()> for Outcome {
    fn from(_: ()) -> Self {
        Self::Checked
    }
}

/// Check a property on 100 random inputs, or on as many as `HARPER_PROPERTY_CASES` says.
pub fn check<T: Debug, C: Into<Outcome>>(
    generate: impl Fn(&mut Random) -> T,
    property: impl Fn(&T) -> C,
) {
    check_cases(number_in(CASES_VARIABLE).unwrap_or(100), generate, property);
}

/// Check a property on the given number of random inputs.
pub fn check_cases<T: Debug, C: Into<Outcome>>(
    cases: u64,
    generate: impl Fn(&mut Random) -> T,
    property: impl Fn(&T) -> C,
) {
    let first_seed = number_in(SEED_VARIABLE).unwrap_or_else(|| RandomState::new().hash_one(0u8));

    check_from(first_seed, cases, generate, property);
}

/// The number that an environment variable holds, if it is set.
fn number_in(variable: &str) -> Option<u64> {
    let text = std::env::var(variable).ok()?;

    match text.parse::<u64>() {
        Ok(number) => Some(number),
        Err(err) => panic!("{variable} is not a number: {err}"),
    }
}

fn check_from<T: Debug, C: Into<Outcome>>(
    first_seed: u64,
    cases: u64,
    generate: impl Fn(&mut Random) -> T,
    property: impl Fn(&T) -> C,
) {
    let mut checked = 0;

    for attempt in 0..cases * 100 {
        // Every input has a seed of its own, so that it can be repeated without the ones before.
        let seed = first_seed.wrapping_add(attempt);
        let input = generate(&mut Random::new(seed));
        let _report = FailureReport {
            seed,
            input: &input,
        };

        let outcome: Outcome = property(&input).into();

        if matches!(outcome, Outcome::Checked) {
            checked += 1;

            if checked == cases {
                return;
            }
        }
    }

    panic!("the property applied to only {checked} inputs, and {cases} are needed");
}

/// Prints the input when the property panics.
struct FailureReport<'a, T: Debug> {
    seed: u64,
    input: &'a T,
}

impl<T: Debug> Drop for FailureReport<'_, T> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!(
                "the property failed for this input: {:?}\nto repeat it, set {SEED_VARIABLE}={}",
                self.input, self.seed
            );
        }
    }
}

/// A seeded source of random input.
pub struct Random(u64);

impl Random {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// The next number of the SplitMix64 generator.
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A number below `limit`.
    pub fn below(&mut self, limit: usize) -> usize {
        (self.next_u64() % limit as u64) as usize
    }

    /// Any character that Unicode has room for.
    fn any_char(&mut self) -> char {
        loop {
            // Surrogates are not characters.
            if let Some(c) = char::from_u32(self.below(0x11_0000) as u32) {
                return c;
            }
        }
    }

    /// Characters of any kind, as many as the array holds.
    pub fn any_chars<const N: usize>(&mut self) -> [char; N] {
        std::array::from_fn(|_| self.any_char())
    }

    fn char_in(&mut self, range: &RangeInclusive<char>) -> char {
        let first = *range.start() as u32;
        let last = *range.end() as u32;
        let offset = self.below((last - first + 1) as usize) as u32;

        char::from_u32(first + offset).expect("the range has no surrogates")
    }

    /// Text of up to 99 characters, half of them printable ASCII and the rest anything.
    pub fn text(&mut self) -> String {
        let length = self.below(100);

        (0..length)
            .map(|_| match self.below(4) {
                0 | 1 => self.char_in(&(' '..='~')),
                2 => {
                    let range = &HOSTILE_CHARACTERS[self.below(HOSTILE_CHARACTERS.len())];
                    self.char_in(range)
                }
                _ => self.any_char(),
            })
            .collect()
    }

    /// Text of 1 to 99 characters, more often short than long, made of the printable ASCII
    /// characters that `allow` accepts.
    pub fn ascii_text(&mut self, allow: fn(&char) -> bool) -> String {
        let allowed: Vec<char> = (' '..='~').filter(allow).collect();
        let longest = 1 + self.below(99);
        let length = 1 + self.below(longest);

        (0..length)
            .map(|_| allowed[self.below(allowed.len())])
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::{HOSTILE_CHARACTERS, Outcome, Random, check_cases, check_from};

    #[test]
    fn checks_as_many_inputs_as_asked() {
        let checked = Cell::new(0);
        let discarded = Cell::new(0);

        check_cases(
            100,
            |random| random.below(2),
            |number| {
                if *number == 0 {
                    discarded.set(discarded.get() + 1);
                    return Outcome::Discarded;
                }

                checked.set(checked.get() + 1);
                Outcome::Checked
            },
        );

        assert_eq!(checked.get(), 100);
        assert!(discarded.get() > 0);
    }

    #[test]
    #[should_panic(expected = "this fails for 1")]
    fn finds_a_property_that_does_not_hold() {
        // The seed and the number of inputs are not those of the environment, which could be one
        // input for which the property holds.
        check_from(
            1,
            100,
            |random| random.below(2),
            |number| assert_ne!(*number, 1, "this fails for 1"),
        );
    }

    #[test]
    #[should_panic(expected = "only 0 inputs")]
    fn refuses_a_property_that_never_applies() {
        check_cases(3, Random::text, |_| Outcome::Discarded);
    }

    #[test]
    fn a_seed_repeats_its_input() {
        let texts = RefCell::new(Vec::new());

        check_from(7, 3, Random::text, |text| {
            texts.borrow_mut().push(text.clone());
        });

        let texts = texts.into_inner();
        check_from(9, 1, Random::text, |text| assert_eq!(*text, texts[2]));
    }

    #[test]
    fn text_has_every_kind_of_character() {
        let mut random = Random::new(1);
        let text: String = (0..1000).map(|_| random.text()).collect();

        for range in &HOSTILE_CHARACTERS {
            assert!(text.contains(|c: char| range.contains(&c)), "{range:?}");
        }
        assert!((' '..='~').all(|c| text.contains(c)));
        assert!(text.contains(|c: char| c > '\u{20000}'));
    }

    #[test]
    fn ascii_text_has_only_what_is_allowed() {
        let mut random = Random::new(1);

        for _ in 0..1000 {
            let text = random.ascii_text(char::is_ascii_digit);

            assert!((1..100).contains(&text.len()));
            assert!(text.bytes().all(|digit| digit.is_ascii_digit()));
        }
    }
}
