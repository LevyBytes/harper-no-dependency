//! The ZIP container Weirpacks are stored in, read and written natively.
//!
//! Only what Weirpacks need is supported: stored and DEFLATE compressed entries without
//! encryption or ZIP64. Every read is bounds checked, every entry's CRC-32 is verified and
//! decompression stops at [`MAX_ENTRY_SIZE`].

use std::fmt;

use harper_deflate::Level;

/// The largest uncompressed entry accepted, which guards against decompression bombs.
pub const MAX_ENTRY_SIZE: usize = 64 * 1024 * 1024;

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

/// Why an archive could not be read.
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
    /// An entry decompresses past [`MAX_ENTRY_SIZE`].
    EntryTooLarge(String),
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
            Self::EntryTooLarge(name) => write!(f, "the entry '{name}' is too large"),
            Self::Deflate(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for ArchiveError {}

/// One file read from an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub data: Vec<u8>,
}

impl Entry {
    pub fn is_dir(&self) -> bool {
        self.name.ends_with('/')
    }
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16, ArchiveError> {
    bytes
        .get(at..at + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or(ArchiveError::Corrupt("a record is cut short"))
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, ArchiveError> {
    bytes
        .get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or(ArchiveError::Corrupt("a record is cut short"))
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
    if flags & FLAG_UTF8_NAME != 0 || raw.is_ascii() {
        String::from_utf8_lossy(raw).into_owned()
    } else {
        // Without the UTF-8 flag, names are code page 437; its upper half is mapped through
        // the replacement character, since Weirpack names are ASCII.
        raw.iter()
            .map(|&b| if b.is_ascii() { b as char } else { '\u{FFFD}' })
            .collect()
    }
}

/// Reads every entry of an archive, in central directory order.
pub fn read(bytes: &[u8]) -> Result<Vec<Entry>, ArchiveError> {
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
        if size as usize > MAX_ENTRY_SIZE {
            return Err(ArchiveError::EntryTooLarge(name));
        }

        let local = local_offset as usize;
        if u32_at(bytes, local)? != LOCAL_HEADER {
            return Err(ArchiveError::Corrupt("a local file header is missing"));
        }
        let local_name_len = usize::from(u16_at(bytes, local + 26)?);
        let local_extra_len = usize::from(u16_at(bytes, local + 28)?);
        let data_start = local + LOCAL_HEADER_SIZE + local_name_len + local_extra_len;
        let raw = slice_at(bytes, data_start, compressed_size as usize)?;

        let data = match method {
            METHOD_STORED => raw.to_vec(),
            METHOD_DEFLATED => harper_deflate::inflate_limited(raw, size as usize).map_err(
                |error| match error {
                    harper_deflate::Error::OutputTooLarge => {
                        ArchiveError::ChecksumMismatch(name.clone())
                    }
                    other => ArchiveError::Deflate(other),
                },
            )?,
            other => return Err(ArchiveError::UnsupportedMethod(other)),
        };
        if data.len() != size as usize || harper_deflate::crc32(&data) != crc {
            return Err(ArchiveError::ChecksumMismatch(name));
        }

        entries.push(Entry { name, data });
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
/// Panics if there are more than 65,534 files or the archive passes 4 GiB, which would need
/// ZIP64; Weirpacks are far smaller.
pub fn write<'a>(files: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut directory = Vec::new();
    let mut count: u16 = 0;

    for (name, data) in files {
        let packed = harper_deflate::deflate(data, Level::Best);
        let (method, body) = if packed.len() < data.len() {
            (METHOD_DEFLATED, packed.as_slice())
        } else {
            (METHOD_STORED, data)
        };
        let crc = harper_deflate::crc32(data);
        let offset = u32::try_from(out.len()).expect("Weirpack is under 4 GiB");
        let name_len = u16::try_from(name.len()).expect("Weirpack file names are short");
        let size = u32::try_from(data.len()).expect("Weirpack files are under 4 GiB");
        let body_len = u32::try_from(body.len()).expect("Weirpack files are under 4 GiB");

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

        count = count
            .checked_add(1)
            .expect("Weirpack holds under 65,535 files");
    }

    let directory_offset = u32::try_from(out.len()).expect("Weirpack is under 4 GiB");
    let directory_size = u32::try_from(directory.len()).expect("Weirpack is under 4 GiB");
    out.extend_from_slice(&directory);

    push_u32(&mut out, END_OF_CENTRAL_DIRECTORY);
    push_u16(&mut out, 0); // this disk
    push_u16(&mut out, 0); // disk with the central directory
    push_u16(&mut out, count);
    push_u16(&mut out, count);
    push_u32(&mut out, directory_size);
    push_u32(&mut out, directory_offset);
    push_u16(&mut out, 0); // comment length
    out
}

#[cfg(test)]
mod tests {
    use super::{ArchiveError, read, write};

    #[test]
    fn round_trip() {
        let long = "expr main (a | b)\n".repeat(500);
        let files: Vec<(&str, &[u8])> = vec![
            ("manifest.json", b"{\"author\":\"x\"}"),
            ("rules/Long.weir", long.as_bytes()),
            ("empty.weir", b""),
        ];
        let bytes = write(files.clone());
        let entries = read(&bytes).unwrap();
        assert_eq!(entries.len(), 3);
        for (entry, (name, data)) in entries.iter().zip(files) {
            assert_eq!(entry.name, name);
            assert_eq!(entry.data, data);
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
        let mut bytes = write(vec![("a.weir", b"expr main a".as_slice())]);
        // The data of the only entry starts after its 30 byte header and 6 byte name.
        bytes[36] ^= 0xff;
        assert!(read(&bytes).is_err());
    }

    #[test]
    fn truncated_archive_is_rejected() {
        let bytes = write(vec![("a.weir", b"expr main a".as_slice())]);
        for cut in 0..bytes.len() {
            assert!(read(&bytes[..cut]).is_err(), "cut at {cut}");
        }
    }

    #[test]
    fn lying_size_is_rejected() {
        let data = vec![b'a'; 10_000];
        let mut bytes = write(vec![("a.weir", data.as_slice())]);
        // Shrink the declared size in the central directory; decompression must stop there.
        let directory = bytes.len() - 22 - (46 + 6);
        bytes[directory + 24..directory + 28].copy_from_slice(&100u32.to_le_bytes());
        assert!(matches!(
            read(&bytes),
            Err(ArchiveError::ChecksumMismatch(_))
        ));
    }
}
