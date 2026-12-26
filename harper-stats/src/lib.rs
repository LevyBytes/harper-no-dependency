mod record;
mod summary;
mod uuid_v4;

use std::io::{self, Read, Write};
use std::io::{BufRead, BufReader};

use harper_core::TokenKind;
use harper_json::Serializer;
pub use record::Record;
pub use record::RecordKind;
use serde::Serialize;
pub use summary::Summary;
pub use uuid_v4::Uuid;

/// A collection of logged statistics for the various Harper frontends.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Stats {
    pub records: Vec<Record>,
}

impl Stats {
    pub fn new() -> Self {
        Self {
            records: Vec::new(),
        }
    }

    /// Count the number of each kind of lint applied.
    pub fn summarize(&self) -> Summary {
        let mut summary = Summary::new();

        for record in &self.records {
            match &record.kind {
                RecordKind::Lint { kind, context } => {
                    summary.inc_lint_count(*kind);

                    for tok in context {
                        if let TokenKind::Word(None) = tok.kind {
                            summary.inc_misspelled_count(&tok.content);
                        }
                    }
                }
                RecordKind::LintConfigUpdate(lint_group_config) => {
                    summary.final_config = lint_group_config.clone();
                }
            }
        }

        summary
    }

    /// Write the records from `self`.
    /// Expects the target buffer to either be empty or already be terminated by a newline.
    pub fn write(&self, w: &mut impl Write) -> io::Result<()> {
        for record in &self.records {
            let mut serializer = Serializer::new(&mut *w);
            record.serialize(&mut serializer)?;
            writeln!(w)?;
        }

        Ok(())
    }

    /// Read records from a buffer into `self`.
    /// Assumes the buffer is properly formatted and terminated with a newline.
    /// An empty buffer will result in no mutation to `self`.
    pub fn read(r: &mut impl Read) -> io::Result<Self> {
        let br = BufReader::new(r);
        let mut records = Vec::new();

        for line_res in br.lines() {
            let line = line_res?;

            let record: Record = harper_json::from_str(&line)?;
            records.push(record);
        }

        Ok(Self { records })
    }
}

impl Default for Stats {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::Stats;

    /// The example in `docs/contributors/local-stats.md`.
    const DOCUMENTED_FILE: &str = r#"{"kind":{"Lint":{"kind":"Spelling","context":[{"content":"mispelled","kind":{"kind":"Word","value":null}}]}},"when":1743696274,"uuid":"39d29bd0-5eb1-4bad-89ee-5a48531a4cbe"}
{"kind":{"Lint":{"kind":"Spelling","context":[{"content":"isnt","kind":{"kind":"Word","value":null}}]}},"when":1743696281,"uuid":"22e1ca15-e583-49c5-9da3-bc7e625d9682"}
{"kind":{"Lint":{"kind":"Spelling","context":[{"content":"Teasting","kind":{"kind":"Word","value":null}}]}},"when":1743696288,"uuid":"bd955190-a4d9-4f3e-b7df-d4bf6f12a415"}
"#;

    #[test]
    fn reads_and_writes_the_documented_file() {
        let stats = Stats::read(&mut DOCUMENTED_FILE.as_bytes()).unwrap();

        assert_eq!(stats.records.len(), 3);
        assert_eq!(
            stats.records[1].uuid.to_string(),
            "22e1ca15-e583-49c5-9da3-bc7e625d9682"
        );

        let mut written = Vec::new();
        stats.write(&mut written).unwrap();
        assert_eq!(String::from_utf8(written).unwrap(), DOCUMENTED_FILE);
    }

    #[test]
    fn refuses_a_record_with_a_broken_uuid() {
        let file = DOCUMENTED_FILE.replace("39d29bd0", "39d29bd");

        assert!(Stats::read(&mut file.as_bytes()).is_err());
    }
}
