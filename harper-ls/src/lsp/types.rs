//! The Language Server Protocol messages harper-ls sends and receives, with the field names and
//! value encodings of the protocol's JSON.

use std::borrow::Cow;
use std::collections::HashMap;

use harper_json::Value;
use harper_json::{Deserialize, Serialize};

pub use super::uri::Uri;

/// A zero-based line and UTF-16 character offset.
#[derive(Debug, Eq, PartialEq, Ord, PartialOrd, Copy, Clone, Default, Deserialize, Serialize)]
pub struct Position {
    pub line: u32,
    pub character: u32,
}

#[derive(Debug, Eq, PartialEq, Copy, Clone, Default, Deserialize, Serialize)]
pub struct Range {
    pub start: Position,
    pub end: Position,
}

/// A number the protocol uses as an enumeration.
macro_rules! numeric_enum {
    ($(#[$doc:meta])* $name:ident { $($constant:ident = $value:expr),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Eq, PartialEq, Copy, Clone, Hash, Deserialize, Serialize)]
        pub struct $name(pub i32);

        impl $name {
            $(pub const $constant: Self = Self($value);)*
        }
    };
}

numeric_enum!(DiagnosticSeverity {
    ERROR = 1,
    WARNING = 2,
    INFORMATION = 3,
    HINT = 4,
});

numeric_enum!(MessageType {
    ERROR = 1,
    INFO = 3,
});

numeric_enum!(TextDocumentSyncKind { FULL = 1 });

numeric_enum!(FileChangeType { DELETED = 3 });

numeric_enum!(
    /// Which file events a watcher reports: a sum of create (1), change (2) and delete (4).
    WatchKind { DELETE = 4 }
);

#[derive(Debug, PartialEq, Clone, Default, Serialize)]
#[json(rename_all = "camelCase", skip_none)]
pub struct Diagnostic {
    pub range: Range,
    pub severity: Option<DiagnosticSeverity>,
    pub code: Option<String>,
    pub code_description: Option<Value>,
    pub source: Option<String>,
    pub message: String,
    pub related_information: Option<Vec<Value>>,
    pub tags: Option<Vec<i32>>,
    pub data: Option<Value>,
}

#[derive(Debug, PartialEq, Clone, Default, Deserialize, Serialize)]
#[json(skip_none)]
pub struct Command {
    pub title: String,
    pub command: String,
    pub arguments: Option<Vec<Value>>,
}

impl Command {
    pub fn new(title: String, command: String, arguments: Option<Vec<Value>>) -> Self {
        Self {
            title,
            command,
            arguments,
        }
    }
}

#[derive(Debug, Eq, PartialEq, Clone, Default, Deserialize, Serialize)]
#[json(rename_all = "camelCase")]
pub struct TextEdit {
    pub range: Range,
    pub new_text: String,
}

#[derive(Debug, PartialEq, Clone, Default, Deserialize, Serialize)]
#[json(rename_all = "camelCase", skip_none)]
pub struct WorkspaceEdit {
    pub changes: Option<HashMap<Uri, Vec<TextEdit>>>,
    pub document_changes: Option<Value>,
    pub change_annotations: Option<Value>,
}

#[derive(Debug, Eq, PartialEq, Clone, Serialize)]
pub struct CodeActionKind(pub Cow<'static, str>);

impl CodeActionKind {
    pub const QUICKFIX: Self = Self(Cow::Borrowed("quickfix"));
}

#[derive(Debug, PartialEq, Clone, Default, Serialize)]
#[json(rename_all = "camelCase", skip_none)]
pub struct CodeAction {
    pub title: String,
    pub kind: Option<CodeActionKind>,
    pub diagnostics: Option<Vec<Diagnostic>>,
    pub edit: Option<WorkspaceEdit>,
    pub command: Option<Command>,
    pub is_preferred: Option<bool>,
    pub disabled: Option<Value>,
    pub data: Option<Value>,
}

#[derive(Debug, PartialEq, Clone, Serialize)]
#[json(untagged)]
pub enum CodeActionOrCommand {
    Command(Command),
    CodeAction(Box<CodeAction>),
}

pub type CodeActionResponse = Vec<CodeActionOrCommand>;

#[derive(Debug, PartialEq, Clone, Deserialize, Serialize)]
pub struct WorkspaceFolder {
    pub uri: Uri,
    pub name: String,
}

/// The parts of the `initialize` request harper-ls reads.
#[derive(Debug, PartialEq, Clone, Default, Deserialize)]
#[json(rename_all = "camelCase")]
pub struct InitializeParams {
    #[json(default)]
    pub capabilities: Option<Value>,
    #[json(default)]
    pub workspace_folders: Option<Vec<WorkspaceFolder>>,
    #[json(default)]
    pub root_uri: Option<Uri>,
    #[json(default)]
    pub root_path: Option<String>,
}

#[derive(Debug, PartialEq, Clone, Default, Deserialize, Serialize)]
pub struct InitializedParams {}

#[derive(Debug, PartialEq, Clone, Default, Serialize)]
#[json(rename_all = "camelCase", skip_none)]
pub struct InitializeResult {
    pub capabilities: ServerCapabilities,
    pub server_info: Option<ServerInfo>,
}

#[derive(Debug, PartialEq, Clone, Default, Serialize)]
#[json(skip_none)]
pub struct ServerInfo {
    pub name: String,
    pub version: Option<String>,
}

#[derive(Debug, PartialEq, Clone, Default, Serialize)]
#[json(rename_all = "camelCase", skip_none)]
pub struct ServerCapabilities {
    pub text_document_sync: Option<TextDocumentSyncCapability>,
    pub code_action_provider: Option<CodeActionProviderCapability>,
    pub execute_command_provider: Option<ExecuteCommandOptions>,
}

#[derive(Debug, PartialEq, Clone, Serialize)]
#[json(untagged)]
pub enum TextDocumentSyncCapability {
    Options(TextDocumentSyncOptions),
}

#[derive(Debug, PartialEq, Clone, Default, Serialize)]
#[json(rename_all = "camelCase", skip_none)]
pub struct TextDocumentSyncOptions {
    pub open_close: Option<bool>,
    pub change: Option<TextDocumentSyncKind>,
    pub will_save: Option<bool>,
    pub will_save_wait_until: Option<bool>,
    pub save: Option<TextDocumentSyncSaveOptions>,
}

#[derive(Debug, PartialEq, Clone, Serialize)]
#[json(untagged)]
pub enum TextDocumentSyncSaveOptions {
    Supported(bool),
}

#[derive(Debug, PartialEq, Clone, Serialize)]
#[json(untagged)]
pub enum CodeActionProviderCapability {
    Simple(bool),
}

#[derive(Debug, PartialEq, Clone, Default, Serialize)]
#[json(rename_all = "camelCase", skip_none)]
pub struct ExecuteCommandOptions {
    pub commands: Vec<String>,
    pub work_done_progress: Option<bool>,
}

#[derive(Debug, PartialEq, Clone, Deserialize, Serialize)]
#[json(rename_all = "camelCase")]
pub struct TextDocumentItem {
    pub uri: Uri,
    pub language_id: String,
    pub version: i32,
    pub text: String,
}

#[derive(Debug, PartialEq, Clone, Deserialize, Serialize)]
pub struct TextDocumentIdentifier {
    pub uri: Uri,
}

#[derive(Debug, PartialEq, Clone, Deserialize, Serialize)]
pub struct VersionedTextDocumentIdentifier {
    pub uri: Uri,
    pub version: i32,
}

#[derive(Debug, PartialEq, Clone, Deserialize, Serialize)]
#[json(rename_all = "camelCase")]
pub struct DidOpenTextDocumentParams {
    pub text_document: TextDocumentItem,
}

#[derive(Debug, PartialEq, Clone, Deserialize, Serialize)]
#[json(rename_all = "camelCase")]
pub struct TextDocumentContentChangeEvent {
    #[json(default, skip_none)]
    pub range: Option<Range>,
    #[json(default, skip_none)]
    pub range_length: Option<u32>,
    pub text: String,
}

#[derive(Debug, PartialEq, Clone, Deserialize, Serialize)]
#[json(rename_all = "camelCase")]
pub struct DidChangeTextDocumentParams {
    pub text_document: VersionedTextDocumentIdentifier,
    pub content_changes: Vec<TextDocumentContentChangeEvent>,
}

#[derive(Debug, PartialEq, Clone, Deserialize, Serialize)]
#[json(rename_all = "camelCase")]
pub struct DidCloseTextDocumentParams {
    pub text_document: TextDocumentIdentifier,
}

#[derive(Debug, PartialEq, Clone, Deserialize, Serialize)]
pub struct FileEvent {
    pub uri: Uri,
    #[json(rename = "type")]
    pub typ: FileChangeType,
}

#[derive(Debug, PartialEq, Clone, Deserialize, Serialize)]
pub struct DidChangeWatchedFilesParams {
    pub changes: Vec<FileEvent>,
}

#[derive(Debug, PartialEq, Clone, Deserialize, Serialize)]
pub struct DidChangeConfigurationParams {
    pub settings: Value,
}

#[derive(Debug, PartialEq, Clone, Deserialize, Serialize)]
pub struct ExecuteCommandParams {
    pub command: String,
    #[json(default)]
    pub arguments: Vec<Value>,
}

/// The parts of the `textDocument/codeAction` request harper-ls reads.
#[derive(Debug, PartialEq, Clone, Deserialize)]
#[json(rename_all = "camelCase")]
pub struct CodeActionParams {
    pub text_document: TextDocumentIdentifier,
    pub range: Range,
}

#[derive(Debug, PartialEq, Clone, Serialize)]
#[json(skip_none)]
pub struct PublishDiagnosticsParams {
    pub uri: Uri,
    pub diagnostics: Vec<Diagnostic>,
    pub version: Option<i32>,
}

#[derive(Debug, PartialEq, Clone, Serialize)]
pub struct LogMessageParams {
    #[json(rename = "type")]
    pub typ: MessageType,
    pub message: String,
}

#[derive(Debug, PartialEq, Clone, Default, Serialize)]
#[json(rename_all = "camelCase", skip_none)]
pub struct ConfigurationItem {
    pub scope_uri: Option<Uri>,
    pub section: Option<String>,
}

#[derive(Debug, PartialEq, Clone, Serialize)]
pub struct ConfigurationParams {
    pub items: Vec<ConfigurationItem>,
}

#[derive(Debug, PartialEq, Clone, Serialize)]
#[json(rename_all = "camelCase", skip_none)]
pub struct Registration {
    pub id: String,
    pub method: String,
    pub register_options: Option<Value>,
}

#[derive(Debug, PartialEq, Clone, Serialize)]
pub struct RegistrationParams {
    pub registrations: Vec<Registration>,
}

#[derive(Debug, PartialEq, Clone, Serialize)]
#[json(untagged)]
pub enum GlobPattern {
    String(String),
}

#[derive(Debug, PartialEq, Clone, Serialize)]
#[json(rename_all = "camelCase", skip_none)]
pub struct FileSystemWatcher {
    pub glob_pattern: GlobPattern,
    pub kind: Option<WatchKind>,
}

#[derive(Debug, PartialEq, Clone, Serialize)]
pub struct DidChangeWatchedFilesRegistrationOptions {
    pub watchers: Vec<FileSystemWatcher>,
}
