//! gzip files, RFC 1952.

use std::io::{self, BufRead, BufReader, Read};

use crate::Error;
use crate::crc32::{crc32, crc32_append};
use crate::deflate::{Level, deflate};
use crate::inflate::{BitReader, Inflater};
use crate::tables::{MAX_MATCH, WINDOW_SIZE};

/// The two bytes that every member starts with, and the number of the DEFLATE method.
const START: [u8; 3] = [0x1f, 0x8b, 8];

// The flags in a member's header.
const HAS_HEADER_CRC: u8 = 1 << 1;
const HAS_EXTRA: u8 = 1 << 2;
const HAS_NAME: u8 = 1 << 3;
const HAS_COMMENT: u8 = 1 << 4;
const RESERVED: u8 = 0b1110_0000;

/// Compresses `data` into a gzip file with one member.
pub fn gzip(data: &[u8], level: Level) -> Vec<u8> {
    let mut out = START.to_vec();
    // No flags, no time, nothing about the compression, and an unknown operating system.
    out.extend([0, 0, 0, 0, 0, 0, 255]);
    out.extend(deflate(data, level));
    out.extend(crc32(data).to_le_bytes());
    out.extend((data.len() as u32).to_le_bytes());
    out
}

/// Decompresses a gzip file while it is read, all of its members one after another.
///
/// In memory it keeps DEFLATE's window of 32 KiB, as much new data and a buffer of the file, so a
/// file can have any size. One that is damaged or cut short gives an error, never only less data.
pub struct GzipReader<R> {
    input: BitReader<BufReader<R>>,
    next: Next,
    inflater: Inflater,
    /// The member's latest data. It starts with what back references can still reach.
    data: Vec<u8>,
    /// Where the data that was not read yet starts.
    unread: usize,
    /// The CRC-32 and the length of all the member's data so far.
    crc: u32,
    length: u32,
    failed: bool,
}

/// What comes next in the file.
enum Next {
    FirstMember,
    /// More of the current member.
    Data,
    /// Another member, or the end of the file.
    MemberOrEnd,
}

impl<R: Read> GzipReader<R> {
    pub fn new(input: R) -> Self {
        Self {
            input: BitReader::new(BufReader::with_capacity(WINDOW_SIZE, input)),
            next: Next::FirstMember,
            inflater: Inflater::default(),
            data: Vec::with_capacity(2 * WINDOW_SIZE + MAX_MATCH),
            unread: 0,
            crc: 0,
            length: 0,
            failed: false,
        }
    }

    /// Goes on to the next part of the file, which can be one without data. Returns false at the
    /// end of the file.
    fn advance(&mut self) -> Result<bool, Error> {
        match self.next {
            Next::FirstMember => self.start_member()?,
            Next::Data => self.decode_data()?,
            Next::MemberOrEnd => {
                if self.input.has_ended()? {
                    return Ok(false);
                }
                self.start_member()?;
            }
        }
        Ok(true)
    }

    fn start_member(&mut self) -> Result<(), Error> {
        read_header(&mut self.input)?;
        self.next = Next::Data;
        self.inflater = Inflater::default();
        self.data.clear();
        self.unread = 0;
        self.crc = 0;
        self.length = 0;
        Ok(())
    }

    fn decode_data(&mut self) -> Result<(), Error> {
        let out_of_reach = self.data.len().saturating_sub(WINDOW_SIZE);
        self.data.drain(..out_of_reach);
        self.unread = self.data.len();

        let enough = self.unread + WINDOW_SIZE;
        let has_ended =
            self.inflater
                .decode(&mut self.input, &mut self.data, enough, usize::MAX)?;
        let decoded = &self.data[self.unread..];
        self.crc = crc32_append(self.crc, decoded);
        self.length = self.length.wrapping_add(decoded.len() as u32);

        if has_ended {
            self.input.align_to_byte();
            if self.input.bits(32)? != self.crc || self.input.bits(32)? != self.length {
                return Err(Error::ChecksumMismatch);
            }
            self.next = Next::MemberOrEnd;
        }
        Ok(())
    }
}

