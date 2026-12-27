use std::cmp::Ordering;
use std::fmt::{self, Display};
use std::hash::{Hash, Hasher};

use is_macro::Is;
use itertools::Itertools;
use serde::{Deserialize, Serialize};

/// A floating-point number with a total order: NaN equals itself and sorts above every other
/// number, and `-0.0` equals `0.0`.
#[derive(Serialize, Deserialize, Clone, Copy, Default)]
#[serde(transparent)]
pub struct OrderedFloat(pub f64);

impl OrderedFloat {
    pub fn into_inner(self) -> f64 {
        self.0
    }

    /// The number as the one word it gives to a hasher: its own bits, with one form for both
    /// zeros, which are equal, and one for every NaN.
    ///
    /// The lints users have ignored are saved as hashes that cover the numbers around them, so
    /// this must never change, or those lints come back.
    fn hash_word(self) -> u64 {
        const NAN: u64 = 0x7ff8_0000_0000_0000;

        if self.0.is_nan() {
            NAN
        } else if self.0 == 0.0 {
            0
        } else {
            self.0.to_bits()
        }
    }
}

impl fmt::Debug for OrderedFloat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.0, f)
    }
}

impl PartialEq for OrderedFloat {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for OrderedFloat {}

impl PartialOrd for OrderedFloat {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for OrderedFloat {
    fn cmp(&self, other: &Self) -> Ordering {
        // Numbers only fail to compare when one of them is NaN.
        self.0
            .partial_cmp(&other.0)
            .unwrap_or_else(|| self.0.is_nan().cmp(&other.0.is_nan()))
    }
}

impl Hash for OrderedFloat {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.hash_word().hash(state);
    }
}

impl From<f64> for OrderedFloat {
    fn from(value: f64) -> Self {
        Self(value)
    }
}

impl From<OrderedFloat> for f64 {
    fn from(value: OrderedFloat) -> Self {
        value.0
    }
}

/// Represents a written number.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd)]
pub struct Number {
    /// The actual value of the number
    pub value: OrderedFloat,
    /// Whether it contains a suffix (like the 1__st__ element).
    pub suffix: Option<OrdinalSuffix>,
    /// What base it is in (hex v.s. decimal, for example).
    pub radix: u32,
    /// The level of precision the number is formatted with.
    pub precision: usize,
}

impl Display for Number {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.radix == 16 {
            write!(f, "0x{:X}", self.value.0 as u64)?;
        } else {
            write!(f, "{:.*}", self.precision, self.value.0)?;
        }

        if let Some(suffix) = self.suffix {
            for c in suffix.to_chars() {
                write!(f, "{c}")?;
            }
        }

        Ok(())
    }
}

#[derive(
    Debug, Serialize, Deserialize, Default, PartialEq, PartialOrd, Clone, Copy, Is, Hash, Eq,
)]
pub enum OrdinalSuffix {
    #[default]
    Th,
    St,
    Nd,
    Rd,
}

impl OrdinalSuffix {
    pub fn correct_suffix_for(number: impl Into<f64>) -> Option<Self> {
        let number = number.into();

        if number < 0.0 || number - number.floor() > f64::EPSILON || number > u64::MAX as f64 {
            return None;
        }

        let integer = number as u64;

        if let 11..=13 = integer % 100 {
            return Some(Self::Th);
        };

        Some(match integer % 10 {
            0 | 4..=9 => Self::Th,
            1 => Self::St,
            2 => Self::Nd,
            3 => Self::Rd,
            _ => unreachable!(),
        })
    }

