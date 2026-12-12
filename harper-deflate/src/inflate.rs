//! DEFLATE decoding, RFC 1951 section 3.2.

use crate::Error;
use crate::huffman::DecodeTable;
use crate::tables::{
    CODE_LENGTH_ORDER, DIST_BASE, DIST_EXTRA, END_OF_BLOCK, LENGTH_BASE, LENGTH_EXTRA,
    fixed_distance_lengths, fixed_literal_lengths,
};

/// Reads bits from the least significant bit of each byte onwards.
struct BitReader<'a> {
    data: &'a [u8],
    /// The next byte to load into `buffer`.
    position: usize,
    buffer: u64,
    /// How many bits of `buffer` are valid.
    count: u32,
    /// How many zero bits were added past the end of `data` while peeking.
    padding: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            position: 0,
            buffer: 0,
            count: 0,
            padding: 0,
        }
    }

    /// Makes sure at least 32 bits are buffered, padding with zeros past the end of the data.
    fn refill(&mut self) {
        while self.count <= 56 {
            let byte = match self.data.get(self.position) {
                Some(&byte) => {
                    self.position += 1;
                    byte
                }
                None => {
                    self.padding += 8;
                    0
                }
            };
            self.buffer |= u64::from(byte) << self.count;
            self.count += 8;
        }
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

    fn bits(&mut self, bits: u8) -> Result<u32, Error> {
        if bits == 0 {
            return Ok(0);
        }
        let value = self.peek(bits);
        self.consume(bits)?;
        Ok(value)
    }

    /// Drops the bits left in the current byte.
    fn align_to_byte(&mut self) {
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
        let end = self.position + remaining;
        let slice = self
            .data
            .get(self.position..end)
            .ok_or(Error::UnexpectedEnd)?;
        out.extend_from_slice(slice);
        self.position = end;
        Ok(())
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

    loop {
        let last = reader.bits(1)? == 1;
        match reader.bits(2)? {
            0 => stored_block(&mut reader, &mut out, limit)?,
            1 => {
                let literals = DecodeTable::new(&fixed_literal_lengths())?;
                let distances = DecodeTable::new(&fixed_distance_lengths())?;
                compressed_block(&mut reader, &mut out, &literals, &distances, limit)?;
            }
            2 => {
                let (literals, distances) = dynamic_tables(&mut reader)?;
                compressed_block(&mut reader, &mut out, &literals, &distances, limit)?;
            }
            _ => return Err(Error::InvalidBlockType),
        }
        if last {
            return Ok(out);
        }
    }
}

fn stored_block(reader: &mut BitReader, out: &mut Vec<u8>, limit: usize) -> Result<(), Error> {
    reader.align_to_byte();
    let length = reader.bits(16)?;
    let complement = reader.bits(16)?;
    if length != (!complement & 0xffff) {
        return Err(Error::StoredLengthMismatch);
    }
    if out.len() + length as usize > limit {
        return Err(Error::OutputTooLarge);
    }
    reader.bytes(length as usize, out)
}

fn dynamic_tables(reader: &mut BitReader) -> Result<(DecodeTable, DecodeTable), Error> {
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

fn compressed_block(
    reader: &mut BitReader,
    out: &mut Vec<u8>,
    literals: &DecodeTable,
    distances: &DecodeTable,
    limit: usize,
) -> Result<(), Error> {
    loop {
        let symbol = reader.decode(literals)?;
        match symbol {
            0..=255 => {
                if out.len() == limit {
                    return Err(Error::OutputTooLarge);
                }
                out.push(symbol as u8);
            }
            END_OF_BLOCK => return Ok(()),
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
}
