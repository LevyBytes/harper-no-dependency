use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::time::Duration;

use crate::config::Config;
use crate::document_state::DocumentState;
use crate::ignored_lints_io::{load_ignored_lints, save_ignored_lints};
use crate::io_utils::{document_file, existing_document_file, is_web_address};
use crate::log::{error, info, warn};
use crate::lsp::jsonrpc::Result as JsonResult;
use crate::lsp::types::{
    CodeActionOrCommand, CodeActionParams, CodeActionProviderCapability, CodeActionResponse,
    ConfigurationItem, DidChangeConfigurationParams, DidChangeTextDocumentParams,
    DidChangeWatchedFilesParams, DidChangeWatchedFilesRegistrationOptions,
    DidCloseTextDocumentParams, DidOpenTextDocumentParams, ExecuteCommandOptions,
    ExecuteCommandParams, FileChangeType, FileSystemWatcher, GlobPattern, InitializeParams,
    InitializeResult, InitializedParams, MessageType, PublishDiagnosticsParams, Range,
    Registration, ServerCapabilities, ServerInfo, TextDocumentSyncCapability, TextDocumentSyncKind,
    TextDocumentSyncOptions, TextDocumentSyncSaveOptions, Uri, WatchKind,
};
use crate::lsp::{Client, LanguageServer};
use harper_asciidoc::AsciidocParser;
use harper_comments::CommentParser;
use harper_core::linting::{FlatConfig, LintGroup};
use harper_core::parsers::{
    CollapseIdentifiers, IsolateEnglish, Markdown, OrgMode, Parser, PlainEnglish,
};
use harper_core::spell::{Dictionary, FstDictionary, MergedDictionary, MutableDictionary};
use harper_core::{Dialect, DictWordMetadata, Document, IgnoredLints};
use harper_dictionary_wordlist::{load_dict, save_dict};
use harper_error::{Context, Result, message};
use harper_git_commit::GitCommitParser;
use harper_html::HtmlParser;
use harper_ink::InkParser;
use harper_jjdescription::JJDescriptionParser;
use harper_json::{Value, json};
use harper_literate_haskell::LiterateHaskellParser;
use harper_python::PythonParser;
use harper_stats::{Record, Stats};
use harper_tex::TeX;
use harper_typst::Typst;

/// Return harper-ls version
pub fn ls_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[derive(Clone)]
pub struct Backend {
    client: Client,
    root: Arc<RwLock<PathBuf>>,
    config: Arc<RwLock<Config>>,
    stats: Arc<RwLock<Stats>>,
    doc_state: Arc<Mutex<HashMap<Uri, DocumentState>>>,
    supports_document_changes: Arc<AtomicBool>,
    /// Every thread that waits to publish the diagnostics of a document. It stops when its sender
    /// is dropped.
    pending_diagnostics: Arc<Mutex<HashMap<Uri, Sender<()>>>>,
}

