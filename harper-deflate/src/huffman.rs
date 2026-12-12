//! Canonical Huffman codes as RFC 1951 section 3.2.2 defines them.

use crate::Error;

/// The longest code DEFLATE allows.
pub const MAX_BITS: usize = 15;

/// Assigns canonical codes to code lengths. A length of zero means the symbol is unused.
pub fn canonical_codes(lengths: &[u8]) -> Vec<u16> {
    let mut count = [0u16; MAX_BITS + 1];
    for &length in lengths {
        count[usize::from(length)] += 1;
    }
    count[0] = 0;

    let mut next = [0u16; MAX_BITS + 1];
    let mut code = 0u16;
    for bits in 1..=MAX_BITS {
        code = (code + count[bits - 1]) << 1;
        next[bits] = code;
    }

    lengths
        .iter()
        .map(|&length| {
            if length == 0 {
                0
            } else {
                let code = next[usize::from(length)];
                next[usize::from(length)] += 1;
                code
            }
        })
        .collect()
}

/// Reverses the lowest `length` bits of `code`, since DEFLATE packs Huffman codes starting with
/// their most significant bit into a stream read from the least significant bit.
pub fn reverse_bits(code: u16, length: u8) -> u16 {
    code.reverse_bits() >> (16 - u16::from(length))
}

/// A lookup table that decodes one symbol from the next `max_length` bits of the stream.
pub struct DecodeTable {
    /// Each entry holds a symbol in its low 12 bits and its code length above them.
    /// Zero marks a bit pattern no code starts with.
    entries: Vec<u16>,
    max_length: u8,
}

impl DecodeTable {
    /// Builds the table, rejecting lengths that overfill the code space. Incomplete codes are
    /// accepted, because RFC 1951 allows a distance code with a single symbol.
    pub fn new(lengths: &[u8]) -> Result<Self, Error> {
        let max_length = lengths.iter().copied().max().unwrap_or(0);
        if usize::from(max_length) > MAX_BITS {
            return Err(Error::InvalidCodeLengths);
        }

        let mut space: i64 = 1;
        let mut count = [0i64; MAX_BITS + 1];
        for &length in lengths {
            count[usize::from(length)] += 1;
        }
        for &used in &count[1..] {
            space = space * 2 - used;
            if space < 0 {
                return Err(Error::InvalidCodeLengths);
            }
        }

        let size = 1usize << max_length;
        let mut entries = vec![0u16; size.max(1)];
        let codes = canonical_codes(lengths);
        for (symbol, (&length, &code)) in lengths.iter().zip(&codes).enumerate() {
            if length == 0 {
                continue;
            }
            let reversed = usize::from(reverse_bits(code, length));
            let entry = (u16::from(length) << 12) | symbol as u16;
            let step = 1usize << length;
            let mut index = reversed;
            while index < size {
                entries[index] = entry;
                index += step;
            }
        }

        Ok(Self {
            entries,
            max_length,
        })
    }

    /// The number of bits to peek before calling [`Self::decode`].
    pub fn max_length(&self) -> u8 {
        self.max_length
    }

    /// Decodes the symbol that starts the peeked bits, returning it and its code length.
    pub fn decode(&self, peeked: u32) -> Result<(usize, u8), Error> {
        let mask = (1u32 << self.max_length) - 1;
        let entry = self.entries[(peeked & mask) as usize];
        if entry == 0 {
            return Err(Error::InvalidSymbol);
        }
        Ok((usize::from(entry & 0x0fff), (entry >> 12) as u8))
    }
}

/// Builds code lengths no longer than `limit` for the given symbol frequencies.
///
/// Unused symbols get length zero. When fewer than two symbols are used, the result still
/// describes two codes of length one, so every decoder accepts it.
pub fn limited_lengths(frequencies: &[u32], limit: u8) -> Vec<u8> {
    let mut weights: Vec<u64> = frequencies.iter().map(|&f| u64::from(f)).collect();
    loop {
        let lengths = huffman_lengths(&weights);
        if lengths.iter().all(|&length| length <= limit) {
            return pad_to_two_codes(lengths);
        }
        // Flatten the distribution and try again; this always ends, since equal weights give
        // a balanced tree.
        for weight in &mut weights {
            if *weight > 0 {
                *weight = (*weight >> 1) | 1;
            }
        }
    }
}

