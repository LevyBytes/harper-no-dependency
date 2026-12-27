use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A universally unique identifier (RFC 9562), written as lowercase hexadecimal digits in groups
/// of 8, 4, 4, 4 and 12.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Uuid(u128);

impl Uuid {
    /// Make a new random identifier, which is version 4.
    pub fn new_v4() -> Self {
        Self::from_random_bits(random_bits())
    }

    fn from_random_bits(bits: u128) -> Self {
        // The 13th digit holds the version, and the 17th starts with the two bits of the variant.
        const VERSION_MASK: u128 = 0b1111 << 76;
        const VERSION: u128 = 4 << 76;
        const VARIANT_MASK: u128 = 0b11 << 62;
        const VARIANT: u128 = 0b10 << 62;

        Self((bits & !VERSION_MASK & !VARIANT_MASK) | VERSION | VARIANT)
    }
}

fn random_bits() -> u128 {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        // Hash maps are not randomized in a browser, so this asks JavaScript. Its numbers are at
        // least 0 and less than 1, and hold no more than 53 bits each.
        (0..4).fold(0u128, |bits, _| {
            (bits << 32) | (js_sys::Math::random() * 4_294_967_296.0) as u128
        })
    }
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        use std::hash::{BuildHasher, RandomState};

        // The standard library gets the keys of its hash maps from the operating system's random
        // number generator, and every state has keys of its own.
        let state = RandomState::new();
        (u128::from(state.hash_one(0u8)) << 64) | u128::from(state.hash_one(1u8))
    }
}

impl fmt::Display for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
            self.0 >> 96,
            (self.0 >> 80) & 0xffff,
            (self.0 >> 64) & 0xffff,
            (self.0 >> 48) & 0xffff,
            self.0 & 0xffff_ffff_ffff
        )
    }
}

impl fmt::Debug for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// The text is not a UUID in any of its forms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidUuid;

impl fmt::Display for InvalidUuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a UUID is 32 hexadecimal digits, alone or in groups of 8, 4, 4, 4 and 12")
    }
}

impl std::error::Error for InvalidUuid {}

impl FromStr for Uuid {
    type Err = InvalidUuid;

    /// Read a UUID in lower or upper case, as 32 digits alone, in groups divided by hyphens, or in
    /// such groups inside braces or after `urn:uuid:`.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        const GROUP_LENGTHS: [usize; 5] = [8, 4, 4, 4, 12];

        let digits = if text.len() == 32 {
            text.to_owned()
        } else {
            let grouped = text
                .strip_prefix("urn:uuid:")
                .or_else(|| text.strip_prefix('{')?.strip_suffix('}'))
                .unwrap_or(text);

            // The digits and four hyphens. A text of any length can come here, so this is first.
            if grouped.len() != 36 {
                return Err(InvalidUuid);
            }

            let groups: Vec<&str> = grouped.split('-').collect();

            if groups.iter().map(|group| group.len()).ne(GROUP_LENGTHS) {
                return Err(InvalidUuid);
            }

            groups.concat()
        };

        // `from_str_radix` also allows a sign.
        if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return Err(InvalidUuid);
        }

        u128::from_str_radix(&digits, 16)
            .map(Self)
            .map_err(|_| InvalidUuid)
    }
}

impl Serialize for Uuid {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Uuid {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{InvalidUuid, Uuid};

    #[test]
    fn sets_version_and_variant() {
        let cases: [(u128, &str); 3] = [
            // The example in appendix A.3 of RFC 9562, without its version and variant.
            (
                0x9191_08f7_52d1_0320_1bac_f847_db41_48a8,
                "919108f7-52d1-4320-9bac-f847db4148a8",
            ),
            (0, "00000000-0000-4000-8000-000000000000"),
            (u128::MAX, "ffffffff-ffff-4fff-bfff-ffffffffffff"),
        ];

        for (bits, text) in cases {
            assert_eq!(Uuid::from_random_bits(bits).to_string(), text);
        }
    }

    #[test]
    fn new_ids_are_random() {
        let here: Vec<Uuid> = (0..500).map(|_| Uuid::new_v4()).collect();
        let elsewhere = std::thread::spawn(|| (0..500).map(|_| Uuid::new_v4()).collect::<Vec<_>>())
            .join()
            .unwrap();

        let ids: HashSet<Uuid> = here.into_iter().chain(elsewhere).collect();
        assert_eq!(ids.len(), 1000);

        // Every bit but the six fixed ones is set in some and clear in others.
        let ever_set = ids.iter().fold(0u128, |bits, id| bits | id.0);
        let ever_clear = ids.iter().fold(0u128, |bits, id| bits | !id.0);
        assert_eq!(
            Uuid(ever_set & ever_clear).to_string(),
            "ffffffff-ffff-0fff-3fff-ffffffffffff"
        );
    }

    #[test]
    fn reads_every_form() {
        let text = "39d29bd0-5eb1-4bad-89ee-5a48531a4cbe";
        let id: Uuid = text.parse().unwrap();

        assert_eq!(id.0, 0x39d2_9bd0_5eb1_4bad_89ee_5a48_531a_4cbe);
        assert_eq!(id.to_string(), text);
        assert_eq!(format!("{id:?}"), text);

        for form in [
            "39d29bd05eb14bad89ee5a48531a4cbe",
            "39D29BD0-5EB1-4BAD-89EE-5A48531A4CBE",
            "urn:uuid:39d29bd0-5eb1-4bad-89ee-5a48531a4cbe",
            "{39d29bd0-5eb1-4bad-89ee-5a48531a4cbe}",
        ] {
            assert_eq!(form.parse::<Uuid>(), Ok(id), "{form}");
        }
    }

    #[test]
    fn refuses_other_text() {
        for text in [
            "",
            "39d29bd0",
            "+9d29bd05eb14bad89ee5a48531a4cbe",
            "39d29bd05eb14bad89ee5a48531a4cbg",
            "39d29bd0-5eb1-4bad-89ee-5a48531a4cb",
            "39d29bd05-eb1-4bad-89ee-5a48531a4cbe",
            "39d29bd0-5eb1-4bad-89ee-5a48531a-4cbe",
            "{39d29bd0-5eb1-4bad-89ee-5a48531a4cbe",
            " 39d29bd0-5eb1-4bad-89ee-5a48531a4cbe",
        ] {
            assert_eq!(text.parse::<Uuid>(), Err(InvalidUuid), "{text}");
        }

        for length in [35, 36, 37, 1 << 23] {
            let hyphens = "-".repeat(length);
            assert_eq!(hyphens.parse::<Uuid>(), Err(InvalidUuid), "{length}");
        }
    }
}
