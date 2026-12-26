//! The ZIP container Weirpacks are stored in, read and written natively.
//!
//! Only what Weirpacks need is supported: stored and DEFLATE compressed entries without
//! encryption or ZIP64. Reading lists the entries without decoding them; an entry is decoded
//! only when its data is asked for, which charges its declared size to a budget first and
//! verifies its CRC-32. Writing refuses what reading would refuse.

use std::fmt;

use harper_deflate::Level;

/// The largest uncompressed entry accepted, which guards against decompression bombs.
pub const MAX_ENTRY_SIZE: usize = 64 * 1024 * 1024;

/// The most uncompressed data decoded from one archive, all entries together.
pub const MAX_TOTAL_SIZE: usize = 256 * 1024 * 1024;

/// The most entries an archive can hold without ZIP64, which reserves a count of 65,535.
pub const MAX_ENTRIES: usize = u16::MAX as usize - 1;

const LOCAL_HEADER: u32 = 0x0403_4b50;
const CENTRAL_HEADER: u32 = 0x0201_4b50;
const END_OF_CENTRAL_DIRECTORY: u32 = 0x0605_4b50;
const END_RECORD_SIZE: usize = 22;
const CENTRAL_HEADER_SIZE: usize = 46;
const LOCAL_HEADER_SIZE: usize = 30;

const METHOD_STORED: u16 = 0;
const METHOD_DEFLATED: u16 = 8;
const FLAG_ENCRYPTED: u16 = 1;
const FLAG_UTF8_NAME: u16 = 1 << 11;

/// 1980-01-01 00:00, the earliest MS-DOS date, so written archives do not depend on the clock.
const DOS_DATE: u16 = (1 << 5) | 1;
const DOS_TIME: u16 = 0;

/// The upper half of code page 437, the encoding of names without the UTF-8 flag.
const CP437_HIGH: [char; 128] = [
    'Ç', 'ü', 'é', 'â', 'ä', 'à', 'å', 'ç', 'ê', 'ë', 'è', 'ï', 'î', 'ì', 'Ä', 'Å', //
    'É', 'æ', 'Æ', 'ô', 'ö', 'ò', 'û', 'ù', 'ÿ', 'Ö', 'Ü', '¢', '£', '¥', '₧', 'ƒ', //
    'á', 'í', 'ó', 'ú', 'ñ', 'Ñ', 'ª', 'º', '¿', '⌐', '¬', '½', '¼', '¡', '«', '»', //
    '░', '▒', '▓', '│', '┤', '╡', '╢', '╖', '╕', '╣', '║', '╗', '╝', '╜', '╛', '┐', //
    '└', '┴', '┬', '├', '─', '┼', '╞', '╟', '╚', '╔', '╩', '╦', '╠', '═', '╬', '╧', //
    '╨', '╤', '╥', '╙', '╘', '╒', '╓', '╫', '╪', '┘', '┌', '█', '▄', '▌', '▐', '▀', //
    'α', 'ß', 'Γ', 'π', 'Σ', 'σ', 'µ', 'τ', 'Φ', 'Θ', 'Ω', 'δ', '∞', 'φ', 'ε', '∩', //
    '≡', '±', '≥', '≤', '⌠', '⌡', '÷', '≈', '°', '∙', '·', '√', 'ⁿ', '²', '■', '\u{a0}',
];

