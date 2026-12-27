//! Raw DEFLATE (RFC 1951) and gzip (RFC 1952) compression and decompression, and the CRC-32
//! checksum used by gzip files and ZIP archives, written for Harper with no dependencies.

mod crc32;
mod deflate;
mod error;
mod gzip;
mod huffman;
mod inflate;
mod tables;

pub use crc32::crc32;
pub use deflate::{Level, deflate};
pub use error::Error;
pub use gzip::{GzipReader, gzip};
pub use inflate::{inflate, inflate_limited};

#[cfg(test)]
mod tests {
    use super::{Error, Level, crc32, deflate, inflate};

    /// A small deterministic generator so the tests need no dependency.
    pub fn pseudo_random(len: usize, seed: u64) -> Vec<u8> {
        let mut state = seed.max(1);
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state >> 32) as u8
            })
            .collect()
    }

    pub fn text_like(len: usize) -> Vec<u8> {
        let words = [
            "the ",
            "quick ",
            "brown ",
            "fox ",
            "jumps ",
            "over ",
            "lazy ",
            "dog, ",
            "harper ",
            "checks ",
            "grammar.\n",
        ];
        let noise = pseudo_random(len, 7);
        let mut out = Vec::with_capacity(len);
        let mut i = 0;
        while out.len() < len {
            out.extend_from_slice(words[noise[i % noise.len()] as usize % words.len()].as_bytes());
            i += 1;
        }
        out.truncate(len);
        out
    }

    fn round_trip(data: &[u8]) {
        for level in [Level::Fast, Level::Best] {
            let packed = deflate(data, level);
            let unpacked = inflate(&packed).expect("own output inflates");
            assert_eq!(unpacked, data, "round trip at {level:?}");
        }
    }

    #[test]
    fn empty_input() {
        round_trip(&[]);
    }

    #[test]
    fn single_byte() {
        round_trip(b"a");
    }

    #[test]
    fn one_repeated_byte() {
        round_trip(&vec![b'z'; 100_000]);
    }

    #[test]
    fn random_bytes() {
        round_trip(&pseudo_random(200_000, 42));
    }

    #[test]
    fn text_compresses() {
        let data = text_like(300_000);
        round_trip(&data);
        assert!(deflate(&data, Level::Best).len() < data.len() / 3);
    }

    #[test]
    fn every_length_and_distance() {
        let mut data = pseudo_random(70_000, 3);
        for len in 3..=258 {
            let start = data.len() - (len * 97 % 30_000) - len;
            let copy: Vec<u8> = data[start..start + len].to_vec();
            data.extend_from_slice(&copy);
            data.push(len as u8);
        }
        round_trip(&data);
    }

    #[test]
    fn stored_block() {
        // BFINAL=1, BTYPE=00, LEN=5, NLEN=!5, then the bytes.
        let stream = [0x01, 0x05, 0x00, 0xfa, 0xff, b'h', b'e', b'l', b'l', b'o'];
        assert_eq!(inflate(&stream).unwrap(), b"hello");
    }

    #[test]
    fn fixed_block_with_back_reference() {
        // Built by hand from RFC 1951 section 3.2.6: literals "ab", then length 4 distance 2,
        // then the end of block, in one final fixed Huffman block.
        let stream = [0x4b, 0x4c, 0x02, 0x41, 0x00];
        assert_eq!(inflate(&stream).unwrap(), b"ababab");
    }

    #[test]
    fn dynamic_block_with_an_incomplete_code() {
        // One final dynamic block each, with the verdict zlib 1.3.1 has on it.
        let end_code_of_one_bit = [
            0x05, 0xe0, 0x81, 0x08, 0x00, 0x00, 0x00, 0x00, 0x20, 0xf8, 0x5b, 0x1f,
        ];
        assert_eq!(inflate(&end_code_of_one_bit).unwrap(), b"");
        let distance_of_one_bit = [
            0x05, 0xe0, 0x81, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0xb4, 0xfa, 0x9f, 0x40,
        ];
        assert_eq!(inflate(&distance_of_one_bit).unwrap(), b"a");

        let end_code_of_two_bits = [
            0x05, 0xe0, 0x81, 0x08, 0x00, 0x00, 0x00, 0x80, 0x00, 0xf8, 0x5b, 0x1f,
        ];
        let distance_of_two_bits = [
            0x05, 0xe0, 0x81, 0x00, 0x00, 0x00, 0x00, 0x80, 0x20, 0xb0, 0xe6, 0x2f, 0xd1, 0x02,
        ];
        let incomplete_code_lengths = [
            0x05, 0xe0, 0x81, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0xb0, 0xe6, 0x2f, 0x51, 0x02,
        ];
        for stream in [
            &end_code_of_two_bits[..],
            &distance_of_two_bits,
            &incomplete_code_lengths,
        ] {
            assert_eq!(inflate(stream), Err(Error::InvalidCodeLengths));
        }
    }

    #[test]
    fn fixed_block_with_an_unused_distance() {
        // The literal "a", then length 3 with distance code 30, which stands for nothing.
        let stream = [0x4b, 0x04, 0x3e, 0x00];
        assert_eq!(inflate(&stream), Err(Error::InvalidSymbol));
    }

    #[test]
    fn truncated_stream_is_an_error() {
        let packed = deflate(&text_like(10_000), Level::Best);
        assert!(inflate(&packed[..packed.len() / 2]).is_err());
    }

    #[test]
    fn bad_block_type_is_an_error() {
        assert!(inflate(&[0x07]).is_err());
    }

    #[test]
    fn limit_stops_large_output() {
        let packed = deflate(&vec![0u8; 1_000_000], Level::Best);
        assert_eq!(
            super::inflate_limited(&packed, 999_999),
            Err(super::Error::OutputTooLarge)
        );
        assert_eq!(
            super::inflate_limited(&packed, 1_000_000).unwrap().len(),
            1_000_000
        );
    }

    #[test]
    fn crc32_check_value() {
        // The standard check value for CRC-32 (ISO-HDLC).
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32(b""), 0);
    }
}
