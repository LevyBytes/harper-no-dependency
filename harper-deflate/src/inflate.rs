//! DEFLATE decoding, RFC 1951 section 3.2.

use std::io::{self, BufRead, Read};

use crate::Error;
use crate::huffman::DecodeTable;
use crate::tables::{
    CODE_LENGTH_ORDER, DIST_BASE, DIST_EXTRA, END_OF_BLOCK, LENGTH_BASE, LENGTH_EXTRA,
    fixed_distance_lengths, fixed_literal_lengths,
};

/// Reads bits from the least significant bit of each byte onwards.
pub struct BitReader<R> {
    input: R,
    buffer: u64,
    /// How many bits of `buffer` are valid.
    count: u32,
    /// How many zero bits were added past the end of the input while peeking.
    padding: u32,
    /// Why the input could not be read. It then counts as ended.
    failure: Option<io::Error>,
}

impl<R: BufRead> BitReader<R> {
    pub fn new(input: R) -> Self {
        Self {
            input,
            buffer: 0,
            count: 0,
            padding: 0,
            failure: None,
        }
    }

    /// Makes sure at least 32 bits are buffered, padding with zeros past the end of the input.
    fn refill(&mut self) {
        while self.count <= 56 {
            match self.next_byte() {
                Some(byte) => self.buffer |= u64::from(byte) << self.count,
                None => self.padding += 8,
            }
            self.count += 8;
        }
    }

