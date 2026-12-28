//! Sets of flags that share one number.

/// Declare a type that holds any of the flags named in it.
///
/// Its text, which is also its form in JSON, is the names of the flags that are set, as in
/// `LOWERCASE | HYPHENATED`. Bits without a name come last, as one hexadecimal number.
macro_rules! flags {
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident: $bits:ty {
            $(const $flag:ident = $value:expr;)*
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Hash)]
        $vis struct $name($bits);

        #[allow(dead_code)]
        impl $name {
            $(pub const $flag: Self = Self($value);)*

            const NAMES: &'static [(&'static str, Self)] = &[$((stringify!($flag), Self::$flag)),*];

            /// No flags.
            pub const fn empty() -> Self {
                Self(0)
            }

            /// Every flag that has a name.
            pub const fn all() -> Self {
                Self(0 $(| Self::$flag.0)*)
            }

            pub const fn bits(self) -> $bits {
                self.0
            }

            /// The flags of a number, or nothing if it has a bit without a name.
            pub const fn from_bits(bits: $bits) -> Option<Self> {
                if bits & !Self::all().0 == 0 {
                    Some(Self(bits))
                } else {
                    None
                }
            }

            /// The flags of a number, without the bits that have no name.
            pub const fn from_bits_truncate(bits: $bits) -> Self {
                Self(bits & Self::all().0)
            }

            pub const fn is_empty(self) -> bool {
                self.0 == 0
            }

            /// Whether all of the other flags are set here.
            pub const fn contains(self, other: Self) -> bool {
                self.0 & other.0 == other.0
            }

            /// Whether any of the other flags is set here.
            pub const fn intersects(self, other: Self) -> bool {
                self.0 & other.0 != 0
            }

            pub const fn union(self, other: Self) -> Self {
                Self(self.0 | other.0)
            }

            pub const fn intersection(self, other: Self) -> Self {
                Self(self.0 & other.0)
            }
        }

        impl std::ops::BitOr for $name {
            type Output = Self;

            fn bitor(self, other: Self) -> Self {
                self.union(other)
            }
        }

        impl std::ops::BitOrAssign for $name {
            fn bitor_assign(&mut self, other: Self) {
                *self = self.union(other);
            }
        }

        impl std::ops::BitAnd for $name {
            type Output = Self;

            fn bitand(self, other: Self) -> Self {
                self.intersection(other)
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                let mut left = self.0;
                let mut separator = "";

                for (name, flag) in Self::NAMES {
                    if self.contains(*flag) && left & flag.0 != 0 {
                        write!(f, "{separator}{name}")?;
                        separator = " | ";
                        left &= !flag.0;
                    }
                }
                if left != 0 {
                    write!(f, "{separator}{left:#x}")?;
                }

                Ok(())
            }
        }

        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                if self.is_empty() {
                    write!(f, "{}(0x0)", stringify!($name))
                } else {
                    write!(f, "{}({self})", stringify!($name))
                }
            }
        }

        impl std::str::FromStr for $name {
            type Err = String;

            fn from_str(text: &str) -> Result<Self, String> {
                let mut flags = Self::empty();
                if text.trim().is_empty() {
                    return Ok(flags);
                }

                for part in text.split('|').map(str::trim) {
                    flags |= match part.strip_prefix("0x") {
                        Some(digits) => <$bits>::from_str_radix(digits, 16).map(Self).ok(),
                        None => Self::NAMES
                            .iter()
                            .find(|(name, _)| *name == part)
                            .map(|(_, flag)| *flag),
                    }
                    .ok_or_else(|| format!("there is no flag {part:?}"))?;
                }

                Ok(flags)
            }
        }

        impl harper_json::Serialize for $name {
            fn serialize(&self, writer: &mut harper_json::Writer) {
                writer.string(&self.to_string());
            }
        }

        impl<'de> harper_json::Deserialize<'de> for $name {
            fn deserialize(reader: &mut harper_json::Reader<'de>) -> harper_json::Result<Self> {
                reader
                    .string()?
                    .parse()
                    .map_err(|error: String| reader.error(error))
            }
        }
    };
}

pub(crate) use flags;

#[cfg(test)]
mod tests {
    flags! {
        #[derive(Default)]
        struct Colors: u8 {
            const RED = 1 << 0;
            const GREEN = 1 << 1;
            const BLUE = 1 << 4;
        }
    }

    #[test]
    fn sets() {
        const PURPLE: Colors = Colors::RED.union(Colors::BLUE);

        let mut colors = Colors::default();
        assert!(colors.is_empty());
        colors |= Colors::RED;
        assert_eq!(colors | Colors::BLUE, PURPLE);

        assert!(PURPLE.contains(Colors::RED));
        assert!(PURPLE.contains(Colors::empty()));
        assert!(!PURPLE.contains(Colors::RED | Colors::GREEN));
        assert!(PURPLE.intersects(Colors::RED | Colors::GREEN));
        assert!(!PURPLE.intersects(Colors::GREEN));
        assert!(!PURPLE.intersects(Colors::empty()));
        assert_eq!(PURPLE & (Colors::RED | Colors::GREEN), Colors::RED);
    }

    #[test]
    fn numbers() {
        assert_eq!(Colors::all().bits(), 0b10011);
        assert_eq!(Colors::from_bits(0b10001).unwrap().bits(), 0b10001);
        assert_eq!(Colors::from_bits(0), Some(Colors::empty()));
        assert_eq!(Colors::from_bits(0b101), None);
        assert_eq!(Colors::from_bits_truncate(0b101), Colors::RED);
    }

    #[test]
    fn text_goes_both_ways() {
        let cases = [
            (0, ""),
            (0b1, "RED"),
            (0b10011, "RED | GREEN | BLUE"),
            (0b10110, "GREEN | BLUE | 0x4"),
            (0b1100, "0xc"),
        ];
        for (bits, text) in cases {
            let colors = Colors(bits);
            assert_eq!(colors.to_string(), text);
            assert_eq!(text.parse(), Ok(colors));

            let json = harper_json::to_string(&colors);
            assert_eq!(json, format!("{text:?}"));
            assert_eq!(harper_json::from_str::<Colors>(&json).unwrap(), colors);
        }

        assert_eq!(format!("{:?}", Colors::empty()), "Colors(0x0)");
        assert_eq!(format!("{:?}", Colors(3)), "Colors(RED | GREEN)");
        assert_eq!("BLUE|RED ".parse(), Ok(Colors(0b10001)));

        for wrong in ["red", "RED |", "RED BLUE", "0x", "0x100", "4"] {
            assert!(wrong.parse::<Colors>().is_err(), "{wrong:?}");
        }
    }
}