    pub const fn to_chars(self) -> &'static [char] {
        match self {
            OrdinalSuffix::Th => &['t', 'h'],
            OrdinalSuffix::St => &['s', 't'],
            OrdinalSuffix::Nd => &['n', 'd'],
            OrdinalSuffix::Rd => &['r', 'd'],
        }
    }

    /// Check the characters in a buffer to see if it matches a number suffix.
    pub fn from_chars(chars: &[char]) -> Option<Self> {
        let lower_chars: [char; 2] = chars.iter().map(char::to_ascii_lowercase).collect_array()?;

        match lower_chars {
            ['t', 'h'] => Some(OrdinalSuffix::Th),
            ['s', 't'] => Some(OrdinalSuffix::St),
            ['n', 'd'] => Some(OrdinalSuffix::Nd),
            ['r', 'd'] => Some(OrdinalSuffix::Rd),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;
    use std::hash::{Hash, Hasher};

    use itertools::Itertools;

    use crate::OrdinalSuffix;

    use super::{Number, OrderedFloat};

    /// Collects the words given to it, and refuses anything else.
    #[derive(Default)]
    struct WordCollector(Vec<u64>);

    impl Hasher for WordCollector {
        fn write(&mut self, bytes: &[u8]) {
            panic!("expected whole words, got {bytes:?}");
        }

        fn write_u64(&mut self, word: u64) {
            self.0.push(word);
        }

        fn finish(&self) -> u64 {
            0
        }
    }

    fn hashed_words(value: f64) -> Vec<u64> {
        let mut collector = WordCollector::default();
        OrderedFloat(value).hash(&mut collector);
        collector.0
    }

    /// Ignored lints on users' disks depend on these words.
    #[test]
    fn hashes_as_saved_lints_expect() {
        let largest_subnormal = f64::from_bits((1 << 52) - 1);

        let cases: [(f64, u64); 16] = [
            (0.0, 0x0000_0000_0000_0000),
            (-0.0, 0x0000_0000_0000_0000),
            (1.0, 0x3ff0_0000_0000_0000),
            (-1.0, 0xbff0_0000_0000_0000),
            (12.0, 0x4028_0000_0000_0000),
            (15.5, 0x402f_0000_0000_0000),
            (1984.0, 0x409f_0000_0000_0000),
            (0.1, 0x3fb9_9999_9999_999a),
            (1e300, 0x7e37_e43c_8800_759c),
            (5e-324, 0x0000_0000_0000_0001),
            (largest_subnormal, 0x000f_ffff_ffff_ffff),
            (f64::MIN_POSITIVE, 0x0010_0000_0000_0000),
            (f64::INFINITY, 0x7ff0_0000_0000_0000),
            (f64::NEG_INFINITY, 0xfff0_0000_0000_0000),
            (f64::NAN, 0x7ff8_0000_0000_0000),
            (-f64::NAN, 0x7ff8_0000_0000_0000),
        ];

        for (value, word) in cases {
            assert_eq!(hashed_words(value), [word], "{value:e}");
        }
    }

    #[test]
    fn numbers_have_a_total_order() {
        let ascending = [
            f64::NEG_INFINITY,
            -1.0,
            0.0,
            f64::MIN_POSITIVE,
            1.0,
            f64::INFINITY,
            f64::NAN,
        ]
        .map(OrderedFloat);

        for (i, a) in ascending.iter().enumerate() {
            for (j, b) in ascending.iter().enumerate() {
                assert_eq!(a.cmp(b), i.cmp(&j), "{a:?} and {b:?}");
                assert_eq!(a == b, i == j, "{a:?} and {b:?}");
            }
        }

        assert_eq!(OrderedFloat(-0.0), OrderedFloat(0.0));
        assert_eq!(OrderedFloat(-0.0).cmp(&OrderedFloat(0.0)), Ordering::Equal);
    }

    #[test]
    fn reads_and_writes_bare_numbers() {
        let number = Number {
            value: OrderedFloat(12.5),
            suffix: None,
            radix: 10,
            precision: 1,
        };
        let json = r#"{"value":12.5,"suffix":null,"radix":10,"precision":1}"#;

        assert_eq!(harper_json::to_string(&number).unwrap(), json);
        assert_eq!(harper_json::from_str::<Number>(json).unwrap(), number);
        assert_eq!(
            harper_json::from_str::<OrderedFloat>("3").unwrap(),
            OrderedFloat(3.0)
        );
    }

    #[test]
    fn debug_text_is_the_bare_number() {
        assert_eq!(format!("{:?}", OrderedFloat(15.0)), "15.0");
    }

    #[test]
    fn hex_fifteen() {
        assert_eq!(
            Number {
                value: OrderedFloat(15.0),
                suffix: None,
                radix: 16,
                precision: 0
            }
            .to_string(),
            "0xF"
        )
    }

    #[test]
    fn decimal_fifteen() {
        assert_eq!(
            Number {
                value: OrderedFloat(15.0),
                suffix: None,
                radix: 10,
                precision: 0
            }
            .to_string(),
            "15"
        )
    }

    #[test]
    fn decimal_fifteen_suffix() {
        assert_eq!(
            Number {
                value: OrderedFloat(15.0),
                suffix: Some(OrdinalSuffix::Th),
                radix: 10,
                precision: 0
            }
            .to_string(),
            "15th"
        )
    }

    #[test]
    fn decimal_fifteen_and_a_half() {
        assert_eq!(
            Number {
                value: OrderedFloat(15.5),
                suffix: None,
                radix: 10,
                precision: 2
            }
            .to_string(),
            "15.50"
        )
    }

    #[test]
    fn issue_1051() {
        let word = "story".chars().collect_vec();
        assert_eq!(None, OrdinalSuffix::from_chars(&word));
    }
}