    /// The next byte of the input, or nothing from its end on.
    fn next_byte(&mut self) -> Option<u8> {
        while self.padding == 0 {
            match self.input.fill_buf() {
                Ok(available) => {
                    let byte = *available.first()?;
                    self.input.consume(1);
                    return Some(byte);
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => {
                    self.failure = Some(error);
                    return None;
                }
            }
        }
        None
    }

    /// Takes the reason why the input could not be read, for the caller of a function that found
    /// the data to end early.
    pub fn take_failure(&mut self) -> Option<io::Error> {
        self.failure.take()
    }

    /// Whether the input ends here, after [`Self::align_to_byte`].
    pub fn has_ended(&mut self) -> Result<bool, Error> {
        self.refill();
        let has_ended = self.count <= self.padding;
        if has_ended && self.failure.is_some() {
            return Err(Error::UnexpectedEnd);
        }
        Ok(has_ended)
    }

    fn peek(&mut self, bits: u8) -> u32 {
        if self.count < u32::from(bits) {
            self.refill();
        }
        (self.buffer & ((1u64 << bits) - 1)) as u32
    }

    /// Consumes bits, failing once the bits consumed run past the real data.
    fn consume(&mut self, bits: u8) -> Result<(), Error> {
        self.buffer >>= bits;
        self.count -= u32::from(bits);
        if self.padding > self.count {
            return Err(Error::UnexpectedEnd);
        }
        Ok(())
    }

    pub fn bits(&mut self, bits: u8) -> Result<u32, Error> {
        if bits == 0 {
            return Ok(0);
        }
        let value = self.peek(bits);
        self.consume(bits)?;
        Ok(value)
    }

    /// Drops the bits left in the current byte.
    pub fn align_to_byte(&mut self) {
        let drop = self.count % 8;
        self.buffer >>= drop;
        self.count -= drop;
    }

    /// Reads whole bytes after [`Self::align_to_byte`].
    fn bytes(&mut self, length: usize, out: &mut Vec<u8>) -> Result<(), Error> {
        // Bytes still in the buffer come first.
        let mut remaining = length;
        while remaining > 0 && self.count >= 8 {
            if self.padding >= self.count {
                return Err(Error::UnexpectedEnd);
            }
            out.push(self.buffer as u8);
            self.buffer >>= 8;
            self.count -= 8;
            remaining -= 1;
        }
        let mut rest = self.input.by_ref().take(remaining as u64);
        match rest.read_to_end(out) {
            Ok(read) if read == remaining => Ok(()),
            Ok(_) => Err(Error::UnexpectedEnd),
            Err(error) => {
                self.failure = Some(error);
                Err(Error::UnexpectedEnd)
            }
        }
    }

    fn decode(&mut self, table: &DecodeTable) -> Result<usize, Error> {
        let peeked = self.peek(table.max_length());
        let (symbol, length) = table.decode(peeked)?;
        self.consume(length)?;
        Ok(symbol)
    }
}

/// Decompresses a raw DEFLATE stream (no zlib or gzip wrapper).
pub fn inflate(data: &[u8]) -> Result<Vec<u8>, Error> {
    inflate_limited(data, usize::MAX)
}

/// Decompresses a raw DEFLATE stream, failing once the output would pass `limit` bytes.
/// Use this for data from outside the program.
pub fn inflate_limited(data: &[u8], limit: usize) -> Result<Vec<u8>, Error> {
    let mut reader = BitReader::new(data);
    let mut out = Vec::with_capacity(data.len().saturating_mul(3).min(limit));

    Inflater::default().decode(&mut reader, &mut out, usize::MAX, limit)?;
    Ok(out)
}

/// The place in a DEFLATE stream where decoding stopped.
#[derive(Default)]
pub struct Inflater {
    block: Block,
    /// Whether the current block is the final one.
    last: bool,
}

#[derive(Default)]
enum Block {
    /// The next block has not started yet.
    #[default]
    Header,
    Stored {
        /// How many of its bytes are still to come.
        remaining: usize,
    },
    Compressed {
        literals: DecodeTable,
        distances: DecodeTable,
    },
}

impl Inflater {
    /// Decodes into `out` until the stream ends or `out` holds at least `enough` bytes, and returns
    /// whether the stream has ended. Fails once `out` would pass `limit` bytes.
    ///
    /// Back references look into `out`, so between calls it must keep the last 32 KiB. The last
    /// match can go past `enough`.
    pub fn decode(
        &mut self,
        reader: &mut BitReader<impl BufRead>,
        out: &mut Vec<u8>,
        enough: usize,
        limit: usize,
    ) -> Result<bool, Error> {
        loop {
            match &mut self.block {
                Block::Header => {
                    if self.last {
                        return Ok(true);
                    }
                    self.last = reader.bits(1)? == 1;
                    self.block = match reader.bits(2)? {
                        0 => Block::Stored {
                            remaining: stored_length(reader, out.len(), limit)?,
                        },
                        1 => Block::Compressed {
                            literals: DecodeTable::new(&fixed_literal_lengths())?,
                            distances: DecodeTable::new(&fixed_distance_lengths())?,
                        },
                        2 => {
                            let (literals, distances) = dynamic_tables(reader)?;
                            Block::Compressed {
                                literals,
                                distances,
                            }
                        }
                        _ => return Err(Error::InvalidBlockType),
                    };
                }
                Block::Stored { remaining } => {
                    let length = enough.saturating_sub(out.len()).min(*remaining);
                    reader.bytes(length, out)?;
                    *remaining -= length;
                    if *remaining > 0 {
                        return Ok(false);
                    }
                    self.block = Block::Header;
                }
                Block::Compressed {
                    literals,
                    distances,
                } => {
                    if !compressed_block(reader, out, literals, distances, enough, limit)? {
                        return Ok(false);
                    }
                    self.block = Block::Header;
                }
            }
        }
    }
}

/// Reads the length of a stored block, which goes after `written` bytes of output.
fn stored_length(
    reader: &mut BitReader<impl BufRead>,
    written: usize,
    limit: usize,
) -> Result<usize, Error> {
    reader.align_to_byte();
    let length = reader.bits(16)?;
    let complement = reader.bits(16)?;
    if length != (!complement & 0xffff) {
        return Err(Error::StoredLengthMismatch);
    }
    if written + length as usize > limit {
        return Err(Error::OutputTooLarge);
    }
    Ok(length as usize)
}

fn dynamic_tables(
    reader: &mut BitReader<impl BufRead>,
) -> Result<(DecodeTable, DecodeTable), Error> {
    let literal_count = reader.bits(5)? as usize + 257;
    let distance_count = reader.bits(5)? as usize + 1;
    let code_length_count = reader.bits(4)? as usize + 4;
    if literal_count > 286 || distance_count > 30 {
        return Err(Error::InvalidCodeLengths);
    }

    let mut code_length_lengths = [0u8; 19];
    for &symbol in &CODE_LENGTH_ORDER[..code_length_count] {
        code_length_lengths[symbol] = reader.bits(3)? as u8;
    }
    let code_length_table = DecodeTable::new(&code_length_lengths)?;

    let total = literal_count + distance_count;
    let mut lengths: Vec<u8> = Vec::with_capacity(total);
    while lengths.len() < total {
        let symbol = reader.decode(&code_length_table)?;
        let (value, repeat) = match symbol {
            0..=15 => (symbol as u8, 1),
            16 => {
                let previous = *lengths.last().ok_or(Error::InvalidCodeLengths)?;
                (previous, 3 + reader.bits(2)? as usize)
            }
            17 => (0, 3 + reader.bits(3)? as usize),
            18 => (0, 11 + reader.bits(7)? as usize),
            _ => return Err(Error::InvalidSymbol),
        };
        if lengths.len() + repeat > total {
            return Err(Error::InvalidCodeLengths);
        }
        lengths.extend(std::iter::repeat_n(value, repeat));
    }

    if lengths[END_OF_BLOCK] == 0 {
        return Err(Error::InvalidCodeLengths);
    }

    let literals = DecodeTable::new(&lengths[..literal_count])?;
    let distances = DecodeTable::new(&lengths[literal_count..])?;
    Ok((literals, distances))
}

/// Decodes until the block ends or `out` holds at least `enough` bytes, and returns whether the
/// block has ended.
fn compressed_block(
    reader: &mut BitReader<impl BufRead>,
    out: &mut Vec<u8>,
    literals: &DecodeTable,
    distances: &DecodeTable,
    enough: usize,
    limit: usize,
) -> Result<bool, Error> {
    while out.len() < enough {
        let symbol = reader.decode(literals)?;
        match symbol {
            0..=255 => {
                if out.len() == limit {
                    return Err(Error::OutputTooLarge);
                }
                out.push(symbol as u8);
            }
            END_OF_BLOCK => return Ok(true),
            257..=285 => {
                let index = symbol - 257;
                let length =
                    usize::from(LENGTH_BASE[index]) + reader.bits(LENGTH_EXTRA[index])? as usize;
                let code = reader.decode(distances)?;
                if code >= DIST_BASE.len() {
                    return Err(Error::InvalidSymbol);
                }
                let distance =
                    usize::from(DIST_BASE[code]) + reader.bits(DIST_EXTRA[code])? as usize;
                if distance > out.len() {
                    return Err(Error::DistanceTooFar);
                }
                if out.len() + length > limit {
                    return Err(Error::OutputTooLarge);
                }
                let start = out.len() - distance;
                if distance >= length {
                    out.extend_from_within(start..start + length);
                } else {
                    // The copy overlaps what it writes, so it repeats a short run.
                    for i in 0..length {
                        out.push(out[start + i]);
                    }
                }
            }
            _ => return Err(Error::InvalidSymbol),
        }
    }
    Ok(false)
}
