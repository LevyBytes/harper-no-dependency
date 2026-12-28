use std::hash::{Hash, Hasher};
use std::mem;
use std::sync::OnceLock;

use harper_collections::HashMap;
use harper_json::{Deserialize, Reader, Serialize, Writer};

use super::LintGroup;
use crate::Dialect;
use crate::spell::MutableDictionary;

/// The rule-level configuration for a [`LintGroup`].
/// Previously named `LintGroupConfig`.
/// Each child linter can be enabled, disabled, or set to a curated value.
/// So named because it represents the structure of a [`LintGroup`] exactly: it's flat.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FlatConfig {
    inner: HashMap<String, Option<bool>>,
}

/// An object of the rules, in the order of their names so that the same rules give the same text.
impl Serialize for FlatConfig {
    fn serialize(&self, writer: &mut Writer) {
        let mut rules: Vec<_> = self.inner.iter().collect();
        rules.sort_by_key(|(name, _)| *name);

        let mut object = writer.object();
        for (name, state) in rules {
            object.field(name, state);
        }
        object.end();
    }
}

impl<'de> Deserialize<'de> for FlatConfig {
    fn deserialize(reader: &mut Reader<'de>) -> harper_json::Result<Self> {
        HashMap::deserialize(reader).map(|inner| Self { inner })
    }
}

impl FlatConfig {
    fn curated() -> Self {
        static CURATED: OnceLock<FlatConfig> = OnceLock::new();

        CURATED
            .get_or_init(|| {
                // The Dictionary and Dialect do not matter, we're just after the config.
                let group =
                    LintGroup::new_curated(MutableDictionary::new().into(), Dialect::American);
                group.config
            })
            .clone()
    }

    /// Check if a rule exists in the configuration.
    pub fn has_rule(&self, key: impl AsRef<str>) -> bool {
        self.inner.contains_key(key.as_ref())
    }

    pub fn set_rule_enabled(&mut self, key: impl ToString, val: bool) {
        self.inner.insert(key.to_string(), Some(val));
    }

    /// Remove any configuration attached to a rule.
    /// This allows it to assume its default (curated) state.
    pub fn unset_rule_enabled(&mut self, key: impl AsRef<str>) {
        self.inner.remove(key.as_ref());
    }

    pub fn set_rule_enabled_if_unset(&mut self, key: impl AsRef<str>, val: bool) {
        if !self.inner.contains_key(key.as_ref()) {
            self.set_rule_enabled(key.as_ref().to_string(), val);
        }
    }

    pub fn is_rule_enabled(&self, key: &str) -> bool {
        self.inner.get(key).cloned().flatten().unwrap_or(false)
    }

    /// Clear all config options.
    /// This will reset them all to disable them.
    pub fn clear(&mut self) {
        for val in self.inner.values_mut() {
            *val = None
        }
    }

    /// Merge the contents of another [`FlatConfig`] into this one.
    ///
    /// Conflicting keys will be overridden by the value in the other group.
    pub fn merge_from(&mut self, other: FlatConfig) {
        for (key, val) in other.inner {
            if val.is_none() {
                continue;
            }

            self.inner.insert(key.to_string(), val);
        }
    }

    /// Fill the group with the values for the curated lint group.
    pub fn fill_with_curated(&mut self) {
        let mut temp = Self::new_curated();
        mem::swap(self, &mut temp);
        self.merge_from(temp);
    }

    pub fn new_curated() -> Self {
        Self::curated()
    }
}

impl Hash for FlatConfig {
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        for (key, value) in &self.inner {
            hasher.write(key.as_bytes());
            if let Some(value) = value {
                hasher.write_u8(1);
                hasher.write_u8(*value as u8);
            } else {
                // Do it twice so we fill the same number of bytes as the other branch.
                hasher.write_u8(0);
                hasher.write_u8(0);
            }
        }
    }
}