/// Why an archive could not be read or written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArchiveError {
    /// No end of central directory record was found.
    NotAnArchive,
    /// A record runs past the end of the data or has the wrong signature.
    Corrupt(&'static str),
    /// The archive spans several disks or needs ZIP64.
    Unsupported(&'static str),
    /// An entry uses a compression method other than stored or DEFLATE.
    UnsupportedMethod(u16),
    /// An entry is encrypted.
    Encrypted(String),
    /// An entry's data does not match its CRC-32 or size.
    ChecksumMismatch(String),
    /// An entry is larger than [`MAX_ENTRY_SIZE`].
    EntryTooLarge(String),
    /// The entries together are larger than [`MAX_TOTAL_SIZE`].
    TooLarge,
    /// There are more than [`MAX_ENTRIES`] entries.
    TooManyEntries,
    /// An entry's DEFLATE data is invalid.
    Deflate(harper_deflate::Error),
}

impl fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAnArchive => write!(f, "the data is not a ZIP archive"),
            Self::Corrupt(what) => write!(f, "the archive is corrupt: {what}"),
            Self::Unsupported(what) => write!(f, "the archive uses an unsupported feature: {what}"),
            Self::UnsupportedMethod(method) => {
                write!(f, "an entry uses unsupported compression method {method}")
            }
            Self::Encrypted(name) => write!(f, "the entry '{name}' is encrypted"),
            Self::ChecksumMismatch(name) => {
                write!(f, "the entry '{name}' does not match its checksum or size")
            }
            Self::EntryTooLarge(name) => write!(
                f,
                "the entry '{name}' is larger than {} MiB",
                MAX_ENTRY_SIZE >> 20
            ),
            Self::TooLarge => write!(
                f,
                "the entries are larger than {} MiB together",
                MAX_TOTAL_SIZE >> 20
            ),
            Self::TooManyEntries => write!(f, "there are more than {MAX_ENTRIES} entries"),
            Self::Deflate(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for ArchiveError {}

/// One file listed in an archive, not yet decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry<'a> {
    pub name: String,
    method: u16,
    crc: u32,
    size: u32,
    raw: &'a [u8],
}

impl Entry<'_> {
    pub fn is_dir(&self) -> bool {
        self.name.ends_with('/')
    }

    /// Decodes the entry and verifies it, after charging its declared size to `budget`.
    pub fn data(&self, budget: &mut usize) -> Result<Vec<u8>, ArchiveError> {
        let size = self.size as usize;
        if size > MAX_ENTRY_SIZE {
            return Err(ArchiveError::EntryTooLarge(self.name.clone()));
        }
        *budget = budget.checked_sub(size).ok_or(ArchiveError::TooLarge)?;

        let data = match self.method {
            METHOD_STORED if self.raw.len() != size => {
                return Err(ArchiveError::ChecksumMismatch(self.name.clone()));
            }
            METHOD_STORED => self.raw.to_vec(),
            METHOD_DEFLATED => {
                harper_deflate::inflate_limited(self.raw, size).map_err(|error| match error {
                    harper_deflate::Error::OutputTooLarge => {
                        ArchiveError::ChecksumMismatch(self.name.clone())
                    }
                    other => ArchiveError::Deflate(other),
                })?
            }
            other => return Err(ArchiveError::UnsupportedMethod(other)),
        };
        if data.len() != size || harper_deflate::crc32(&data) != self.crc {
            return Err(ArchiveError::ChecksumMismatch(self.name.clone()));
        }
        Ok(data)
    }
}