impl<R: Read> Read for GzipReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.failed {
            return Err(io::Error::other("the gzip file could not be read before"));
        }

        while self.unread == self.data.len() && !buf.is_empty() {
            match self.advance() {
                Ok(true) => {}
                Ok(false) => return Ok(0),
                Err(error) => {
                    self.failed = true;
                    let failure = self.input.take_failure();
                    return Err(failure.unwrap_or_else(|| error.into()));
                }
            }
        }

        let unread = &self.data[self.unread..];
        let length = unread.len().min(buf.len());
        buf[..length].copy_from_slice(&unread[..length]);
        self.unread += length;
        Ok(length)
    }
}

/// Reads a member's header, up to its DEFLATE stream.
fn read_header(input: &mut BitReader<impl BufRead>) -> Result<(), Error> {
    let mut crc = 0;
    let mut next_byte = || -> Result<u8, Error> {
        let byte = input.bits(8)? as u8;
        crc = crc32_append(crc, &[byte]);
        Ok(byte)
    };

    for expected in START {
        if next_byte()? != expected {
            return Err(Error::InvalidGzipHeader);
        }
    }
    let flags = next_byte()?;
    if flags & RESERVED != 0 {
        return Err(Error::InvalidGzipHeader);
    }
    // The time, how the compressor worked and the operating system are of no use here.
    for _ in 0..6 {
        next_byte()?;
    }
    if flags & HAS_EXTRA != 0 {
        let length = u16::from_le_bytes([next_byte()?, next_byte()?]);
        for _ in 0..length {
            next_byte()?;
        }
    }
    // The name and the comment each end with a zero.
    for flag in [HAS_NAME, HAS_COMMENT] {
        if flags & flag != 0 {
            while next_byte()? != 0 {}
        }
    }
    if flags & HAS_HEADER_CRC != 0 && input.bits(16)? != crc & 0xffff {
        return Err(Error::InvalidGzipHeader);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::{self, Read};

    use super::{GzipReader, gzip};
    use crate::Level;
    use crate::tables::WINDOW_SIZE;
    use crate::tests::{pseudo_random, text_like};

    const TEXT: &[u8] = b"hello, hello, hello!\n";

    /// `TEXT` as zlib compresses it.
    const PLAIN: [u8; 31] = [
        0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x0a, 0xcb, 0x48, 0xcd, 0xc9, 0xc9,
        0xd7, 0x51, 0xc8, 0x40, 0xa2, 0x14, 0xb9, 0x00, 0x63, 0xe2, 0x9b, 0x7a, 0x15, 0x00, 0x00,
        0x00,
    ];

    /// The same after a header with every optional field: four extra bytes, the name
    /// "hello.txt", the comment "a comment" and a checksum of the header.
    const EVERY_FIELD: [u8; 59] = [
        0x1f, 0x8b, 0x08, 0x1f, 0x78, 0x56, 0x34, 0x12, 0x02, 0x03, 0x04, 0x00, 0x00, 0x01, 0x02,
        0x03, 0x68, 0x65, 0x6c, 0x6c, 0x6f, 0x2e, 0x74, 0x78, 0x74, 0x00, 0x61, 0x20, 0x63, 0x6f,
        0x6d, 0x6d, 0x65, 0x6e, 0x74, 0x00, 0x60, 0x38, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0xd7, 0x51,
        0xc8, 0x40, 0xa2, 0x14, 0xb9, 0x00, 0x63, 0xe2, 0x9b, 0x7a, 0x15, 0x00, 0x00, 0x00,
    ];

    /// `far_apart` as zlib compresses it. It has codes that are too long for the decoder's table, and
    /// back references from nearly a window away.
    const FAR_APART: &[u8] = include_bytes!("../tests/zlib.gz");

    /// The same 32,500 bytes four times. Many of them have values that are each half as frequent as
    /// the one before.
    fn far_apart() -> Vec<u8> {
        let mut part: Vec<u8> = pseudo_random(24_000, 11)
            .as_chunks()
            .0
            .iter()
            .map(|&pair| u16::from_be_bytes(pair).leading_zeros() as u8)
            .collect();
        part.resize(32_500, b'-');
        part.repeat(4)
    }

    fn gunzip(file: impl Read) -> io::Result<Vec<u8>> {
        let mut data = Vec::new();
        GzipReader::new(file).read_to_end(&mut data)?;
        Ok(data)
    }

    /// Gives a file one byte at a time, each after an interruption, then `end`.
    struct Trickle<'a> {
        file: &'a [u8],
        interrupted: bool,
        end: Option<io::ErrorKind>,
    }

    impl<'a> Trickle<'a> {
        fn new(file: &'a [u8], end: Option<io::ErrorKind>) -> Self {
            Self {
                file,
                interrupted: false,
                end,
            }
        }
    }

    impl Read for Trickle<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.interrupted = !self.interrupted;
            if self.interrupted {
                return Err(io::ErrorKind::Interrupted.into());
            }

            match (self.file, self.end) {
                ([], Some(kind)) => Err(kind.into()),
                ([], None) => Ok(0),
                (_, _) => {
                    let length = buf.len().min(1);
                    self.file.read(&mut buf[..length])
                }
            }
        }
    }

    #[test]
    fn reads_files_from_zlib() {
        assert_eq!(gunzip(&PLAIN[..]).unwrap(), TEXT);
        assert_eq!(gunzip(&EVERY_FIELD[..]).unwrap(), TEXT);

        assert!(gunzip(FAR_APART).unwrap() == far_apart());
        assert!(gunzip(Trickle::new(FAR_APART, None)).unwrap() == far_apart());
    }

    #[test]
    fn reads_every_member() {
        let file = [&PLAIN[..], &gzip(b"", Level::Fast), &EVERY_FIELD, &PLAIN].concat();
        assert_eq!(gunzip(&file[..]).unwrap(), TEXT.repeat(3));
    }

    #[test]
    fn reads_what_gzip_writes() {
        for data in [
            Vec::new(),
            b"a".to_vec(),
            vec![0; 1_000_000],
            text_like(300_000),
            // Stored blocks, which are longer than what is decoded at once.
            pseudo_random(200_000, 5),
            // Back references as far as they can go.
            pseudo_random(WINDOW_SIZE, 6).repeat(5),
        ] {
            for level in [Level::Fast, Level::Best] {
                let file = gzip(&data, level);
                assert!(gunzip(&file[..]).unwrap() == data);
                assert!(gunzip(Trickle::new(&file, None)).unwrap() == data);
            }
        }
    }

    #[test]
    fn keeps_little_in_memory() {
        let data = text_like(1_000_000);
        let file = gzip(&data, Level::Fast);
        let mut reader = GzipReader::new(&file[..]);
        let room = reader.data.capacity();

        let mut read = Vec::new();
        let mut buf = [0; 1000];
        loop {
            let length = reader.read(&mut buf).unwrap();
            if length == 0 {
                break;
            }
            read.extend_from_slice(&buf[..length]);
        }

        assert!(read == data);
        assert_eq!(reader.data.capacity(), room);
        assert!(room < 3 * WINDOW_SIZE);
    }

    #[test]
    fn a_file_cut_short_is_an_error() {
        for file in [&PLAIN[..], &EVERY_FIELD] {
            for length in 0..file.len() {
                assert!(gunzip(&file[..length]).is_err(), "{length}");
            }
        }

        let file = gzip(&text_like(300_000), Level::Best);
        let error = gunzip(&file[..file.len() - 1]).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn a_damaged_file_is_an_error() {
        // The header has a checksum of its own, so that every change of a bit is seen.
        for bit in 0..EVERY_FIELD.len() * 8 {
            let mut file = EVERY_FIELD;
            file[bit / 8] ^= 1 << (bit % 8);
            assert!(gunzip(&file[..]).is_err(), "{bit}");
        }

        let file = [&PLAIN[..], b"more"].concat();
        let error = gunzip(&file[..]).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn a_failure_of_the_input_is_passed_on() {
        let kind = io::ErrorKind::PermissionDenied;

        // Also where the file could have ended.
        for file in [&PLAIN[..5], &PLAIN[..15], &PLAIN[..]] {
            let error = gunzip(Trickle::new(file, Some(kind))).unwrap_err();
            assert_eq!(error.kind(), kind);
        }
    }

    #[test]
    fn a_failure_is_not_the_end() {
        let mut reader = GzipReader::new(&PLAIN[..20]);
        let mut buf = [0; 100];

        for _ in 0..3 {
            assert!(reader.read(&mut buf).is_err());
        }
    }
}
