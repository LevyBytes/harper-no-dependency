//! DEFLATE encoding: LZ77 matching with hash chains, then dynamic Huffman blocks, or stored
//! blocks where those come out smaller.

use crate::huffman::{canonical_codes, limited_lengths, reverse_bits};
use crate::tables::{
    CODE_LENGTH_ORDER, DIST_BASE, DIST_EXTRA, END_OF_BLOCK, LENGTH_BASE, LENGTH_EXTRA, MAX_MATCH,
    MIN_MATCH, WINDOW_SIZE, distance_symbol, length_symbol,
};

/// How hard the encoder looks for matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Short hash chains and greedy matching.
    Fast,
    /// Long hash chains and lazy matching.
    Best,
}

impl Level {
    fn chain_limit(self) -> usize {
        match self {
            Self::Fast => 8,
            Self::Best => 512,
        }
    }

    fn lazy(self) -> bool {
        matches!(self, Self::Best)
    }
}

/// One LZ77 output item.
#[derive(Clone, Copy)]
enum Item {
    Literal(u8),
    Match { length: u16, distance: u16 },
}

/// The most items one block holds before it is written.
const BLOCK_ITEMS: usize = 1 << 16;

const HASH_BITS: u32 = 15;
const NO_POSITION: u32 = u32::MAX;

/// Compresses `data` into a raw DEFLATE stream (no zlib or gzip wrapper).
pub fn deflate(data: &[u8], level: Level) -> Vec<u8> {
    let mut writer = BitWriter::default();
    if data.is_empty() {
        write_stored(&mut writer, &[], true);
        return writer.finish();
    }

    let mut matcher = Matcher::new(data, level);
    let mut items = Vec::with_capacity(BLOCK_ITEMS);
    let mut block_start = 0;
    let mut position = 0;

    while position < data.len() {
        let step = matcher.next_item(position, &mut items);
        position += step;
        if items.len() >= BLOCK_ITEMS || position >= data.len() {
            let last = position >= data.len();
            write_block(&mut writer, &items, &data[block_start..position], last);
            items.clear();
            block_start = position;
        }
    }

    writer.finish()
}

/// Finds matches with chains of earlier positions that share a three byte hash.
struct Matcher<'a> {
    data: &'a [u8],
    level: Level,
    head: Vec<u32>,
    previous: Vec<u32>,
    /// Every position before this one is in the hash chains.
    inserted: usize,
}

impl<'a> Matcher<'a> {
    fn new(data: &'a [u8], level: Level) -> Self {
        Self {
            data,
            level,
            head: vec![NO_POSITION; 1 << HASH_BITS],
            previous: vec![NO_POSITION; WINDOW_SIZE],
            inserted: 0,
        }
    }

    fn hash(&self, position: usize) -> usize {
        let bytes = &self.data[position..position + MIN_MATCH];
        let value = (u32::from(bytes[0]) << 16) | (u32::from(bytes[1]) << 8) | u32::from(bytes[2]);
        (value.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
    }

    /// Adds every position before `end` to the hash chains.
    fn insert_until(&mut self, end: usize) {
        let last_hashable = self.data.len().saturating_sub(MIN_MATCH - 1);
        while self.inserted < end.min(last_hashable) {
            let position = self.inserted;
            let hash = self.hash(position);
            self.previous[position % WINDOW_SIZE] = self.head[hash];
            self.head[hash] = position as u32;
            self.inserted += 1;
        }
        self.inserted = self.inserted.max(end);
    }

    /// The longest earlier match for the bytes at `position`, as (length, distance).
    fn longest_match(&mut self, position: usize) -> Option<(usize, usize)> {
        self.insert_until(position);
        if position + MIN_MATCH > self.data.len() {
            return None;
        }
        let max_length = MAX_MATCH.min(self.data.len() - position);
        let target = &self.data[position..position + max_length];

        let mut best: Option<(usize, usize)> = None;
        let mut candidate = self.head[self.hash(position)];
        let mut chain = self.level.chain_limit();

        while candidate != NO_POSITION && chain > 0 {
            let start = candidate as usize;
            let distance = position - start;
            if distance > WINDOW_SIZE {
                break;
            }
            // A candidate can only beat the best match if it also matches one byte further.
            let beats_best = best.is_none_or(|(best_length, _)| {
                self.data.get(start + best_length) == target.get(best_length)
            });
            let length = if beats_best {
                target
                    .iter()
                    .zip(&self.data[start..])
                    .take_while(|(a, b)| a == b)
                    .count()
            } else {
                0
            };
            if length >= MIN_MATCH && best.is_none_or(|(best_length, _)| length > best_length) {
                best = Some((length, distance));
                if length == max_length {
                    break;
                }
            }
            let next = self.previous[start % WINDOW_SIZE];
            // Stop at stale chain entries, which were overwritten by a later position.
            if next != NO_POSITION && next as usize >= start {
                break;
            }
            candidate = next;
            chain -= 1;
        }
        best
    }

    /// Emits the item that starts at `position` and returns how many bytes it covers.
    fn next_item(&mut self, position: usize, items: &mut Vec<Item>) -> usize {
        let Some((length, distance)) = self.longest_match(position) else {
            items.push(Item::Literal(self.data[position]));
            return 1;
        };

        if self.level.lazy() && length < MAX_MATCH && position + 1 < self.data.len() {
            if let Some((next_length, _)) = self.longest_match(position + 1) {
                if next_length > length {
                    items.push(Item::Literal(self.data[position]));
                    return 1;
                }
            }
        }

        items.push(Item::Match {
            length: length as u16,
            distance: distance as u16,
        });
        length
    }
}

/// Writes bits from the least significant bit of each byte onwards.
#[derive(Default)]
struct BitWriter {
    out: Vec<u8>,
    buffer: u64,
    count: u32,
}

impl BitWriter {
    fn put(&mut self, value: u32, bits: u8) {
        debug_assert!(bits <= 32);
        self.buffer |= u64::from(value) << self.count;
        self.count += u32::from(bits);
        while self.count >= 8 {
            self.out.push(self.buffer as u8);
            self.buffer >>= 8;
            self.count -= 8;
        }
    }

