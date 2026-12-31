//! See the [Weir page](https://github.com/LevyBytes/harper-no-dependency/blob/master/docs/weir.md#weirpacks) on the Weirpack format.

use harper_collections::HashMap;

use std::io::{Read, Write};
use std::path::Path;

use crate::linting::LintGroup;
use crate::spell::MutableDictionary;
use crate::weir::{TestResult, WeirLinter};

mod archive;
mod error;
mod manifest;

pub use error::Error;
pub use manifest::WeirpackManifest;

/// A Weirpack, which carries within itself one or more rules to be used for grammar checking.
/// These rules are written in Weir.
#[derive(Debug, Clone, Default)]
pub struct Weirpack {
    pub rules: HashMap<String, String>,
    /// The `dictionary.dict` file, if it exists.
    pub dictionary: Option<String>,
    /// The `annotations.json` file, if it exists.
    pub annotations: Option<String>,
    pub manifest: WeirpackManifest,
}

impl Weirpack {
    /// Create an empty Weirpack.
    pub fn new(manifest: WeirpackManifest) -> Self {
        Self {
            rules: HashMap::default(),
            annotations: None,
            dictionary: None,
            manifest,
        }
    }

    /// Add a rule to this Weirpack. Does not compile to test the rule.
    pub fn add_rule(&mut self, name: impl Into<String>, rule: impl Into<String>) -> Option<String> {
        self.rules.insert(name.into(), rule.into())
    }

    /// Remove a rule from this Weirpack.
    pub fn remove_rule(&mut self, name: &str) -> Option<String> {
        self.rules.remove(name)
    }

    /// Run all the tests within all the Weir rules in this Weirpack.
    pub fn run_tests(&self) -> Result<HashMap<String, Vec<TestResult>>, Error> {
        let mut failures = HashMap::default();

        for (name, rule) in &self.rules {
            let mut linter = WeirLinter::new(rule)?;
            let failing_tests = linter.run_tests();
            if !failing_tests.is_empty() {
                failures.insert(name.to_string(), failing_tests);
            }
        }

        Ok(failures)
    }

    /// Parse and optimize the Weir rules in the pack, converting the set into a single [`LintGroup`].
    /// Does not run tests.
    pub fn to_lint_group(&self) -> Result<LintGroup, Error> {
        let mut group = LintGroup::default();

        for (name, rule) in &self.rules {
            let linter = WeirLinter::new(rule)?;
            if linter.uses_external_context() {
                group.add(name, linter);
            } else {
                match linter.into_sentence_linter() {
                    Ok(linter) => group.add_sentence_expr_linter(name, linter),
                    Err(linter) => group.add_chunk_expr_linter(
                        name,
                        linter
                            .into_chunk_linter()
                            .unwrap_or_else(|_| unreachable!()),
                    ),
                };
            }
            group.config.set_rule_enabled(name, true);
        }

        Ok(group)
    }

