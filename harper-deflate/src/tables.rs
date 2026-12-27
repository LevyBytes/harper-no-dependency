//! The fixed tables of RFC 1951, section 3.2.5.

/// The shortest match length each length symbol (257 to 285) stands for.
pub const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];

/// The extra bits that follow each length symbol.
pub const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];

/// The shortest distance each distance symbol (0 to 29) stands for.
pub const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];

/// The extra bits that follow each distance symbol.
pub const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

/// The order in which code length code lengths are sent in a dynamic block header.
pub const CODE_LENGTH_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// The end of block symbol.
pub const END_OF_BLOCK: usize = 256;

/// The largest back reference distance.
pub const WINDOW_SIZE: usize = 32 * 1024;

/// The longest and shortest matches DEFLATE can express.
pub const MAX_MATCH: usize = 258;
pub const MIN_MATCH: usize = 3;

/// Code lengths of the fixed literal and length code.
pub fn fixed_literal_lengths() -> [u8; 288] {
    let mut lengths = [0u8; 288];
    for (symbol, length) in lengths.iter_mut().enumerate() {
        *length = match symbol {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    lengths
}

/// Code lengths of the fixed distance code. Symbols 30 and 31 have a code, but stand for nothing.
pub fn fixed_distance_lengths() -> [u8; 32] {
    [5; 32]
}

/// The length symbol (257 to 285) for a match length of 3 to 258.
pub fn length_symbol(length: usize) -> usize {
    debug_assert!((MIN_MATCH..=MAX_MATCH).contains(&length));
    let index = LENGTH_BASE.partition_point(|&base| usize::from(base) <= length) - 1;
    257 + index
}

/// The distance symbol (0 to 29) for a distance of 1 to 32768.
pub fn distance_symbol(distance: usize) -> usize {
    debug_assert!((1..=WINDOW_SIZE).contains(&distance));
    DIST_BASE.partition_point(|&base| usize::from(base) <= distance) - 1
}