    /// Writes a Huffman code, most significant bit first.
    fn put_code(&mut self, code: u16, length: u8) {
        self.put(u32::from(reverse_bits(code, length)), length);
    }

    fn align_to_byte(&mut self) {
        if self.count > 0 {
            self.out.push(self.buffer as u8);
            self.buffer = 0;
            self.count = 0;
        }
    }

    fn finish(mut self) -> Vec<u8> {
        self.align_to_byte();
        self.out
    }
}

fn write_stored(writer: &mut BitWriter, bytes: &[u8], last: bool) {
    let mut chunks = bytes.chunks(u16::MAX as usize).peekable();
    if chunks.peek().is_none() {
        writer.put(u32::from(last), 1);
        writer.put(0, 2);
        writer.align_to_byte();
        writer.put(0, 16);
        writer.put(0xffff, 16);
        return;
    }
    while let Some(chunk) = chunks.next() {
        let final_chunk = last && chunks.peek().is_none();
        writer.put(u32::from(final_chunk), 1);
        writer.put(0, 2);
        writer.align_to_byte();
        let length = chunk.len() as u32;
        writer.put(length, 16);
        writer.put(!length & 0xffff, 16);
        writer.out.extend_from_slice(chunk);
    }
}

/// A code length symbol (0 to 18) with its extra bits.
struct LengthCode {
    symbol: usize,
    extra: u32,
    extra_bits: u8,
}

/// Run length encodes the code lengths with symbols 16, 17 and 18.
fn run_length_codes(lengths: &[u8]) -> Vec<LengthCode> {
    let mut codes = Vec::new();
    let mut index = 0;
    while index < lengths.len() {
        let value = lengths[index];
        let run = lengths[index..].iter().take_while(|&&l| l == value).count();
        index += run;
        let mut left = run;

        if value == 0 {
            while left >= 11 {
                let take = left.min(138);
                codes.push(LengthCode {
                    symbol: 18,
                    extra: (take - 11) as u32,
                    extra_bits: 7,
                });
                left -= take;
            }
            if left >= 3 {
                codes.push(LengthCode {
                    symbol: 17,
                    extra: (left - 3) as u32,
                    extra_bits: 3,
                });
                left = 0;
            }
        } else {
            codes.push(LengthCode {
                symbol: usize::from(value),
                extra: 0,
                extra_bits: 0,
            });
            left -= 1;
            while left >= 3 {
                let take = left.min(6);
                codes.push(LengthCode {
                    symbol: 16,
                    extra: (take - 3) as u32,
                    extra_bits: 2,
                });
                left -= take;
            }
        }

        codes.extend((0..left).map(|_| LengthCode {
            symbol: usize::from(value),
            extra: 0,
            extra_bits: 0,
        }));
    }
    codes
}

fn trimmed_count(lengths: &[u8], minimum: usize) -> usize {
    let used = lengths.iter().rposition(|&l| l > 0).map_or(0, |i| i + 1);
    used.max(minimum)
}

fn write_block(writer: &mut BitWriter, items: &[Item], raw: &[u8], last: bool) {
    let mut literal_freq = [0u32; 286];
    let mut distance_freq = [0u32; 30];
    for item in items {
        match *item {
            Item::Literal(byte) => literal_freq[usize::from(byte)] += 1,
            Item::Match { length, distance } => {
                literal_freq[length_symbol(usize::from(length))] += 1;
                distance_freq[distance_symbol(usize::from(distance))] += 1;
            }
        }
    }
    literal_freq[END_OF_BLOCK] += 1;

    let literal_lengths = limited_lengths(&literal_freq, 15);
    let distance_lengths = limited_lengths(&distance_freq, 15);
    let literal_count = trimmed_count(&literal_lengths, 257);
    let distance_count = trimmed_count(&distance_lengths, 1);

    let mut all_lengths = literal_lengths[..literal_count].to_vec();
    all_lengths.extend_from_slice(&distance_lengths[..distance_count]);
    let length_codes = run_length_codes(&all_lengths);

    let mut code_length_freq = [0u32; 19];
    for code in &length_codes {
        code_length_freq[code.symbol] += 1;
    }
    let code_length_lengths = limited_lengths(&code_length_freq, 7);
    let code_length_count = CODE_LENGTH_ORDER
        .iter()
        .rposition(|&symbol| code_length_lengths[symbol] > 0)
        .map_or(0, |i| i + 1)
        .max(4);

    // Compare the dynamic block's size with stored blocks of the same bytes.
    let header_bits = 3
        + 14
        + 3 * code_length_count
        + length_codes
            .iter()
            .map(|code| {
                usize::from(code_length_lengths[code.symbol]) + usize::from(code.extra_bits)
            })
            .sum::<usize>();
    let literal_bits: usize = literal_freq
        .iter()
        .enumerate()
        .map(|(symbol, &freq)| {
            let extra = if symbol > END_OF_BLOCK {
                usize::from(LENGTH_EXTRA[symbol - 257])
            } else {
                0
            };
            freq as usize * (usize::from(literal_lengths[symbol]) + extra)
        })
        .sum();
    let distance_bits: usize = distance_freq
        .iter()
        .enumerate()
        .map(|(symbol, &freq)| {
            freq as usize
                * (usize::from(distance_lengths[symbol]) + usize::from(DIST_EXTRA[symbol]))
        })
        .sum();
    let dynamic_bits = header_bits + literal_bits + distance_bits;
    let stored_bits = raw.len() * 8 + raw.len().div_ceil(u16::MAX as usize).max(1) * 48;
    if stored_bits < dynamic_bits {
        write_stored(writer, raw, last);
        return;
    }

    writer.put(u32::from(last), 1);
    writer.put(2, 2);
    writer.put((literal_count - 257) as u32, 5);
    writer.put((distance_count - 1) as u32, 5);
    writer.put((code_length_count - 4) as u32, 4);
    for &symbol in &CODE_LENGTH_ORDER[..code_length_count] {
        writer.put(u32::from(code_length_lengths[symbol]), 3);
    }

    let code_length_codes = canonical_codes(&code_length_lengths);
    for code in &length_codes {
        writer.put_code(
            code_length_codes[code.symbol],
            code_length_lengths[code.symbol],
        );
        writer.put(code.extra, code.extra_bits);
    }

    let literal_codes = canonical_codes(&literal_lengths);
    let distance_codes = canonical_codes(&distance_lengths);
    for item in items {
        match *item {
            Item::Literal(byte) => {
                let symbol = usize::from(byte);
                writer.put_code(literal_codes[symbol], literal_lengths[symbol]);
            }
            Item::Match { length, distance } => {
                let length = usize::from(length);
                let symbol = length_symbol(length);
                writer.put_code(literal_codes[symbol], literal_lengths[symbol]);
                let index = symbol - 257;
                writer.put(
                    (length - usize::from(LENGTH_BASE[index])) as u32,
                    LENGTH_EXTRA[index],
                );

                let distance = usize::from(distance);
                let symbol = distance_symbol(distance);
                writer.put_code(distance_codes[symbol], distance_lengths[symbol]);
                writer.put(
                    (distance - usize::from(DIST_BASE[symbol])) as u32,
                    DIST_EXTRA[symbol],
                );
            }
        }
    }
    writer.put_code(literal_codes[END_OF_BLOCK], literal_lengths[END_OF_BLOCK]);
}
