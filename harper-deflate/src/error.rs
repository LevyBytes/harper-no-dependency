use std::{fmt, io};

/// Why a DEFLATE stream or a gzip file could not be decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The stream ended before its final block did.
    UnexpectedEnd,
    /// A block header named the reserved block type 3.
    InvalidBlockType,
    /// A stored block's length did not match its one's complement.
    StoredLengthMismatch,
    /// A Huffman code description was not a valid prefix code.
    InvalidCodeLengths,
    /// A code was read that the block's Huffman table does not hold.
    InvalidSymbol,
    /// A back reference pointed before the start of the output.
    DistanceTooFar,
    /// The output grew past the limit the caller set.
    OutputTooLarge,
    /// A member of a gzip file does not start with a valid header.
    InvalidGzipHeader,
    /// A member of a gzip file does not match the checksum or the length at its end.
    ChecksumMismatch,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::UnexpectedEnd => "the DEFLATE stream ended early",
            Self::InvalidBlockType => "the DEFLATE stream names a reserved block type",
            Self::StoredLengthMismatch => "a stored DEFLATE block has a corrupt length",
            Self::InvalidCodeLengths => "a DEFLATE block has invalid Huffman code lengths",
            Self::InvalidSymbol => "a DEFLATE block holds an invalid symbol",
            Self::DistanceTooFar => "a DEFLATE back reference points before the output",
            Self::OutputTooLarge => "the DEFLATE stream decompresses past the size limit",
            Self::InvalidGzipHeader => "the data has an invalid gzip header",
            Self::ChecksumMismatch => "the gzip data does not match its checksum or length",
        };
        f.write_str(text)
    }
}

impl std::error::Error for Error {}

impl From<Error> for io::Error {
    fn from(error: Error) -> Self {
        let kind = match error {
            Error::UnexpectedEnd => io::ErrorKind::UnexpectedEof,
            _ => io::ErrorKind::InvalidData,
        };
        Self::new(kind, error)
    }
}