/// The `N` bytes from `at` on. An archive's own offsets come here, so `at` can be any number.
fn bytes_at<const N: usize>(bytes: &[u8], at: usize) -> Result<[u8; N], ArchiveError> {
    bytes
        .get(at..)
        .and_then(|rest| rest.first_chunk())
        .copied()
        .ok_or(ArchiveError::Corrupt("a record is cut short"))
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16, ArchiveError> {
    bytes_at(bytes, at).map(u16::from_le_bytes)
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, ArchiveError> {
    bytes_at(bytes, at).map(u32::from_le_bytes)
}

fn slice_at(bytes: &[u8], at: usize, len: usize) -> Result<&[u8], ArchiveError> {
    at.checked_add(len)
        .and_then(|end| bytes.get(at..end))
        .ok_or(ArchiveError::Corrupt(
            "a record points past the end of the data",
        ))
}

/// Finds the end of central directory record, which may be followed by a comment.
fn find_end_record(bytes: &[u8]) -> Result<usize, ArchiveError> {
    if bytes.len() < END_RECORD_SIZE {
        return Err(ArchiveError::NotAnArchive);
    }
    let latest = bytes.len() - END_RECORD_SIZE;
    let earliest = latest.saturating_sub(u16::MAX as usize);
    (earliest..=latest)
        .rev()
        .find(|&at| {
            u32_at(bytes, at) == Ok(END_OF_CENTRAL_DIRECTORY)
                && u16_at(bytes, at + 20)
                    .is_ok_and(|comment| at + END_RECORD_SIZE + comment as usize == bytes.len())
        })
        .ok_or(ArchiveError::NotAnArchive)
}

fn decode_name(raw: &[u8], flags: u16) -> String {
    if flags & FLAG_UTF8_NAME != 0 {
        String::from_utf8_lossy(raw).into_owned()
    } else {
        raw.iter()
            .map(|&b| {
                if b.is_ascii() {
                    b as char
                } else {
                    CP437_HIGH[usize::from(b - 0x80)]
                }
            })
            .collect()
    }
}

/// Lists every entry of an archive, in central directory order, without decoding any.
pub fn read(bytes: &[u8]) -> Result<Vec<Entry<'_>>, ArchiveError> {
    let end = find_end_record(bytes)?;
    if u16_at(bytes, end + 4)? != 0 || u16_at(bytes, end + 6)? != 0 {
        return Err(ArchiveError::Unsupported("several disks"));
    }
    let count = u16_at(bytes, end + 10)?;
    let directory_size = u32_at(bytes, end + 12)?;
    let directory_offset = u32_at(bytes, end + 16)?;
    if count == u16::MAX || directory_size == u32::MAX || directory_offset == u32::MAX {
        return Err(ArchiveError::Unsupported("ZIP64"));
    }

    let mut entries = Vec::with_capacity(usize::from(count));
    let mut at = directory_offset as usize;
    for _ in 0..count {
        if u32_at(bytes, at)? != CENTRAL_HEADER {
            return Err(ArchiveError::Corrupt(
                "a central directory header is missing",
            ));
        }
        let flags = u16_at(bytes, at + 8)?;
        let method = u16_at(bytes, at + 10)?;
        let crc = u32_at(bytes, at + 16)?;
        let compressed_size = u32_at(bytes, at + 20)?;
        let size = u32_at(bytes, at + 24)?;
        let name_len = usize::from(u16_at(bytes, at + 28)?);
        let extra_len = usize::from(u16_at(bytes, at + 30)?);
        let comment_len = usize::from(u16_at(bytes, at + 32)?);
        let local_offset = u32_at(bytes, at + 42)?;
        let name = decode_name(slice_at(bytes, at + CENTRAL_HEADER_SIZE, name_len)?, flags);
        at += CENTRAL_HEADER_SIZE + name_len + extra_len + comment_len;

        if compressed_size == u32::MAX || size == u32::MAX || local_offset == u32::MAX {
            return Err(ArchiveError::Unsupported("ZIP64"));
        }
        if flags & FLAG_ENCRYPTED != 0 {
            return Err(ArchiveError::Encrypted(name));
        }
        if method != METHOD_STORED && method != METHOD_DEFLATED {
            return Err(ArchiveError::UnsupportedMethod(method));
        }

        let local = local_offset as usize;
        if u32_at(bytes, local)? != LOCAL_HEADER {
            return Err(ArchiveError::Corrupt("a local file header is missing"));
        }
        let local_name_len = usize::from(u16_at(bytes, local + 26)?);
        let local_extra_len = usize::from(u16_at(bytes, local + 28)?);
        let data_start = local + LOCAL_HEADER_SIZE + local_name_len + local_extra_len;
        let raw = slice_at(bytes, data_start, compressed_size as usize)?;

        entries.push(Entry {
            name,
            method,
            crc,
            size,
            raw,
        });
    }
    Ok(entries)
}

fn push_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

/// Writes files into an archive, DEFLATE compressed, with fixed timestamps.
///
/// Refuses what [`read`] and [`Entry::data`] would refuse: an entry over [`MAX_ENTRY_SIZE`],
/// entries over [`MAX_TOTAL_SIZE`] together, more than [`MAX_ENTRIES`] entries, and anything
/// that would need ZIP64.
pub fn write<'a>(
    files: impl IntoIterator<Item = (&'a str, &'a [u8])>,
) -> Result<Vec<u8>, ArchiveError> {
    let files: Vec<(&str, &[u8])> = files.into_iter().collect();
    if files.len() > MAX_ENTRIES {
        return Err(ArchiveError::TooManyEntries);
    }
    let mut total = 0usize;
    for (name, data) in &files {
        if data.len() > MAX_ENTRY_SIZE {
            return Err(ArchiveError::EntryTooLarge(name.to_string()));
        }
        total += data.len();
        if total > MAX_TOTAL_SIZE {
            return Err(ArchiveError::TooLarge);
        }
        if name.len() > usize::from(u16::MAX) {
            return Err(ArchiveError::Unsupported("a file name over 65,535 bytes"));
        }
    }

    let zip64 = ArchiveError::Unsupported("ZIP64");
    let mut out = Vec::new();
    let mut directory = Vec::new();
    let mut count: u16 = 0;

    for (name, data) in files {
        let name_len = name.len() as u16;
        let packed = harper_deflate::deflate(data, Level::Best);
        let (method, body) = if packed.len() < data.len() {
            (METHOD_DEFLATED, packed.as_slice())
        } else {
            (METHOD_STORED, data)
        };
        let crc = harper_deflate::crc32(data);
        let offset = u32::try_from(out.len()).map_err(|_| zip64.clone())?;
        let size = u32::try_from(data.len()).map_err(|_| zip64.clone())?;
        let body_len = u32::try_from(body.len()).map_err(|_| zip64.clone())?;

        // Local file header.
        push_u32(&mut out, LOCAL_HEADER);
        push_u16(&mut out, 20); // version needed: 2.0, for DEFLATE
        push_u16(&mut out, FLAG_UTF8_NAME);
        push_u16(&mut out, method);
        push_u16(&mut out, DOS_TIME);
        push_u16(&mut out, DOS_DATE);
        push_u32(&mut out, crc);
        push_u32(&mut out, body_len);
        push_u32(&mut out, size);
        push_u16(&mut out, name_len);
        push_u16(&mut out, 0); // extra field length
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(body);

        // Central directory header.
        push_u32(&mut directory, CENTRAL_HEADER);
        push_u16(&mut directory, 20); // version made by: 2.0, MS-DOS attributes
        push_u16(&mut directory, 20);
        push_u16(&mut directory, FLAG_UTF8_NAME);
        push_u16(&mut directory, method);
        push_u16(&mut directory, DOS_TIME);
        push_u16(&mut directory, DOS_DATE);
        push_u32(&mut directory, crc);
        push_u32(&mut directory, body_len);
        push_u32(&mut directory, size);
        push_u16(&mut directory, name_len);
        push_u16(&mut directory, 0); // extra field length
        push_u16(&mut directory, 0); // comment length
        push_u16(&mut directory, 0); // disk number
        push_u16(&mut directory, 0); // internal attributes
        push_u32(&mut directory, 0); // external attributes
        push_u32(&mut directory, offset);
        directory.extend_from_slice(name.as_bytes());

        count += 1;
    }

    let directory_offset = u32::try_from(out.len()).map_err(|_| zip64.clone())?;
    let directory_size = u32::try_from(directory.len()).map_err(|_| zip64.clone())?;
    if directory_offset == u32::MAX || directory_size == u32::MAX {
        return Err(zip64);
    }
    out.extend_from_slice(&directory);

    push_u32(&mut out, END_OF_CENTRAL_DIRECTORY);
    push_u16(&mut out, 0); // this disk
    push_u16(&mut out, 0); // disk with the central directory
    push_u16(&mut out, count);
    push_u16(&mut out, count);
    push_u32(&mut out, directory_size);
    push_u32(&mut out, directory_offset);
    push_u16(&mut out, 0); // comment length
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{
        ArchiveError, CENTRAL_HEADER_SIZE, MAX_ENTRIES, MAX_ENTRY_SIZE, MAX_TOTAL_SIZE, read,
        u16_at, u32_at, write,
    };

    fn decode_all(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, ArchiveError> {
        let mut budget = MAX_TOTAL_SIZE;
        read(bytes)?
            .into_iter()
            .map(|entry| Ok((entry.name.clone(), entry.data(&mut budget)?)))
            .collect()
    }

    #[test]
    fn round_trip() {
        let long = "expr main (a | b)\n".repeat(500);
        let files: Vec<(&str, &[u8])> = vec![
            ("manifest.json", b"{\"author\":\"x\"}"),
            ("rules/Long.weir", long.as_bytes()),
            ("empty.weir", b""),
        ];
        let bytes = write(files.clone()).unwrap();
        let entries = decode_all(&bytes).unwrap();
        assert_eq!(entries.len(), 3);
        for ((name, data), (expected_name, expected_data)) in entries.iter().zip(files) {
            assert_eq!(name, expected_name);
            assert_eq!(data, expected_data);
        }
    }

    #[test]
    fn writing_is_deterministic() {
        let files: Vec<(&str, &[u8])> = vec![("a.weir", b"expr main a")];
        assert_eq!(write(files.clone()), write(files));
    }

    #[test]
    fn garbage_is_not_an_archive() {
        assert_eq!(read(b"not a zip"), Err(ArchiveError::NotAnArchive));
        assert_eq!(read(&[0u8; 100]), Err(ArchiveError::NotAnArchive));
    }

    #[test]
    fn corrupted_data_fails_its_checksum() {
        let mut bytes = write(vec![("a.weir", b"expr main a".as_slice())]).unwrap();
        // The data of the only entry starts after its 30 byte header and 6 byte name.
        bytes[36] ^= 0xff;
        assert!(decode_all(&bytes).is_err());
    }

    #[test]
    fn truncated_archive_is_rejected() {
        let bytes = write(vec![("a.weir", b"expr main a".as_slice())]).unwrap();
        for cut in 0..bytes.len() {
            assert!(decode_all(&bytes[..cut]).is_err(), "cut at {cut}");
        }
    }

    #[test]
    fn records_outside_the_archive_are_corrupt() {
        // On a 32-bit system, the offsets in an archive reach the largest `usize`.
        for at in [3, 5, usize::MAX - 1, usize::MAX] {
            assert!(u16_at(b"PK\x05\x06", at).is_err(), "{at}");
            assert!(u32_at(b"PK\x05\x06", at).is_err(), "{at}");
        }
    }

    /// The offset of the central directory header of the only entry, named `a.weir`.
    fn only_directory_header(bytes: &[u8]) -> usize {
        bytes.len() - 22 - (CENTRAL_HEADER_SIZE + 6)
    }

    #[test]
    fn lying_size_is_rejected() {
        let data = vec![b'a'; 10_000];
        let mut bytes = write(vec![("a.weir", data.as_slice())]).unwrap();
        // Shrink the declared size in the central directory; decompression must stop there.
        let directory = only_directory_header(&bytes);
        bytes[directory + 24..directory + 28].copy_from_slice(&100u32.to_le_bytes());
        assert!(matches!(
            decode_all(&bytes),
            Err(ArchiveError::ChecksumMismatch(_))
        ));
    }

    #[test]
    fn stored_length_must_match_the_declared_size() {
        // Short data is stored, since compressing it saves nothing.
        let mut bytes = write(vec![("a.weir", b"ab".as_slice())]).unwrap();
        let directory = only_directory_header(&bytes);
        bytes[directory + 24..directory + 28].copy_from_slice(&3u32.to_le_bytes());
        assert!(matches!(
            decode_all(&bytes),
            Err(ArchiveError::ChecksumMismatch(_))
        ));
    }

    #[test]
    fn the_budget_is_charged_before_decoding() {
        let data = vec![b'a'; 1000];
        let bytes = write(vec![
            ("a.weir", data.as_slice()),
            ("b.weir", data.as_slice()),
        ])
        .unwrap();
        let entries = read(&bytes).unwrap();
        let mut budget = 1500;
        assert_eq!(entries[0].data(&mut budget).unwrap(), data);
        assert_eq!(budget, 500);
        assert_eq!(entries[1].data(&mut budget), Err(ArchiveError::TooLarge));
    }

    #[test]
    fn listing_does_not_decode() {
        let mut bytes = write(vec![("a.weir", b"expr main a".as_slice())]).unwrap();
        bytes[36] ^= 0xff;
        let entries = read(&bytes).unwrap();
        assert_eq!(entries[0].name, "a.weir");
        let mut budget = MAX_TOTAL_SIZE;
        assert!(entries[0].data(&mut budget).is_err());
    }

    #[test]
    fn names_without_the_utf8_flag_are_code_page_437() {
        let mut bytes = write(vec![("r\u{e9}gle.weir", b"x".as_slice())]).unwrap();
        // Write the name as code page 437 (0x82 is é) and clear the UTF-8 flag in both headers.
        let local_name = 30;
        let directory = bytes.len() - 22 - (CENTRAL_HEADER_SIZE + "r\u{e9}gle.weir".len());
        for header in [0, directory] {
            let flags = if header == 0 { 6 } else { 8 };
            bytes[header + flags..header + flags + 2].copy_from_slice(&0u16.to_le_bytes());
        }
        // The UTF-8 é is two bytes; replace them with 0x82 and a byte the name may hold, then
        // check both names decode the same way.
        for name_at in [local_name, directory + CENTRAL_HEADER_SIZE] {
            bytes[name_at + 1] = 0x82;
            bytes[name_at + 2] = 0xe9;
        }
        let entries = read(&bytes).unwrap();
        assert_eq!(entries[0].name, "r\u{e9}\u{398}gle.weir");
    }

    #[test]
    fn writing_refuses_what_reading_refuses() {
        let big = vec![0u8; MAX_ENTRY_SIZE + 1];
        assert_eq!(
            write(vec![("big.dict", big.as_slice())]),
            Err(ArchiveError::EntryTooLarge("big.dict".to_string()))
        );

        let largest = vec![0u8; MAX_ENTRY_SIZE];
        let files: Vec<(&str, &[u8])> = (0..5).map(|_| ("a.weir", largest.as_slice())).collect();
        assert_eq!(write(files), Err(ArchiveError::TooLarge));

        let names: Vec<String> = (0..=MAX_ENTRIES).map(|i| format!("{i}.weir")).collect();
        let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b""[..])).collect();
        assert_eq!(write(files), Err(ArchiveError::TooManyEntries));
    }

    #[test]
    fn the_most_entries_read_back() {
        let names: Vec<String> = (0..MAX_ENTRIES).map(|i| format!("{i}.weir")).collect();
        let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b""[..])).collect();
        let bytes = write(files).unwrap();
        assert_eq!(read(&bytes).unwrap().len(), MAX_ENTRIES);
    }
}
