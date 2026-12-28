use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Result, Write};
use std::path::Path;

use harper_collections::IterExt;
use harper_core::{
    Dialect, DialectFlags, DictWordMetadata,
    spell::{Dictionary, MutableDictionary},
};

/// Save the contents of a dictionary to a file.
/// Ensures that the path to the destination exists.
pub fn save_dict(path: impl AsRef<Path>, dict: impl Dictionary) -> Result<()> {
    if let Some(parent) = path.as_ref().parent() {
        fs::create_dir_all(parent)?;
    }

    let file = File::create(path.as_ref())?;
    let mut write = BufWriter::new(file);

    write_word_list(dict, &mut write)?;
    write.flush()?;

    Ok(())
}

/// Write a dictionary somewhere.
fn write_word_list(dict: impl Dictionary, mut w: impl Write) -> Result<()> {
    let mut cur_str = String::new();

    for word in dict.words_iter().sorted() {
        cur_str.clear();
        cur_str.extend(word);

        w.write_all(cur_str.as_bytes())?;
        w.write_all(b"\n")?;
    }

    Ok(())
}

/// Load a dictionary from a file on disk.
pub fn load_dict(path: impl AsRef<Path>, dialect: Dialect) -> Result<MutableDictionary> {
    let file = File::open(path.as_ref())?;
    let read = BufReader::new(file);

    dict_from_word_list(read, dialect)
}

/// Load a dictionary from a list of words.
/// It could definitely be optimized to use less memory.
/// Right now it isn't an issue.
fn dict_from_word_list(mut r: impl BufRead, dialect: Dialect) -> Result<MutableDictionary> {
    let mut str = String::new();

    r.read_to_string(&mut str)?;

    let mut dict = MutableDictionary::new();
    dict.extend_words(str.lines().map(|l| {
        (
            l.chars().collect::<Vec<char>>(),
            DictWordMetadata {
                dialects: DialectFlags::from_dialect(dialect),
                ..Default::default()
            },
        )
    }));

    Ok(dict)
}

#[cfg(test)]
mod tests {
    use super::*;
    use harper_core::spell::MutableDictionary;
    use std::io::Cursor;

    const TEST_UNSORTED_WORDS: [&str; 10] = [
        "peafowl",
        "housebroken",
        "blackjack",
        "Žižek",
        "BMX",
        "icebox",
        "stetting",
        "ツ",
        "ASCII",
        "link",
    ];
    const TEST_SORTED_WORDS: [&str; 10] = [
        "ASCII",
        "BMX",
        "blackjack",
        "housebroken",
        "icebox",
        "link",
        "peafowl",
        "stetting",
        "Žižek",
        "ツ",
    ];

    /// Creates an unsorted `MutableDictionary` for testing.
    fn get_test_unsorted_dict() -> MutableDictionary {
        let mut test_unsorted_dict = MutableDictionary::new();
        test_unsorted_dict.extend_words(
            TEST_UNSORTED_WORDS.map(|w| (w.chars().collect::<Vec<_>>(), Default::default())),
        );
        test_unsorted_dict
    }

    #[test]
    fn writes_sorted_word_list() {
        let test_unsorted_dict = get_test_unsorted_dict();
        let mut test_writer = Cursor::new(Vec::new());
        write_word_list(test_unsorted_dict, &mut test_writer)
            .expect("writing to Vec<u8> should not fail. (Unless OOM?)");
        assert_eq!(
            // Append trailing newline to match write_word_list output format.
            TEST_SORTED_WORDS.join("\n") + "\n",
            String::from_utf8_lossy(&test_writer.into_inner())
        );
    }
}
