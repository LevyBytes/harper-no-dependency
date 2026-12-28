use std::path::{Path, PathBuf};

use harper_core::{Dialect, linting::FlatConfig, parsers::MarkdownOptions};
use harper_error::{Result, bail};
use harper_json::Value;
use harper_json::{Deserialize, Serialize};
use harper_os::{config_dir, data_local_dir, resolve_in};

use crate::glob::GlobSet;

#[derive(Debug, Serialize, Deserialize, Clone, Copy)]
#[json(rename_all = "camelCase")]
pub enum DiagnosticSeverity {
    Error,
    Warning,
    Information,
    Hint,
}

impl DiagnosticSeverity {
    /// Converts `self` to the equivalent LSP type.
    pub fn to_lsp(self) -> crate::lsp::types::DiagnosticSeverity {
        match self {
            DiagnosticSeverity::Error => crate::lsp::types::DiagnosticSeverity::ERROR,
            DiagnosticSeverity::Warning => crate::lsp::types::DiagnosticSeverity::WARNING,
            DiagnosticSeverity::Information => crate::lsp::types::DiagnosticSeverity::INFORMATION,
            DiagnosticSeverity::Hint => crate::lsp::types::DiagnosticSeverity::HINT,
        }
    }
}

/// Configuration for how code actions are displayed.
/// Originally motivated by [#89](https://github.com/automattic/harper/issues/89).
#[derive(Debug, Clone, Default)]
pub struct CodeActionConfig {
    /// Instructs `harper-ls` to place unstable code actions last.
    /// In this case, "unstable" refers to their existence and action.
    ///
    /// For example, we always want to allow users to add "misspelled" elements
    /// to dictionary, regardless of the spelling suggestions.
    pub force_stable: bool,
}