impl Backend {
    pub fn new(client: Client, config: Config) -> Self {
        Self {
            client,
            root: Arc::new(RwLock::new(".".into())),
            stats: Arc::new(RwLock::new(Stats::new())),
            config: Arc::new(RwLock::new(config)),
            doc_state: Arc::new(Mutex::new(HashMap::new())),
            supports_document_changes: Arc::new(AtomicBool::new(false)),
            pending_diagnostics: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Load a specific file's dictionary
    fn load_file_dictionary(&self, uri: &Uri) -> harper_error::Result<MutableDictionary> {
        // VS Code's unsaved documents have "untitled" scheme
        if uri
            .scheme()
            .is_some_and(|scheme| scheme.eq_lowercase("untitled"))
        {
            return Ok(MutableDictionary::new());
        }

        let config = self.config.read().unwrap();
        let path = existing_document_file(&config.file_dict_path, uri)
            .context("Unable to get the file path.")?;

        load_dict(path, config.dialect)
            .map_err(|err| info!("{err}"))
            .or(Ok(MutableDictionary::new()))
    }

    /// Compute the location of the ignored lint's store.
    fn get_ignored_lints_path(&self, uri: &Uri) -> harper_error::Result<PathBuf> {
        let config = self.config.read().unwrap();

        document_file(&config.ignored_lints_path, uri)
    }

    fn save_ignored_lints(&self, uri: &Uri, ignored_lints: &IgnoredLints) -> Result<()> {
        save_ignored_lints(
            self.get_ignored_lints_path(uri)
                .context("Unable to get ignored lints path.")?,
            ignored_lints,
        )
        .context("Unable to save ignored lints to path.")
    }

    fn load_ignored_lints(&self, uri: &Uri) -> Result<IgnoredLints> {
        // VS Code's unsaved documents have "untitled" scheme
        if uri
            .scheme()
            .is_some_and(|scheme| scheme.eq_lowercase("untitled"))
        {
            return Ok(IgnoredLints::new());
        }

        let path = existing_document_file(&self.config.read().unwrap().ignored_lints_path, uri)
            .context("Unable to get ignored lints path.")?;

        Ok(load_ignored_lints(path)
            .map_err(|err| info!("{err}"))
            .unwrap_or(IgnoredLints::new()))
    }

    /// Compute the location of the file's specific dictionary
    fn get_file_dict_path(&self, uri: &Uri) -> harper_error::Result<PathBuf> {
        let config = self.config.read().unwrap();

        document_file(&config.file_dict_path, uri)
    }

    fn save_file_dictionary(&self, uri: &Uri, dict: impl Dictionary) -> Result<()> {
        save_dict(
            self.get_file_dict_path(uri)
                .context("Unable to get the file path.")?,
            dict,
        )
        .context("Unable to save the dictionary to path.")
    }

    fn load_user_dictionary(&self) -> MutableDictionary {
        let config = self.config.read().unwrap();

        load_dict(&config.user_dict_path, config.dialect)
            .map_err(|err| info!("{err}"))
            .unwrap_or_default()
    }

    fn save_user_dictionary(&self, dict: impl Dictionary) -> Result<()> {
        let config = self.config.read().unwrap();

        save_dict(&config.user_dict_path, dict)
            .map_err(|err| message!("Unable to save the dictionary to file: {err}"))
    }

    fn load_workspace_dictionary(&self) -> MutableDictionary {
        let config = self.config.read().unwrap();
        load_dict(&config.workspace_dict_path, config.dialect)
            .map_err(|err| info!("{err}"))
            .unwrap_or_default()
    }

    fn save_workspace_dictionary(&self, dict: impl Dictionary) -> Result<()> {
        let config = self.config.read().unwrap();
        save_dict(&config.workspace_dict_path, dict)
            .map_err(|err| message!("Unable to save the dictionary to file: {err}"))
    }

    fn save_stats(&self) -> Result<()> {
        let (config, mut stats) = (self.config.read().unwrap(), self.stats.write().unwrap());

        if let Some(parent) = config.stats_path.parent() {
            fs::create_dir_all(parent)?;
        }

        let mut writer = BufWriter::new(
            OpenOptions::new()
                .read(true)
                .append(true)
                .create(true)
                .open(&config.stats_path)?,
        );
        stats.write(&mut writer)?;
        writer.flush()?;
        // The next time, only what is new is added to the file.
        stats.records.clear();

        Ok(())
    }

    fn generate_global_dictionary(&self) -> Result<MergedDictionary> {
        let mut dict = MergedDictionary::new();
        dict.add_dictionary(FstDictionary::curated());
        let user_dict = self.load_user_dictionary();
        dict.add_dictionary(Arc::new(user_dict));
        let ws_dict = self.load_workspace_dictionary();
        dict.add_dictionary(Arc::new(ws_dict));
        Ok(dict)
    }

    fn generate_file_dictionary(&self, uri: &Uri) -> Result<MergedDictionary> {
        let mut global_dictionary = self
            .generate_global_dictionary()
            .context("Unable to load the user dictionary.")?;
        global_dictionary.add_dictionary(Arc::new(
            self.load_file_dictionary(uri)
                .context("Unable to load the file dictionary.")?,
        ));

        Ok(global_dictionary)
    }

    fn refresh_document(&self, uri: &Uri) -> Result<()> {
        // Open documents belong to the editor. Disk contents may be older than its buffer.
        self.update_document(uri, None, None, None)
    }

    fn update_document(
        &self,
        uri: &Uri,
        text: Option<&str>,
        language_id: Option<&str>,
        version: Option<i32>,
    ) -> Result<()> {
        self.pull_config();

        // Copy necessary configuration to avoid holding lock.
        let (
            lint_config,
            markdown_options,
            isolate_english,
            dialect,
            max_file_length,
            exclude_patterns,
        ) = {
            let config = self.config.read().unwrap();
            (
                config.lint_config.clone(),
                config.markdown_options,
                config.isolate_english,
                config.dialect,
                config.max_file_length,
                config.exclude_patterns.clone(),
            )
        };

        let mut doc_lock = self.doc_state.lock().unwrap();
        if text.is_none() && !doc_lock.contains_key(uri) {
            return Ok(());
        }

        if !exclude_patterns.is_empty()
            && exclude_patterns.is_match(
                uri.to_file_path()
                    .ok_or_else(|| message!("Unable to convert URI to file path."))?,
            )
        {
            doc_lock.remove(uri);
            return Ok(());
        }

        let ignored_lints = self.load_ignored_lints(uri).unwrap_or_default();

        let dict = Arc::new(
            self.generate_file_dictionary(uri)
                .context("Unable to generate the file dictionary.")?,
        );

        let doc_state = doc_lock.entry(uri.clone()).or_insert_with(|| {
            info!("Constructing new LintGroup for new document.");

            DocumentState {
                ignored_lints,
                linter: LintGroup::new_curated(dict.clone(), dialect)
                    .with_lint_config(lint_config.clone()),
                language_id: language_id.map(|v| v.to_string()),
                dict: dict.clone(),
                uri: uri.clone(),
                ..Default::default()
            }
        });
        let text = text.unwrap_or(&doc_state.source_text).to_owned();
        if let Some(language_id) = language_id {
            doc_state.language_id = Some(language_id.to_owned());
        }

        if doc_state.dict != dict {
            doc_state.dict = dict.clone();
            info!("Constructing new linter because of modified dictionary.");
            doc_state.linter =
                LintGroup::new_curated(dict.clone(), dialect).with_lint_config(lint_config.clone());
        }

        let Some(language_id) = &doc_state.language_id else {
            doc_lock.remove(uri);
            return Ok(());
        };

        fn use_ident_dict<'a>(
            backend: &'a Backend,
            new_dict: Arc<MutableDictionary>,
            parser: impl Parser + 'static,
            uri: &'a Uri,
            doc_state: &'a mut DocumentState,
            lint_config: &FlatConfig,
            dialect: Dialect,
        ) -> Result<Box<dyn Parser>> {
            if doc_state.ident_dict != new_dict {
                info!("Constructing new linter because of modified ident dictionary.");
                doc_state.ident_dict = new_dict.clone();

                let mut merged = backend.generate_file_dictionary(uri)?;
                merged.add_dictionary(new_dict);
                let merged = Arc::new(merged);

                doc_state.linter = LintGroup::new_curated(merged.clone(), dialect)
                    .with_lint_config(lint_config.clone());
                doc_state.dict = merged.clone();
            }

            Ok(Box::new(CollapseIdentifiers::new(
                Box::new(parser),
                Box::new(doc_state.dict.clone()),
            )))
        }

        let source: Vec<char> = text.chars().collect();
        let ts_parser = CommentParser::new_from_language_id(language_id, markdown_options);
        let parser: Option<Box<dyn Parser>> = match language_id.as_str() {
            _ if ts_parser.is_some() => {
                let ts_parser = ts_parser.unwrap();

                if let Some(new_dict) = ts_parser.create_ident_dict(&Arc::new(source)) {
                    Some(use_ident_dict(
                        self,
                        Arc::new(new_dict),
                        ts_parser,
                        uri,
                        doc_state,
                        &lint_config,
                        dialect,
                    )?)
                } else {
                    Some(Box::new(ts_parser))
                }
            }
            "git-commit" | "gitcommit" | "octo" | "scminput" => {
                Some(Box::new(GitCommitParser::default()))
            }
            "html" => Some(Box::new(HtmlParser::default())),
            "asciidoc" => Some(Box::new(AsciidocParser::default())),
            "ink" => Some(Box::new(InkParser::default())),
            "jj-commit" | "jjdescription" => {
                Some(Box::new(JJDescriptionParser::new(markdown_options)))
            }
            "lhaskell" | "literate haskell" => {
                let parser = LiterateHaskellParser::new_markdown(markdown_options);

                if let Some(new_dict) =
                    parser.create_ident_dict(&Arc::new(source), markdown_options)
                {
                    Some(use_ident_dict(
                        self,
                        Arc::new(new_dict),
                        parser,
                        uri,
                        doc_state,
                        &lint_config,
                        dialect,
                    )?)
                } else {
                    Some(Box::new(parser))
                }
            }
            "mail" => Some(Box::new(PlainEnglish)),
            "markdown" | "quarto" | "rmarkdown" | "rmd" => {
                Some(Box::new(Markdown::new(markdown_options)))
            }
            "org" => Some(Box::new(OrgMode)),
            "plaintext" | "text" => Some(Box::new(PlainEnglish)),
            "python" => Some(Box::new(PythonParser::default())),
            "typst" => Some(Box::new(Typst)),
            "tex" | "plaintex" | "latex" => Some(Box::new(TeX::default())),
            _ => None,
        };

        match parser {
            None => {
                doc_lock.remove(uri);
            }
            Some(mut parser) => {
                if isolate_english {
                    parser = Box::new(IsolateEnglish::new(parser, doc_state.dict.clone()));
                }

                // Don't lint on documents larger than the configured maximum length.
                if text.len() <= max_file_length {
                    doc_state.document = Document::new(&text, &parser, &doc_state.dict);
                } else {
                    // Ensures that existing lints are cleared when we stop linting the file.
                    // Otherwise, prior lints will remain, and they will quickly fall out of sync
                    // with the document when it is edited.
                    doc_state.document = Document::default();
                }
                // Text, parsed document, and version become visible under one lock.
                doc_state.source_text = text;
                if let Some(version) = version {
                    doc_state.version = Some(version);
                }
            }
        }

        Ok(())
    }

    fn generate_code_actions(
        &self,
        uri: &Uri,
        range: Range,
        is_cancelled: &AtomicBool,
    ) -> JsonResult<Vec<CodeActionOrCommand>> {
        // Copy necessary configuration to avoid holding lock.
        // `update_document` takes `doc_state` before `config`, so holding a `config` read guard
        // while waiting for `doc_state` deadlocks once a `config` writer is queued.
        let code_action_config = self.config.read().unwrap().code_action_config.clone();

        let mut doc_states = self.doc_state.lock().unwrap();
        // While a document is checked, an editor can ask for its actions again and again.
        if is_cancelled.load(Ordering::Relaxed) {
            return Ok(Vec::new());
        }
        let Some(doc_state) = doc_states.get_mut(uri) else {
            return Ok(Vec::new());
        };

        let versioned = self.supports_document_changes.load(Ordering::Relaxed);
        Ok(doc_state.generate_code_actions(range, &code_action_config, versioned))
    }

    fn publish_diagnostics(&self, uri: &Uri) {
        self.publish_diagnostics_if(uri, || true);
    }

    /// Publish the diagnostics of a document if they are still wanted once it is free. The document
    /// cannot be closed or changed in between, so what is published last is what it has now.
    fn publish_diagnostics_if(&self, uri: &Uri, is_wanted: impl FnOnce() -> bool) {
        // Copy necessary configuration to avoid holding lock.
        let diagnostic_severity = self.config.read().unwrap().diagnostic_severity;

        let mut doc_states = self.doc_state.lock().unwrap();
        if !is_wanted() {
            return;
        }
        let diagnostics = doc_states
            .get_mut(uri)
            .map(|doc_state| doc_state.generate_diagnostics(diagnostic_severity))
            .unwrap_or_default();

        self.client.publish_diagnostics(PublishDiagnosticsParams {
            uri: uri.clone(),
            diagnostics,
            version: None,
        });
    }

    /// The pending diagnostics are discarded and diagnostics are created
    /// and published immediately.
    fn publish_diagnostics_immediately(&self, uri: &Uri) {
        self.abort_pending_diagnostics(uri);
        self.publish_diagnostics(uri);
    }

    /// Update the configuration of the server and publish document updates that
    /// match it.
    fn update_config_from_obj(&self, json_obj: Value) {
        if let Ok(new_config) = Config::from_lsp_config(&self.root.read().unwrap(), json_obj)
            .map_err(|err| error!("{err}"))
        {
            let mut config = self.config.write().unwrap();
            *config = new_config;
        }
    }

    fn pull_config(&self) {
        let mut new_config = self
            .client
            .configuration(vec![ConfigurationItem {
                scope_uri: None,
                section: None,
            }])
            .unwrap_or(vec![json!({ "harper-ls": {} })]);

        if let Some(first) = new_config.pop() {
            self.update_config_from_obj(first);
        }
    }

    /// Aborts a pending diagnostic run, e.g. because the document was changed.
    fn abort_pending_diagnostics(&self, uri: &Uri) {
        self.pending_diagnostics.lock().unwrap().remove(uri);
    }

    /// Schedule diagnostics in `delay_ms` milliseconds
    /// Configure this with the `diagnosticDelayMs` option.
    /// ```toml
    /// [language-server.harper-ls.config.harper-ls]
    /// diagnosticDelayMs = 1000
    /// ```
    pub fn schedule_diagnostics(&self, uri: &Uri, delay_ms: u64) {
        let task_uri = uri.clone();
        let backend = self.clone();
        let (sender, dropped) = mpsc::channel();
        self.pending_diagnostics
            .lock()
            .unwrap()
            .insert(uri.clone(), sender);

        thread::spawn(move || {
            let waited = dropped.recv_timeout(Duration::from_millis(delay_ms));
            if waited == Err(RecvTimeoutError::Timeout) {
                // While this waited for the document, it can have been closed or changed.
                let is_wanted = || dropped.try_recv() == Err(TryRecvError::Empty);
                backend.publish_diagnostics_if(&task_uri, is_wanted);
            }
        });
    }
}

impl LanguageServer for Backend {
    fn initialize(&self, params: InitializeParams) -> JsonResult<InitializeResult> {
        let versioned = params
            .capabilities
            .as_ref()
            .and_then(|capabilities| capabilities.get("workspace"))
            .and_then(|workspace| workspace.get("workspaceEdit"))
            .and_then(|edits| edits.get("documentChanges"))
            .and_then(Value::as_bool)
            == Some(true);
        self.supports_document_changes
            .store(versioned, Ordering::Relaxed);
        // Set on every attempt, so a cancelled attempt's root does not outlast a retry.
        let root = params
            .workspace_folders
            .as_ref()
            // We take the first workspace folder
            .and_then(|v| v.first())
            .map(|f| &f.uri)
            // Or failing that, the root_uri (which is deprecated in favour of workspace_folders)
            .or(
                #[allow(deprecated)]
                params.root_uri.as_ref(),
            )
            .and_then(|u| u.to_file_path())
            // Or failing that, the root_path (which is deprecated in favour of root_uri)
            .or(
                #[allow(deprecated)]
                params.root_path.as_deref().map(PathBuf::from),
            )
            .unwrap_or_else(|| PathBuf::from("."));
        // Save the workspace root away for use during the configuration step
        *self.root.write().unwrap() = root;

        Ok(InitializeResult {
            server_info: Some(ServerInfo {
                name: "harper-ls".to_owned(),
                version: Some(ls_version().to_owned()),
            }),
            capabilities: ServerCapabilities {
                code_action_provider: Some(CodeActionProviderCapability::Simple(true)),
                execute_command_provider: Some(ExecuteCommandOptions {
                    commands: vec![
                        "HarperRecordLint".to_owned(),
                        "HarperAddToUserDict".to_owned(),
                        "HarperAddToWSDict".to_owned(),
                        "HarperAddToFileDict".to_owned(),
                        "HarperOpen".to_owned(),
                        "HarperIgnoreLint".to_owned(),
                    ],
                    ..Default::default()
                }),
                text_document_sync: Some(TextDocumentSyncCapability::Options(
                    TextDocumentSyncOptions {
                        open_close: Some(true),
                        change: Some(TextDocumentSyncKind::FULL),
                        will_save: None,
                        will_save_wait_until: None,
                        save: Some(TextDocumentSyncSaveOptions::Supported(true)),
                    },
                )),
            },
        })
    }

