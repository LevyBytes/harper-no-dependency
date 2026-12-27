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

/// The extra field with an entry's name in UTF-8, from programs that write the name itself in the
/// encoding of their system.
const UNICODE_PATH: u16 = 0x7075;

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

/// The name in a Unicode Path field, if there is one for the name with this CRC-32. The field holds
/// that of the name it was written for, so it does not count once another program has changed only the
/// name. An entry can hold thousands of these fields, so the checksum comes from outside.
fn unicode_path(name_crc: u32, mut extra: &[u8]) -> Option<String> {
    while let Some((header, rest)) = extra.split_first_chunk::<4>() {
        let size = usize::from(u16::from_le_bytes([header[2], header[3]]));
        let (field, others) = rest.split_at_checked(size)?;
        if u16::from_le_bytes([header[0], header[1]]) == UNICODE_PATH
            && let Some(([1, crc @ ..], name)) = field.split_first_chunk::<5>()
            && u32::from_le_bytes(*crc) == name_crc
        {
            return String::from_utf8(name.to_vec()).ok();
        }
        extra = others;
    }
    None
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

    // The headers have to fill the directory the end record declares, which comes before it.
    let directory_end = (directory_offset as usize)
        .checked_add(directory_size as usize)
        .filter(|&directory_end| directory_end <= end)
        .ok_or(ArchiveError::Corrupt(
            "the central directory is not before its end record",
        ))?;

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
        let raw_name = slice_at(bytes, at + CENTRAL_HEADER_SIZE, name_len)?;
        let extra = slice_at(bytes, at + CENTRAL_HEADER_SIZE + name_len, extra_len)?;
        let name = unicode_path(harper_deflate::crc32(raw_name), extra)
            .unwrap_or_else(|| decode_name(raw_name, flags));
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
    if at != directory_end {
        return Err(ArchiveError::Corrupt(
            "the central directory does not have its declared size",
        ));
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
    fn the_directory_has_its_declared_size() {
        let files: Vec<(&str, &[u8])> = vec![("a.weir", b"expr main a"), ("b.weir", b"")];
        let bytes = write(files).unwrap();
        let (count, size, offset) = (10, 12, 16);
        let end = bytes.len() - 22;
        let declared = u32_at(&bytes, end + size).unwrap();
        let with = |field: usize, value: &[u8]| {
            let mut bytes = bytes.clone();
            bytes[end + field..end + field + value.len()].copy_from_slice(value);
            read(&bytes).map(|entries| entries.len())
        };
        assert_eq!(with(size, &declared.to_le_bytes()), Ok(2));

        // No size, one that cuts a header or its name off, one header, and one more byte.
        for wrong in [
            0,
            1,
            45,
            46,
            51,
            52,
            declared - 1,
            declared + 1,
            u32::MAX - 1,
        ] {
            let read = with(size, &wrong.to_le_bytes());
            assert!(matches!(read, Err(ArchiveError::Corrupt(_))), "{wrong}");
        }
        // Fewer entries than the directory holds, and more.
        for wrong in [0u16, 1, 3] {
            let read = with(count, &wrong.to_le_bytes());
            assert!(matches!(read, Err(ArchiveError::Corrupt(_))), "{wrong}");
        }
        // The directory at the end record, and after the archive.
        for wrong in [end as u32, u32::MAX - 1] {
            let read = with(offset, &wrong.to_le_bytes());
            assert!(matches!(read, Err(ArchiveError::Corrupt(_))), "{wrong}");
        }

        // The comment of the last entry, over the end record.
        let mut overlapping = bytes.clone();
        overlapping[only_directory_header(&bytes) + 32] = 22;
        overlapping[end + size] += 22;
        assert!(matches!(read(&overlapping), Err(ArchiveError::Corrupt(_))));

        // An archive without entries has an empty directory.
        let empty = write(Vec::<(&str, &[u8])>::new()).unwrap();
        assert_eq!(read(&empty), Ok(vec![]));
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

    /// An archive whose only entry is empty and has this name, without the UTF-8 flag, and this
    /// extra field in the central directory.
    fn with_extra_field(name: &[u8], extra: &[u8]) -> Vec<u8> {
        let placeholder = "x".repeat(name.len());
        let mut bytes = write(vec![(placeholder.as_str(), b"".as_slice())]).unwrap();
        let end = bytes.len() - 22;
        let directory = end - CENTRAL_HEADER_SIZE - name.len();
        for (header, flags, name_at) in [(0, 6, 30), (directory, 8, CENTRAL_HEADER_SIZE)] {
            bytes[header + flags..header + flags + 2].fill(0);
            bytes[header + name_at..header + name_at + name.len()].copy_from_slice(name);
        }
        bytes[directory + 30] = extra.len() as u8;
        bytes[end + 12] += extra.len() as u8;
        bytes.splice(end..end, extra.iter().copied());
        bytes
    }

    #[test]
    fn unicode_path_fields_name_their_entry() {
        let utf8 = "Caf\u{e9}.weir";
        let raw = b"Caf\x82.weir";
        let field = |version: u8, named: &[u8], name: &[u8]| {
            let mut field = vec![0x75, 0x70, 5 + name.len() as u8, 0, version];
            field.extend(harper_deflate::crc32(named).to_le_bytes());
            field.extend(name);
            field
        };
        let other = [0x99, 0x99, 2, 0, 1, 2];
        let name = |raw: &[u8], extra: &[u8]| {
            let bytes = with_extra_field(raw, extra);
            read(&bytes).unwrap()[0].name.clone()
        };

        // Some programs write UTF-8 without saying so, and only the field does.
        let without_flag = utf8.as_bytes();
        assert_eq!(name(without_flag, b""), "Caf\u{251c}\u{2310}.weir");
        let valid = field(1, without_flag, without_flag);
        assert_eq!(name(without_flag, &valid), utf8);
        let after_another = [&other, field(1, raw, b"b.weir").as_slice()].concat();
        assert_eq!(name(raw, &after_another), "b.weir");

        // A field for another name, of another version, that is not UTF-8, or cut short.
        for extra in [
            field(1, b"a.weir", b"b.weir"),
            field(2, raw, b"b.weir"),
            field(1, raw, b"\xff.weir"),
            field(1, raw, b"b.weir")[..9].to_vec(),
            vec![0x75, 0x70, 3, 0, 1, 2, 3],
            vec![0x75],
        ] {
            assert_eq!(name(raw, &extra), utf8, "{extra:?}");
        }
    }

    #[test]
    fn a_name_has_one_checksum_for_all_its_fields() {
        // Fields for another name, as many as an entry can hold. With a checksum for each of them,
        // these entries take minutes.
        let field = [0x75, 0x70, 5, 0, 1, 0, 0, 0, 0];
        let name = vec![b'a'; usize::from(u16::MAX)];
        let extra = field.repeat(name.len() / field.len());
        let count = 500u16;

        let bytes = write(vec![("x", b"".as_slice())]).unwrap();
        let (files, end) = bytes.split_at(bytes.len() - 22);
        let (files, header) = files.split_at(files.len() - CENTRAL_HEADER_SIZE - 1);
        let mut header = header[..CENTRAL_HEADER_SIZE].to_vec();
        header[28..30].copy_from_slice(&(name.len() as u16).to_le_bytes());
        header[30..32].copy_from_slice(&(extra.len() as u16).to_le_bytes());
        let directory = [header, name, extra].concat().repeat(count.into());
        let mut end = end.to_vec();
        end[8..10].copy_from_slice(&count.to_le_bytes());
        end[10..12].copy_from_slice(&count.to_le_bytes());
        end[12..16].copy_from_slice(&(directory.len() as u32).to_le_bytes());

        let bytes = [files, &directory, &end].concat();
        let entries = read(&bytes).unwrap();
        assert_eq!(entries.len(), usize::from(count));
        assert!(
            entries
                .iter()
                .all(|e| e.name.len() == usize::from(u16::MAX))
        );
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