impl CodeActionConfig {
    pub fn from_lsp_config(value: Value) -> Result<Self> {
        let mut base = CodeActionConfig::default();

        let Value::Object(value) = value else {
            bail!("The code action configuration must be an object.");
        };

        if let Some(force_stable_val) = value.get("ForceStable") {
            let Value::Bool(force_stable) = force_stable_val else {
                bail!("ForceStable must be a boolean value.");
            };
            base.force_stable = *force_stable;
        };

        Ok(base)
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    pub user_dict_path: PathBuf,
    pub file_dict_path: PathBuf,
    pub workspace_dict_path: PathBuf,
    pub ignored_lints_path: PathBuf,
    pub stats_path: PathBuf,
    pub lint_config: FlatConfig,
    pub diagnostic_severity: DiagnosticSeverity,
    pub code_action_config: CodeActionConfig,
    pub isolate_english: bool,
    pub markdown_options: MarkdownOptions,
    pub dialect: Dialect,
    /// Maximum length (in bytes) a file can have before it's skipped.
    /// Above this limit, the file will not be linted.
    pub max_file_length: usize,
    pub exclude_patterns: GlobSet,
    /// Delay in milliseconds after typing stops before diagnostics are published.
    /// Set to 0 to publish diagnostics immediately.
    pub diagnostic_delay_ms: u64,
}

impl Config {
    pub fn from_lsp_config(workspace_root: &Path, value: Value) -> Result<Self> {
        let mut base = Config::default();

        let workspace_root = workspace_root.canonicalize()?;
        let workspace_root = workspace_root.as_path();

        let Value::Object(value) = value else {
            bail!("Settings must be an object.");
        };

        let Some(Value::Object(value)) = value.get("harper-ls") else {
            bail!("Settings must contain a \"harper-ls\" key.");
        };

        if let Some(v) = value.get("userDictPath") {
            if !v.is_string() {
                bail!("userDict path must be a string.");
            }

            let path = v.as_str().unwrap();
            if !path.is_empty() {
                base.user_dict_path = resolve_in(path, workspace_root)?;
            }
        }

        if let Some(v) = value.get("fileDictPath") {
            if !v.is_string() {
                bail!("fileDict path must be a string.");
            }

            let path = v.as_str().unwrap();
            if !path.is_empty() {
                base.file_dict_path = resolve_in(path, workspace_root)?;
            }
        }

        if let Some(v) = value.get("workspaceDictPath") {
            if !v.is_string() {
                bail!("workspaceDict path must be a string.");
            }
            let path = v.as_str().unwrap();
            if !path.is_empty() {
                base.workspace_dict_path = resolve_in(path, workspace_root)?;
            }
        } else {
            // Resolve the default path in the project root
            base.workspace_dict_path = resolve_in(&base.workspace_dict_path, workspace_root)?;
        }

        if let Some(v) = value.get("ignoredLintsPath") {
            if !v.is_string() {
                bail!("ignoredLintsPath path must be a string.");
            }

            let path = v.as_str().unwrap();
            if !path.is_empty() {
                base.ignored_lints_path = resolve_in(path, workspace_root)?;
            }
        }

        if let Some(v) = value.get("statsPath") {
            if !v.is_string() {
                bail!("statsPath must be a string.");
            }

            let path = v.as_str().unwrap();
            if !path.is_empty() {
                base.stats_path = resolve_in(path, workspace_root)?;
            }
        }

        if let Some(v) = value.get("linters") {
            base.lint_config = harper_json::from_value(v.clone())?;
        }

        if let Some(v) = value.get("diagnosticSeverity") {
            base.diagnostic_severity = harper_json::from_value(v.clone())?;
        }

        if let Some(v) = value.get("dialect") {
            base.dialect = harper_json::from_value(v.clone())?;
        }

        if let Some(v) = value.get("codeActions") {
            base.code_action_config = CodeActionConfig::from_lsp_config(v.clone())?;
        }

        if let Some(v) = value.get("isolateEnglish") {
            if let Value::Bool(v) = v {
                base.isolate_english = *v;
            } else {
                bail!("isolateEnglish path must be a boolean.");
            }
        }

        if let Some(v) = value.get("maxFileLength") {
            base.max_file_length = harper_json::from_value(v.clone())?;
        }

        if let Some(v) = value.get("markdown")
            && let Some(v) = v.get("IgnoreLinkTitle")
        {
            base.markdown_options.ignore_link_title = harper_json::from_value(v.clone())?;
        }

        if let Some(v) = value.get("excludePatterns") {
            let Some(a) = v.as_array() else {
                bail!("excludePatterns must be an array.");
            };

            for pattern in a {
                let Some(pattern) = pattern.as_str() else {
                    bail!("excludePatterns elements must be strings.");
                };
                base.exclude_patterns.add(pattern)?;
            }
        }

        if let Some(v) = value.get("diagnosticDelayMs") {
            base.diagnostic_delay_ms = harper_json::from_value(v.clone())?;
        }

        Ok(base)
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            user_dict_path: config_dir().unwrap().join("harper-ls/dictionary.txt"),
            file_dict_path: data_local_dir()
                .unwrap()
                .join("harper-ls/file_dictionaries/"),
            workspace_dict_path: ".harper-dictionary.txt".into(),
            ignored_lints_path: data_local_dir().unwrap().join("harper-ls/ignored_lints/"),
            stats_path: data_local_dir().unwrap().join("harper-ls/stats.txt"),
            lint_config: FlatConfig::default(),
            diagnostic_severity: DiagnosticSeverity::Hint,
            code_action_config: CodeActionConfig::default(),
            isolate_english: false,
            markdown_options: MarkdownOptions::default(),
            dialect: Dialect::American,
            max_file_length: 120_000,
            exclude_patterns: GlobSet::default(),
            diagnostic_delay_ms: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use harper_json::json;

    use super::Config;

    #[test]
    fn parses_diagnostic_delay() {
        let config = Config::from_lsp_config(
            std::path::Path::new("."),
            json!({
                "harper-ls": {
                    "diagnosticDelayMs": 750
                }
            }),
        )
        .unwrap();

        assert_eq!(config.diagnostic_delay_ms, 750);
    }

    #[test]
    fn defaults_diagnostic_delay_to_zero() {
        let config = Config::default();

        assert_eq!(config.diagnostic_delay_ms, 0);
    }

    #[test]
    fn parses_stats_path_without_touching_file_dict_path() {
        let config = Config::from_lsp_config(
            std::path::Path::new("."),
            json!({
                "harper-ls": {
                    "statsPath": ".harper-stats.txt"
                }
            }),
        )
        .unwrap();

        assert!(config.stats_path.ends_with(".harper-stats.txt"));
        assert!(
            config
                .file_dict_path
                .ends_with("harper-ls/file_dictionaries/"),
            "file dictionary path should keep its default value"
        );
    }

    #[test]
    fn empty_paths_keep_their_defaults() {
        let config = Config::from_lsp_config(
            std::path::Path::new("."),
            json!({
                "harper-ls": {
                    "userDictPath": "",
                    "fileDictPath": "",
                    "workspaceDictPath": "",
                    "ignoredLintsPath": "",
                    "statsPath": ""
                }
            }),
        )
        .unwrap();
        let default = Config::default();

        assert_eq!(config.user_dict_path, default.user_dict_path);
        assert_eq!(config.file_dict_path, default.file_dict_path);
        assert_eq!(config.workspace_dict_path, default.workspace_dict_path);
        assert_eq!(config.ignored_lints_path, default.ignored_lints_path);
        assert_eq!(config.stats_path, default.stats_path);
    }

    #[test]
    fn rejects_non_string_exclude_patterns_without_panicking() {
        let result = Config::from_lsp_config(
            std::path::Path::new("."),
            json!({
                "harper-ls": {
                    "excludePatterns": [123]
                }
            }),
        );

        assert!(result.is_err());
    }

    #[test]
    fn parses_valid_exclude_patterns() {
        let config = Config::from_lsp_config(
            std::path::Path::new("."),
            json!({
                "harper-ls": {
                    "excludePatterns": ["*.tmp", "target/**"]
                }
            }),
        )
        .unwrap();

        assert!(config.exclude_patterns.is_match("notes.tmp"));
        assert!(!config.exclude_patterns.is_match("README.md"));
    }

    #[test]
    fn rejects_invalid_exclude_patterns() {
        let error = Config::from_lsp_config(
            std::path::Path::new("."),
            json!({
                "harper-ls": {
                    "excludePatterns": ["*.tmp", "{a,b"]
                }
            }),
        )
        .unwrap_err();

        assert!(error.to_string().contains("{a,b"));
    }
}