fn pad_to_two_codes(mut lengths: Vec<u8>) -> Vec<u8> {
    let used = lengths.iter().filter(|&&length| length > 0).count();
    if used >= 2 {
        return lengths;
    }
    for length in lengths.iter_mut() {
        if *length > 0 {
            *length = 1;
        }
    }
    let mut needed = 2 - used;
    for length in lengths.iter_mut() {
        if needed == 0 {
            break;
        }
        if *length == 0 {
            *length = 1;
            needed -= 1;
        }
    }
    lengths
}

/// Plain Huffman code lengths, from repeatedly joining the two lightest trees.
fn huffman_lengths(weights: &[u64]) -> Vec<u8> {
    let mut lengths = vec![0u8; weights.len()];
    let used: Vec<usize> = (0..weights.len()).filter(|&i| weights[i] > 0).collect();
    if used.len() < 2 {
        for &symbol in &used {
            lengths[symbol] = 1;
        }
        return lengths;
    }

    // Nodes: leaves first, then internal nodes. Each remembers its parent.
    let mut node_weight: Vec<u64> = used.iter().map(|&symbol| weights[symbol]).collect();
    let mut parent: Vec<usize> = vec![usize::MAX; used.len()];

    // Two queues of node indices in ascending weight: sorted leaves, and internal nodes, which
    // are created in ascending weight order.
    let mut leaves: Vec<usize> = (0..used.len()).collect();
    leaves.sort_by_key(|&node| (node_weight[node], node));
    let mut leaf_next = 0;
    let mut internal: Vec<usize> = Vec::new();
    let mut internal_next = 0;

    let mut take_lightest = |node_weight: &Vec<u64>, internal: &Vec<usize>| -> usize {
        let leaf = leaves.get(leaf_next).copied();
        let inner = internal.get(internal_next).copied();
        match (leaf, inner) {
            (Some(l), Some(i)) if node_weight[l] <= node_weight[i] => {
                leaf_next += 1;
                l
            }
            (_, Some(i)) => {
                internal_next += 1;
                i
            }
            (Some(l), None) => {
                leaf_next += 1;
                l
            }
            (None, None) => unreachable!("two trees remain while joining"),
        }
    };

    for _ in 1..used.len() {
        let a = take_lightest(&node_weight, &internal);
        let b = take_lightest(&node_weight, &internal);
        let node = node_weight.len();
        node_weight.push(node_weight[a] + node_weight[b]);
        parent.push(usize::MAX);
        parent[a] = node;
        parent[b] = node;
        internal.push(node);
    }

    // Depth of each node: walk from the root (the last node) downwards.
    let mut depth = vec![0u32; node_weight.len()];
    for node in (0..node_weight.len() - 1).rev() {
        depth[node] = depth[parent[node]] + 1;
    }
    for (leaf, &symbol) in used.iter().enumerate() {
        lengths[symbol] = depth[leaf].min(255) as u8;
    }
    lengths
}

#[cfg(test)]
mod tests {
    use super::{DecodeTable, canonical_codes, limited_lengths};

    #[test]
    fn rfc_example_codes() {
        // RFC 1951 section 3.2.2: lengths (3, 3, 3, 3, 3, 2, 4, 4) for A to H.
        let codes = canonical_codes(&[3, 3, 3, 3, 3, 2, 4, 4]);
        assert_eq!(
            codes,
            vec![0b010, 0b011, 0b100, 0b101, 0b110, 0b00, 0b1110, 0b1111]
        );
    }

    #[test]
    fn lengths_respect_the_limit() {
        // Fibonacci weights force a deep tree without a limit.
        let mut weights = vec![1u32, 1];
        while weights.len() < 30 {
            let next = weights[weights.len() - 1] + weights[weights.len() - 2];
            weights.push(next);
        }
        let lengths = limited_lengths(&weights, 15);
        assert!(lengths.iter().all(|&l| (1..=15).contains(&l)));
        assert!(DecodeTable::new(&lengths).is_ok());
        let kraft: f64 = lengths.iter().map(|&l| 0.5f64.powi(l.into())).sum();
        assert!(kraft <= 1.0);
    }

    #[test]
    fn overfull_lengths_are_rejected() {
        assert!(DecodeTable::new(&[1, 1, 1]).is_err());
    }
}