    fn initialized(&self, _: InitializedParams) {
        self.client
            .log_message(MessageType::INFO, "Server initialized!");

        self.pull_config();

        let did_change_watched_files = Registration {
            id: "workspace/didChangeWatchedFiles".to_owned(),
            method: "workspace/didChangeWatchedFiles".to_owned(),
            register_options: Some(harper_json::to_value(
                &DidChangeWatchedFilesRegistrationOptions {
                    watchers: vec![FileSystemWatcher {
                        glob_pattern: GlobPattern::String("**/*".to_owned()),
                        kind: Some(WatchKind::DELETE),
                    }],
                },
            )),
        };
        if let Err(err) = self
            .client
            .register_capability(vec![did_change_watched_files])
        {
            warn!("Unable to register watch file capability: {}", err);
        }
    }

    fn did_open(&self, params: DidOpenTextDocumentParams) {
        let updated = self.update_document(
            &params.text_document.uri,
            Some(&params.text_document.text),
            Some(&params.text_document.language_id),
            Some(params.text_document.version),
        );
        if let Err(err) = updated {
            error!("{err}");
        }

        self.publish_diagnostics_immediately(&params.text_document.uri);
    }

    fn did_change(&self, params: DidChangeTextDocumentParams) {
        let Some(last) = params.content_changes.last() else {
            return;
        };

        let updated = self.update_document(
            &params.text_document.uri,
            Some(&last.text),
            None,
            Some(params.text_document.version),
        );
        if let Err(err) = updated {
            error!("{err}");
        }

        let delay_ms = self.config.read().unwrap().diagnostic_delay_ms;
        if delay_ms > 0 {
            // Diagnostics delay is configured, abort pending diagnostic task
            // and schedule a new diagnostic run in delay_ms milliseconds.
            self.abort_pending_diagnostics(&params.text_document.uri);
            self.schedule_diagnostics(&params.text_document.uri, delay_ms);
        } else {
            self.publish_diagnostics(&params.text_document.uri);
        }
    }