    /// Load a Weirpack from bytes.
    pub fn from_reader(mut reader: impl Read) -> Result<Self, Error> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes)?;
        Self::from_bytes(&bytes)
    }

    /// Write the Weirpack to bytes.
    pub fn write_to(&self, mut writer: impl Write) -> Result<(), Error> {
        let bytes = self.to_bytes()?;
        writer.write_all(&bytes)?;
        Ok(())
    }

    /// Loads the dictionary that may or may not be contained within the Weirpack.
    ///
    /// The dictionary is in the Rune format and thus is composed of two files, `annotations.json`
    /// and `dictionary.dict`.
    ///
    /// Returns `None` if the relevant files are not present in the Weirpack.
    pub fn load_dictionary(&self) -> Result<Option<MutableDictionary>, Error> {
        if let Some(dict) = &self.dictionary
            && let Some(annot) = &self.annotations
        {
            Ok(Some(
                MutableDictionary::from_rune_files(dict, annot)
                    .map_err(|_| Error::InvalidDictionaryFormat)?,
            ))
        } else {
            Ok(None)
        }
    }

    /// Load a Weirpack from bytes.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        let entries = archive::read(bytes)?;
        // Only the files a Weirpack uses are decoded, all charged to one budget.
        let mut budget = archive::MAX_TOTAL_SIZE;

        let mut manifest = None;
        let mut rules = HashMap::default();
        let mut dictionary = None;
        let mut annotations = None;

        for entry in entries {
            if entry.is_dir() {
                continue;
            }

            let name = entry.name.clone();
            let used = name == "manifest.json"
                || name.ends_with(".weir")
                || name == "dictionary.dict"
                || name == "annotations.json";
            if !used {
                continue;
            }
            let data = entry.data(&mut budget)?;
            let mut file = data.as_slice();
            if name == "manifest.json" {
                if manifest.is_some() {
                    return Err(Error::DuplicateManifest("manifest.json"));
                }
                let manifest_data = WeirpackManifest::from_reader(&mut file)?;
                manifest = Some(manifest_data);
                continue;
            }

            if name.ends_with(".weir") {
                let path = Path::new(&name);
                let file_name = path
                    .file_name()
                    .and_then(|segment| segment.to_str())
                    .ok_or_else(|| Error::InvalidRuleFileName(name.clone()))?;
                let rule_name = Path::new(file_name)
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .ok_or_else(|| Error::InvalidRuleFileName(name.clone()))?;

                let mut contents = String::new();
                file.read_to_string(&mut contents)?;
                rules.insert(rule_name.to_string(), contents);
            } else if name == "dictionary.dict" {
                let mut contents = String::new();
                file.read_to_string(&mut contents)?;
                dictionary = Some(contents);
            } else if name == "annotations.json" {
                let mut contents = String::new();
                file.read_to_string(&mut contents)?;
                annotations = Some(contents);
            }
        }

        let manifest = manifest.ok_or(Error::MissingManifest("manifest.json"))?;

        Ok(Self {
            rules,
            manifest,
            annotations,
            dictionary,
        })
    }

    /// Write a Weirpack into bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>, Error> {
        let mut manifest_bytes = Vec::new();
        self.manifest.write_to(&mut manifest_bytes)?;

        let mut rule_names: Vec<_> = self.rules.keys().collect();
        rule_names.sort();
        let rule_files: Vec<(String, &[u8])> = rule_names
            .into_iter()
            .map(|rule_name| {
                (
                    format!("{rule_name}.weir"),
                    self.rules[rule_name].as_bytes(),
                )
            })
            .collect();

        let files = [("manifest.json", manifest_bytes.as_slice())]
            .into_iter()
            .chain(
                self.annotations
                    .as_ref()
                    .map(|annot| ("annotations.json", annot.as_bytes())),
            )
            .chain(
                self.dictionary
                    .as_ref()
                    .map(|dict| ("dictionary.dict", dict.as_bytes())),
            )
            .chain(rule_files.iter().map(|(name, data)| (name.as_str(), *data)));

        Ok(archive::write(files)?)
    }
}

#[cfg(test)]
mod tests {
    use super::{Weirpack, WeirpackManifest};

    fn test_manifest() -> WeirpackManifest {
        let mut manifest = WeirpackManifest::new();
        manifest.set_author("Test Author");
        manifest.set_version("0.1.0");
        manifest.set_description("Test pack");
        manifest.set_license("MIT");
        manifest
    }

    #[test]
    fn round_trip_weirpack_bytes() {
        let mut pack = Weirpack::new(test_manifest());
        pack.add_rule("ExampleRule", "expr main test");

        let bytes = pack.to_bytes().expect("serialize weirpack");
        let parsed = Weirpack::from_bytes(&bytes).expect("deserialize weirpack");

        assert_eq!(parsed.manifest.author().unwrap(), "Test Author");
        assert_eq!(parsed.manifest.version().unwrap(), "0.1.0");
        assert_eq!(parsed.manifest.description().unwrap(), "Test pack");
        assert_eq!(parsed.manifest.license().unwrap(), "MIT");
        assert_eq!(parsed.rules.get("ExampleRule").unwrap(), "expr main test");
    }

    #[test]
    fn unused_entries_are_not_decoded() {
        let mut manifest_bytes = Vec::new();
        test_manifest()
            .write_to(&mut manifest_bytes)
            .expect("write manifest");
        let mut bytes = super::archive::write([
            ("notes.bin", b"not part of the pack".as_slice()),
            ("manifest.json", manifest_bytes.as_slice()),
            ("Rule.weir", b"expr main test".as_slice()),
        ])
        .expect("write archive");

        // Break the CRC-32 of the first entry in the central directory.
        let end = bytes.len() - 22;
        let directory = u32::from_le_bytes(bytes[end + 16..end + 20].try_into().unwrap()) as usize;
        bytes[directory + 16] ^= 0xff;

        let parsed = Weirpack::from_bytes(&bytes).expect("the broken entry is not used");
        assert_eq!(parsed.rules.get("Rule").unwrap(), "expr main test");
    }

    #[test]
    fn exports_over_the_limits_fail() {
        let mut pack = Weirpack::new(test_manifest());
        pack.dictionary = Some("a".repeat(super::archive::MAX_ENTRY_SIZE + 1));
        assert!(matches!(
            pack.to_bytes(),
            Err(super::Error::Archive(
                super::archive::ArchiveError::EntryTooLarge(_)
            ))
        ));
    }
}
