use crate::config::{CodeActionConfig, DiagnosticSeverity};
use crate::diagnostics::{lint_to_code_actions, lints_to_diagnostics};
use crate::io_utils::is_web_address;
use crate::lsp::types::{CodeActionOrCommand, Command, Diagnostic, Range, Uri};
use crate::pos_conv::range_to_span;
use harper_core::linting::{Lint, LintGroup, Linter};
use harper_core::spell::{MergedDictionary, MutableDictionary};
use harper_core::{Document, IgnoredLints, TokenKind, remove_overlaps_map};
use harper_core::{Lrc, Token};

pub struct DocumentState {
    pub document: Document,
    /// The editor's complete buffer, including documents too large to lint.
    pub source_text: String,
    pub ident_dict: Lrc<MutableDictionary>,
    pub dict: Lrc<MergedDictionary>,
    pub linter: LintGroup,
    pub language_id: Option<String>,
    pub ignored_lints: IgnoredLints,
    pub uri: Uri,
    pub version: Option<i32>,
}

impl DocumentState {
    pub fn ignore_lint(&mut self, lint: &Lint) {
        self.ignored_lints.ignore_lint(lint, &self.document);
    }

    pub fn generate_diagnostics(&mut self, severity: DiagnosticSeverity) -> Vec<Diagnostic> {
        let temp = self.linter.config.clone();
        self.linter.config.fill_with_curated();

        let mut lints = self.linter.organized_lints(&self.document);

        self.linter.config = temp;

        for value in lints.values_mut() {
            self.ignored_lints.remove_ignored(value, &self.document);
        }

        remove_overlaps_map(&mut lints);

        lints_to_diagnostics(
            self.document.get_full_content(),
            lints
                .iter()
                .map(|(origin_tag, lints)| (origin_tag.as_str(), lints.as_slice())),
            severity,
        )
    }

    /// Generate code actions results for a selected area.
    pub fn generate_code_actions(
        &mut self,
        range: Range,
        code_action_config: &CodeActionConfig,
        versioned: bool,
    ) -> Vec<CodeActionOrCommand> {
        let temp = self.linter.config.clone();
        self.linter.config.fill_with_curated();

        let mut lints = self.linter.lint(&self.document);

        self.linter.config = temp;

        self.ignored_lints
            .remove_ignored(&mut lints, &self.document);

        lints.sort_by_key(|l| l.priority);

        let source_chars = self.document.get_full_content();

        // Find lints whole span overlaps with range
        let span = range_to_span(source_chars, range).with_len(1);

        let mut actions: Vec<CodeActionOrCommand> = lints
            .into_iter()
            .filter(|lint| lint.span.overlaps_with(span))
            .flat_map(|lint| {
                lint_to_code_actions(
                    &lint,
                    &self.uri,
                    &self.document,
                    code_action_config,
                    versioned.then_some(self.version).flatten(),
                )
            })
            .collect();

        if let Some(Token {
            kind: TokenKind::Url,
            span,
            ..
        }) = self.document.get_token_at_char_index(span.start)
        {
            let url = self.document.get_span_content_str(span);

            if is_web_address(&url) {
                actions.push(CodeActionOrCommand::Command(Command::new(
                    "Open URL".to_string(),
                    "HarperOpen".to_string(),
                    Some(vec![url.into()]),
                )))
            }
        }

        actions
    }
}

impl Default for DocumentState {
    fn default() -> Self {
        Self {
            document: Default::default(),
            source_text: String::new(),
            ident_dict: Default::default(),
            dict: Default::default(),
            linter: Default::default(),
            language_id: Default::default(),
            ignored_lints: Default::default(),
            uri: "https://example.net".parse().unwrap(),
            version: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use harper_core::Document;

    use super::DocumentState;
    use crate::config::CodeActionConfig;
    use crate::lsp::types::{CodeActionOrCommand, Command, Range};

    #[test]
    fn only_web_addresses_can_be_opened() {
        for (url, is_offered) in [
            ("https://example.com/page", true),
            ("http://example.com", true),
            ("file:///C:/Windows/System32/calc.exe", false),
            ("ftp://example.com/file", false),
        ] {
            let mut state = DocumentState {
                document: Document::new_plain_english_curated(url),
                ..Default::default()
            };
            assert!(
                state.document.get_tokens()[0].kind.is_url(),
                "{url} is not read as a URL"
            );

            let actions =
                state.generate_code_actions(Range::default(), &CodeActionConfig::default(), false);
            let expected = is_offered.then(|| {
                CodeActionOrCommand::Command(Command::new(
                    "Open URL".to_string(),
                    "HarperOpen".to_string(),
                    Some(vec![url.into()]),
                ))
            });

            assert_eq!(actions, Vec::from_iter(expected), "{url}");
        }
    }
}