    fn did_close(&self, _params: DidCloseTextDocumentParams) {
        let uri = _params.text_document.uri;
        let mut doc_lock = self.doc_state.lock().unwrap();
        doc_lock.remove(&uri);
        self.abort_pending_diagnostics(&uri);
        self.client.publish_diagnostics(PublishDiagnosticsParams {
            uri: uri.clone(),
            diagnostics: vec![],
            version: None,
        });
    }

    fn did_change_watched_files(&self, params: DidChangeWatchedFilesParams) {
        let mut doc_lock = self.doc_state.lock().unwrap();
        let mut uris_to_clear = Vec::new();

        for change in &params.changes {
            if change.typ != FileChangeType::DELETED {
                continue;
            }

            doc_lock.retain(|uri, _| {
                // `change.uri` could be a directory so use `starts_with` instead of `==`.
                let to_remove = uri.as_str().starts_with(change.uri.as_str());

                if to_remove {
                    uris_to_clear.push(uri.clone());
                }

                !to_remove
            });
        }

        for uri in &uris_to_clear {
            self.abort_pending_diagnostics(uri);
            self.client.publish_diagnostics(PublishDiagnosticsParams {
                uri: uri.clone(),
                diagnostics: vec![],
                version: None,
            });
        }
    }

    fn execute_command(&self, params: ExecuteCommandParams) -> JsonResult<Option<Value>> {
        // An argument that is not a string counts as missing.
        let mut string_args = params
            .arguments
            .iter()
            .map_while(|v| harper_json::from_value::<String>(v.clone()).ok());

        let Some(first) = string_args.next() else {
            return Ok(None);
        };

        info!("Received command: \"{}\"", params.command.as_str());

        match params.command.as_str() {
            "HarperRecordLint" => {
                let Ok(kind) = harper_json::from_str(&first) else {
                    error!("Unable to deserialize RecordKind.");
                    return Ok(None);
                };

                let record = Record::now(kind);

                let mut stats = self.stats.write().unwrap();
                stats.records.push(record);
            }
            "HarperAddToUserDict" => {
                let word = &first.chars().collect::<Vec<_>>();

                let Some(second) = string_args.next() else {
                    return Ok(None);
                };

                let Ok(file_uri) = second.parse() else {
                    error!("Unable to parse URL from command: {second}");
                    return Ok(None);
                };

                let mut dict = self.load_user_dictionary();
                dict.append_word(word, DictWordMetadata::default());
                self.save_user_dictionary(dict)
                    .map_err(|err| error!("{err}"))
                    .err();
                self.refresh_document(&file_uri)
                    .map_err(|err| error!("{err}"))
                    .err();
                self.publish_diagnostics_immediately(&file_uri);
            }
            "HarperAddToWSDict" => {
                let word = &first.chars().collect::<Vec<_>>();

                let Some(second) = string_args.next() else {
                    return Ok(None);
                };

                let Ok(file_uri) = second.parse() else {
                    error!("Unable to parse URL from command: {second}");
                    return Ok(None);
                };

                let mut dict = self.load_workspace_dictionary();
                dict.append_word(word, DictWordMetadata::default());
                self.save_workspace_dictionary(dict)
                    .map_err(|err| error!("{err}"))
                    .err();
                self.refresh_document(&file_uri)
                    .map_err(|err| error!("{err}"))
                    .err();
                self.publish_diagnostics_immediately(&file_uri);
            }
            "HarperAddToFileDict" => {
                let word = &first.chars().collect::<Vec<_>>();

                let Some(second) = string_args.next() else {
                    return Ok(None);
                };

                let Ok(file_uri) = second.parse() else {
                    error!("Unable to parse URL from command: {second}");
                    return Ok(None);
                };

                let mut dict = match self
                    .load_file_dictionary(&file_uri)
                    .map_err(|err| error!("{err}"))
                {
                    Ok(dict) => dict,
                    Err(_) => {
                        return Ok(None);
                    }
                };
                dict.append_word(word, DictWordMetadata::default());

                self.save_file_dictionary(&file_uri, dict)
                    .map_err(|err| error!("{err}"))
                    .err();
                self.refresh_document(&file_uri)
                    .map_err(|err| error!("{err}"))
                    .err();
                self.publish_diagnostics_immediately(&file_uri);
            }
            "HarperOpen" if !is_web_address(&first) => {
                self.client
                    .log_message(MessageType::ERROR, "Only http and https URLs can be opened");
                error!("Refused to open something that is not a web address: {first}");
            }
            "HarperOpen" => match harper_os::open_url(&first) {
                Ok(()) => {
                    let message = format!(r#"Opened "{first}""#);

                    self.client.log_message(MessageType::INFO, &message);

                    info!("{}", message);
                }
                Err(err) => {
                    self.client
                        .log_message(MessageType::ERROR, "Unable to open URL");
                    error!("Unable to open URL: {}", err);
                }
            },
            "HarperIgnoreLint" => {
                let Ok(uri) = first.parse() else {
                    error!("Unable to parse URL from command: {first}");
                    return Ok(None);
                };

                let Some(second) = params.arguments.into_iter().nth(1) else {
                    error!("Not enough arguments to HarperIgnoreLint");
                    return Ok(None);
                };

                let Ok(lint) = harper_json::from_value(second) else {
                    error!("Unable to parse lint.");
                    return Ok(None);
                };

                let mut doc_lock = self.doc_state.lock().unwrap();
                let Some(doc_state) = doc_lock.get_mut(&uri) else {
                    error!("Requested document has not been loaded.");
                    return Ok(None);
                };

                doc_state.ignore_lint(&lint);
                if let Err(_err) = self.save_ignored_lints(&uri, &doc_state.ignored_lints) {
                    error!("Unable to save ignored lints.");
                    return Ok(None);
                }

                drop(doc_lock);

                self.publish_diagnostics_immediately(&uri);
            }
            _ => (),
        }

        Ok(None)
    }

    fn did_change_configuration(&self, params: DidChangeConfigurationParams) {
        self.update_config_from_obj(params.settings);

        let uris: Vec<Uri> = {
            let mut doc_lock = self.doc_state.lock().unwrap();
            let config_lock = self.config.read().unwrap();

            for doc in doc_lock.values_mut() {
                info!("Constructing new LintGroup for updated configuration.");
                doc.linter = LintGroup::new_curated(doc.dict.clone(), config_lock.dialect)
                    .with_lint_config(config_lock.lint_config.clone());
            }

            doc_lock.keys().cloned().collect()
        };

        for uri in uris {
            self.refresh_document(&uri)
                .map_err(|err| error!("{err}"))
                .err();
            self.publish_diagnostics_immediately(&uri);
        }
    }

    fn code_action(
        &self,
        params: CodeActionParams,
        is_cancelled: &AtomicBool,
    ) -> JsonResult<Option<CodeActionResponse>> {
        let actions =
            self.generate_code_actions(&params.text_document.uri, params.range, is_cancelled)?;

        Ok(Some(actions))
    }

    fn shutdown(&self) -> JsonResult<()> {
        let doc_states = self.doc_state.lock().unwrap();

        // Clears the diagnostics for open buffers.
        for uri in doc_states.keys() {
            self.abort_pending_diagnostics(uri);
            let result = PublishDiagnosticsParams {
                uri: uri.clone(),
                diagnostics: vec![],
                version: None,
            };

            self.client.publish_diagnostics(result);
        }

        if self.save_stats().is_err() {
            error!("Unable to save stats.")
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{RecvTimeoutError, channel};
    use std::thread;
    use std::time::Duration;

    use super::Backend;
    use crate::config::Config;
    use crate::lsp::Client;
    use crate::lsp::types::Uri;

    #[test]
    fn a_closed_document_gets_no_late_diagnostics() {
        let (out, messages) = channel();
        let backend = Backend::new(Client::new(out), Config::default());
        let uri: Uri = "untitled:Untitled-1".parse().unwrap();

        // The time is over while another thread has the documents, and closes this one.
        let documents = backend.doc_state.lock().unwrap();
        backend.schedule_diagnostics(&uri, 0);
        thread::sleep(Duration::from_millis(100));
        backend.abort_pending_diagnostics(&uri);
        drop(documents);

        let next = messages.recv_timeout(Duration::from_millis(300));
        assert_eq!(next, Err(RecvTimeoutError::Timeout));

        // Without that, they are published.
        backend.schedule_diagnostics(&uri, 0);
        assert!(messages.recv_timeout(Duration::from_secs(5)).is_ok());
    }
}
