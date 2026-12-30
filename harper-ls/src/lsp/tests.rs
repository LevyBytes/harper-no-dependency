use std::io::{BufRead, BufReader, PipeReader, PipeWriter, Read, Write, pipe};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::Duration;

use harper_json::{Value, json};
use harper_tempdir::tempdir;

use super::jsonrpc::{Error, Result};
use super::types::*;
use super::{Client, LanguageServer, serve};
use crate::backend::Backend;
use crate::config::Config;

/// A server that answers simply, to exercise the protocol around it.
struct Probe {
    client: Client,
    /// The last command, which says what the next `shutdown` does.
    command: Mutex<String>,
}

impl LanguageServer for Probe {
    fn initialize(&self, params: InitializeParams) -> Result<InitializeResult> {
        // A root path of "slow" stands for slow work, to be cancelled.
        if params.root_path.as_deref() == Some("slow") {
            thread::sleep(Duration::from_secs(30));
        }
        Ok(InitializeResult {
            server_info: Some(ServerInfo {
                name: "probe".to_owned(),
                version: None,
            }),
            ..Default::default()
        })
    }

    fn initialized(&self, _: InitializedParams) {
        let settings = self
            .client
            .configuration(vec![ConfigurationItem::default()]);
        let message = match settings {
            Ok(values) => harper_json::to_string(&values),
            Err(err) => err.to_string(),
        };
        self.client.log_message(MessageType::INFO, message);
    }

    fn shutdown(&self) -> Result<()> {
        let command = std::mem::take(&mut *self.command.lock().unwrap());
        match command.as_str() {
            // To be cancelled, once it says that it has taken the command.
            "slow shutdown" => {
                self.client.log_message(MessageType::INFO, "shutting down");
                thread::sleep(Duration::from_secs(30));
            }
            "failing shutdown" => return Err(Error::internal_error()),
            _ => {}
        }
        Ok(())
    }

    fn did_open(&self, params: DidOpenTextDocumentParams) {
        self.client.publish_diagnostics(PublishDiagnosticsParams {
            uri: params.text_document.uri,
            diagnostics: vec![],
            version: None,
        });
    }

    fn did_change(&self, _: DidChangeTextDocumentParams) {}
    fn did_close(&self, _: DidCloseTextDocumentParams) {}
    fn did_change_watched_files(&self, _: DidChangeWatchedFilesParams) {}
    fn did_change_configuration(&self, _: DidChangeConfigurationParams) {}

    fn execute_command(&self, params: ExecuteCommandParams) -> Result<Option<Value>> {
        if params.command == "slow" {
            thread::sleep(Duration::from_millis(200));
        }
        *self.command.lock().unwrap() = params.command;
        Ok(None)
    }

    fn code_action(
        &self,
        params: CodeActionParams,
        _: &AtomicBool,
    ) -> Result<Option<CodeActionResponse>> {
        // Line 99 stands for slow work, to be cancelled; lines 96 to 98 take a moment.
        let delay = match params.range.start.line {
            99 => Duration::from_secs(30),
            98 => Duration::from_millis(200),
            97 => Duration::from_millis(600),
            96 => Duration::from_millis(50),
            _ => Duration::ZERO,
        };
        thread::sleep(delay);
        Ok(Some(vec![]))
    }
}

/// The other side of the protocol.
struct Peer {
    writer: PipeWriter,
    messages: Receiver<Value>,
}

impl Peer {
    fn send(&mut self, message: Value) {
        let body = harper_json::to_string(&message);
        write!(self.writer, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    }

    fn receive(&mut self) -> Value {
        self.messages
            .recv_timeout(Duration::from_secs(5))
            .expect("the server sends a message")
    }

    fn request(&mut self, id: i64, method: &str, params: Value) -> Value {
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        self.receive()
    }

    /// The server stops, which also ends its output, and sends nothing before.
    fn sees_the_end(&self) {
        let next = self.messages.recv_timeout(Duration::from_secs(5));
        assert_eq!(next, Err(RecvTimeoutError::Disconnected));
    }
}

fn read_message(reader: &mut BufReader<PipeReader>) -> Option<Value> {
    let mut length = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap() == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        let (name, value) = line.split_once(':').unwrap();
        assert_eq!(name, "Content-Length");
        length = value.trim().parse().unwrap();
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    Some(harper_json::from_slice(&body).unwrap())
}

fn start() -> Peer {
    start_with(|client| Probe {
        client,
        command: Mutex::default(),
    })
}

fn start_with<S: LanguageServer>(build: impl FnOnce(Client) -> S + Send + 'static) -> Peer {
    let (server_reader, writer) = pipe().unwrap();
    let (reader, server_writer) = pipe().unwrap();
    thread::spawn(move || serve(server_reader, server_writer, build));

    let (sender, messages) = channel();
    thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        while let Some(message) = read_message(&mut reader) {
            let _ = sender.send(message);
        }
    });
    Peer { writer, messages }
}

fn initialized_peer() -> Peer {
    let mut peer = start();
    let response = peer.request(1, "initialize", json!({}));
    assert_eq!(response["result"]["serverInfo"]["name"], "probe");
    peer
}

#[test]
fn refuses_requests_before_initialize() {
    let mut peer = start();
    let response = peer.request(1, "workspace/executeCommand", json!({"command": "x"}));
    assert_eq!(response["id"], 1);
    assert_eq!(response["error"]["code"], -32002);
    assert_eq!(response["error"]["message"], "Server not initialized");
}

#[test]
fn refuses_malformed_messages() {
    let mut peer = initialized_peer();
    let shutdown = |id: Value| json!({"jsonrpc": "2.0", "id": id, "method": "shutdown"});
    for (message, id) in [
        (json!({"id": 2, "method": "shutdown"}), json!(2)),
        (json!({"jsonrpc": "1.0", "method": "exit"}), Value::Null),
        (shutdown(json!(true)), Value::Null),
        (shutdown(json!({"a": 1})), Value::Null),
        // Two of these could not be told apart.
        (shutdown(Value::Null), Value::Null),
        // A response, whose ID the client would take for one of its own.
        (json!({"id": 3, "result": null}), Value::Null),
        (json!([]), Value::Null),
    ] {
        peer.send(message);
        let response = peer.receive();
        assert_eq!(response["id"], id);
        assert_eq!(response["error"]["code"], -32600);
    }

    // None of them stopped the server.
    peer.send(shutdown(json!("last")));
    let response = peer.receive();
    assert_eq!(response["id"], "last");
    assert!(response.get("error").is_none());
}

#[test]
fn lifecycle() {
    let mut peer = initialized_peer();

    let again = peer.request(2, "initialize", json!({}));
    assert_eq!(again["error"]["code"], -32600);

    let unknown = peer.request(3, "textDocument/hover", json!({}));
    assert_eq!(unknown["error"]["code"], -32601);
    assert_eq!(unknown["error"]["data"], "textDocument/hover");

    peer.send(json!({"jsonrpc": "2.0", "id": 4, "method": "workspace/executeCommand"}));
    let missing = peer.receive();
    assert_eq!(missing["error"]["code"], -32602);
    assert_eq!(missing["error"]["message"], "Missing params field");

    let shutdown = peer.request(5, "shutdown", Value::Null);
    assert_eq!(shutdown["result"], Value::Null);
    assert!(shutdown.get("error").is_none());

    let after = peer.request(6, "workspace/executeCommand", json!({"command": "x"}));
    assert_eq!(after["error"]["code"], -32600);

    peer.send(json!({"jsonrpc": "2.0", "method": "exit"}));
    peer.sees_the_end();
}

#[test]
fn server_requests_reach_the_client_and_back() {
    let mut peer = initialized_peer();
    peer.send(json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}));

    let request = peer.receive();
    assert_eq!(request["method"], "workspace/configuration");
    assert_eq!(request["params"], json!({"items": [{}]}));
    let id = request["id"].clone();
    peer.send(json!({"jsonrpc": "2.0", "id": id, "result": [{"harper-ls": {"x": 1}}]}));

    let log = peer.receive();
    assert_eq!(log["method"], "window/logMessage");
    assert_eq!(log["params"]["type"], 3);
    assert_eq!(log["params"]["message"], r#"[{"harper-ls":{"x":1}}]"#);
}

#[test]
fn notifications_run_in_order() {
    let mut peer = initialized_peer();
    for n in 0..20 {
        peer.send(json!({
            "jsonrpc": "2.0",
            "method": "textDocument/didOpen",
            "params": {"textDocument": {
                "uri": format!("file:///doc{n}.md"),
                "languageId": "markdown",
                "version": 1,
                "text": "x"
            }}
        }));
    }
    for n in 0..20 {
        let published = peer.receive();
        assert_eq!(published["method"], "textDocument/publishDiagnostics");
        assert_eq!(published["params"]["uri"], format!("file:///doc{n}.md"));
        assert_eq!(published["params"]["diagnostics"], json!([]));
    }
}

#[test]
fn cancelled_requests_answer_canceled() {
    let mut peer = initialized_peer();
    let range = json!({"start": {"line": 99, "character": 0}, "end": {"line": 99, "character": 1}});
    peer.send(json!({
        "jsonrpc": "2.0",
        "id": 7,
        "method": "textDocument/codeAction",
        "params": {"textDocument": {"uri": "file:///a.md"}, "range": range, "context": {"diagnostics": []}}
    }));
    peer.send(json!({"jsonrpc": "2.0", "method": "$/cancelRequest", "params": {"id": 7}}));
    let response = peer.receive();
    assert_eq!(response["id"], 7);
    assert_eq!(response["error"]["code"], -32800);
}

/// What a command changes stays, so it cannot be answered as if nothing had happened.
#[test]
fn a_command_is_not_cancelled() {
    let mut peer = initialized_peer();
    let params = json!({"command": "slow"});
    peer.send(
        json!({"jsonrpc": "2.0", "id": 2, "method": "workspace/executeCommand", "params": params}),
    );
    peer.send(json!({"jsonrpc": "2.0", "method": "$/cancelRequest", "params": {"id": 2}}));
    let response = peer.receive();
    assert_eq!(response["id"], 2);
    assert_eq!(response["result"], Value::Null);
    assert!(response.get("error").is_none());
}

#[test]
fn shutdown_with_bad_params_leaves_the_server_running() {
    let mut peer = initialized_peer();
    let response = peer.request(2, "shutdown", json!({"unexpected": true}));
    assert_eq!(response["error"]["code"], -32602);
    let response = peer.request(3, "workspace/executeCommand", json!({"command": "x"}));
    assert_eq!(response["result"], Value::Null);
    assert!(response.get("error").is_none());
    let response = peer.request(4, "shutdown", Value::Null);
    assert_eq!(response["result"], Value::Null);
}

#[test]
fn a_shutdown_without_success_leaves_the_server_running() {
    let mut peer = initialized_peer();

    // Asks the server for a command, and says whether it is still there to follow it.
    fn follows(peer: &mut Peer, id: i64, command: &str) -> bool {
        let params = json!({"command": command});
        let response = peer.request(id, "workspace/executeCommand", params);
        assert_eq!(response["id"], id);
        match response.get("error") {
            Some(error) => {
                assert_eq!(error["code"], -32600);
                false
            }
            None => true,
        }
    }

    assert!(follows(&mut peer, 2, "slow shutdown"));
    peer.send(json!({"jsonrpc": "2.0", "id": 3, "method": "shutdown"}));
    assert_eq!(peer.receive()["params"]["message"], "shutting down");
    assert!(!follows(&mut peer, 4, "during the shutdown"));
    peer.send(json!({"jsonrpc": "2.0", "method": "$/cancelRequest", "params": {"id": 3}}));
    let response = peer.receive();
    assert_eq!(response["id"], 3);
    assert_eq!(response["error"]["code"], -32800);

    assert!(follows(&mut peer, 5, "failing shutdown"));
    let response = peer.request(6, "shutdown", Value::Null);
    assert_eq!(response["error"]["code"], -32603);

    assert!(follows(&mut peer, 7, ""));
    let response = peer.request(8, "shutdown", Value::Null);
    assert!(response.get("error").is_none());
    assert!(!follows(&mut peer, 9, ""));
}

#[test]
fn a_message_whose_end_is_unknown_stops_the_server() {
    for header in [
        "Content-Length: x",
        "Content-Length: -1",
        "Content-Length:",
        // Over what a computer can count, and over what a message may take.
        "Content-Length: 99999999999999999999999",
        "Content-Length: 1073741825",
        "Content-Type: application/vscode-jsonrpc",
        "{}",
    ] {
        let mut peer = initialized_peer();
        // Line endings before a header are no message.
        peer.writer.write_all(b"\r\n\r\n").unwrap();
        let response = peer.request(2, "workspace/executeCommand", json!({"command": "x"}));
        assert_eq!(response["id"], 2, "{header}");

        // The body could hold anything, so nothing after the header is taken for a message.
        let request = r#"{"jsonrpc":"2.0","id":3,"method":"shutdown"}"#;
        let next = format!("Content-Length: {}\r\n\r\n{request}", request.len());
        let input = format!("{header}\r\n\r\n{next}\r\n{next}");
        peer.writer.write_all(input.as_bytes()).unwrap();

        let response = peer.receive();
        assert_eq!(response["id"], Value::Null, "{header}");
        assert_eq!(response["error"]["code"], -32700, "{header}");
        peer.sees_the_end();
    }
}

#[test]
fn a_cancelled_initialize_can_be_sent_again() {
    let mut peer = start();
    peer.send(
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"rootPath": "slow"}}),
    );
    peer.send(json!({"jsonrpc": "2.0", "method": "$/cancelRequest", "params": {"id": 1}}));
    let response = peer.receive();
    assert_eq!(response["error"]["code"], -32800);
    let response = peer.request(2, "initialize", json!({}));
    assert_eq!(response["result"]["serverInfo"]["name"], "probe");
}

#[test]
fn a_reused_id_answers_only_its_own_request() {
    let mut peer = initialized_peer();
    let range = |line: u32| json!({"start": {"line": line, "character": 0}, "end": {"line": line, "character": 1}});
    let action = |line: u32| {
        json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "textDocument/codeAction",
            "params": {"textDocument": {"uri": "file:///a.md"}, "range": range(line), "context": {"diagnostics": []}}
        })
    };
    // The older request finishes first, but the id now belongs to the newer one, so only the
    // newer request's answer goes out, once it is done.
    let started = std::time::Instant::now();
    peer.send(action(98));
    peer.send(action(97));
    let response = peer.receive();
    assert_eq!(response["id"], 7);
    assert_eq!(response["result"], json!([]));
    assert!(started.elapsed() >= Duration::from_millis(500));
    let response = peer.request(8, "workspace/executeCommand", json!({"command": "x"}));
    assert_eq!(response["id"], 8);
}

#[test]
fn bad_json_is_a_parse_error() {
    let mut peer = start();
    let body = b"{not json";
    let framed = format!("Content-Length: {}\r\n\r\n", body.len());
    peer.writer.write_all(framed.as_bytes()).unwrap();
    peer.writer.write_all(body).unwrap();
    let response = peer.receive();
    assert_eq!(
        response,
        json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "Parse error"}})
    );
}

#[test]
fn wire_shapes() {
    let result = InitializeResult {
        server_info: Some(ServerInfo {
            name: "harper-ls".to_owned(),
            version: Some("1".to_owned()),
        }),
        capabilities: ServerCapabilities {
            code_action_provider: Some(CodeActionProviderCapability::Simple(true)),
            execute_command_provider: Some(ExecuteCommandOptions {
                commands: vec!["HarperOpen".to_owned()],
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
    };
    assert_eq!(
        harper_json::to_value(&result),
        json!({
            "capabilities": {
                "codeActionProvider": true,
                "executeCommandProvider": {"commands": ["HarperOpen"]},
                "textDocumentSync": {"openClose": true, "change": 1, "save": true}
            },
            "serverInfo": {"name": "harper-ls", "version": "1"}
        })
    );

    let diagnostic = Diagnostic {
        range: Range {
            start: Position {
                line: 0,
                character: 1,
            },
            end: Position {
                line: 0,
                character: 4,
            },
        },
        severity: Some(DiagnosticSeverity::HINT),
        source: Some("Harper".to_owned()),
        code: Some("SpellCheck".to_owned()),
        message: "m".to_owned(),
        ..Default::default()
    };
    assert_eq!(
        harper_json::to_value(&diagnostic),
        json!({
            "range": {"start": {"line": 0, "character": 1}, "end": {"line": 0, "character": 4}},
            "severity": 4,
            "code": "SpellCheck",
            "source": "Harper",
            "message": "m"
        })
    );

    let uri: Uri = "file:///a.md".parse().unwrap();
    let action = CodeActionOrCommand::CodeAction(Box::new(CodeAction {
        title: "t".to_owned(),
        kind: Some(CodeActionKind::QUICKFIX),
        edit: Some(WorkspaceEdit {
            changes: Some([(uri, vec![])].into_iter().collect()),
            ..Default::default()
        }),
        ..Default::default()
    }));
    assert_eq!(
        harper_json::to_value(&action),
        json!({"title": "t", "kind": "quickfix", "edit": {"changes": {"file:///a.md": []}}})
    );

    let watcher = DidChangeWatchedFilesRegistrationOptions {
        watchers: vec![FileSystemWatcher {
            glob_pattern: GlobPattern::String("**/*".to_owned()),
            kind: Some(WatchKind::DELETE),
        }],
    };
    assert_eq!(
        harper_json::to_value(&watcher),
        json!({"watchers": [{"globPattern": "**/*", "kind": 4}]})
    );

    let event: FileEvent =
        harper_json::from_value(json!({"uri": "file:///a.md", "type": 3})).unwrap();
    assert_eq!(event.typ, FileChangeType::DELETED);
}

/// A request whose handler panics gets no answer at all.
#[test]
fn commands_with_bad_arguments_are_answered() {
    let mut peer = start_with(|client| Backend::new(client, Config::default()));
    let response = peer.request(1, "initialize", json!({}));
    assert_eq!(response["result"]["serverInfo"]["name"], "harper-ls");

    let mut id = 1;
    for command in [
        "HarperAddToUserDict",
        "HarperAddToWSDict",
        "HarperAddToFileDict",
    ] {
        for arguments in [
            json!([5]),
            json!(["word", 5]),
            json!(["word", "no address"]),
        ] {
            id += 1;
            let params = json!({"command": command, "arguments": arguments});
            let response = peer.request(id, "workspace/executeCommand", params);

            assert_eq!(response["id"], id);
            assert_eq!(response["result"], Value::Null);
            assert!(response.get("error").is_none());
        }
    }
}

#[test]
fn a_request_can_finish_at_the_end() {
    let mut peer = initialized_peer();
    let range = json!({"start": {"line": 96, "character": 0}, "end": {"line": 96, "character": 1}});
    let params = json!({"textDocument": {"uri": "file:///a.md"}, "range": range});
    peer.send(
        json!({"jsonrpc": "2.0", "id": 2, "method": "textDocument/codeAction", "params": params}),
    );
    peer.send(json!({"jsonrpc": "2.0", "method": "exit"}));
    assert_eq!(peer.receive()["id"], 2);
    peer.sees_the_end();
}

/// Settings that keep all files in one folder.
fn settings(folder: &Path, delay: u64) -> Value {
    let path = |name: &str| folder.join(name).to_str().unwrap().to_owned();
    json!([{"harper-ls": {
        "userDictPath": path("user.txt"),
        "workspaceDictPath": path("workspace.txt"),
        "fileDictPath": path("files"),
        "ignoredLintsPath": path("ignored"),
        "statsPath": path("stats.txt"),
        "diagnosticDelayMs": delay,
    }}])
}

/// Send a new text or new settings, and the settings when the server asks for them.
fn change(peer: &mut Peer, settings: &Value, method: &str, params: Value) {
    peer.send(json!({"jsonrpc": "2.0", "method": method, "params": params}));
    let asked = peer.receive();
    assert_eq!(asked["method"], "workspace/configuration");
    peer.send(json!({"jsonrpc": "2.0", "id": asked["id"].clone(), "result": settings.clone()}));
}

/// How many diagnostics a message has.
fn found(published: Value) -> usize {
    assert_eq!(published["method"], "textDocument/publishDiagnostics");
    published["params"]["diagnostics"].as_array().unwrap().len()
}

/// A shutdown can be sent again when the first one was cancelled or failed.
#[test]
fn statistics_are_saved_once() {
    let folder = tempdir().unwrap();
    let config = Config::from_lsp_config(folder.path(), settings(folder.path(), 0)[0].clone());
    let (sender, backends) = channel();
    let _peer = start_with(move |client| {
        let backend = Backend::new(client, config.unwrap());
        sender.send(backend.clone()).unwrap();
        backend
    });

    let backend = backends.recv().unwrap();
    let kind = r#"{"Lint":{"kind":"Spelling","context":[]}}"#;
    let params = json!({"command": "HarperRecordLint", "arguments": [kind]});
    backend
        .execute_command(harper_json::from_value(params).unwrap())
        .unwrap();
    backend.shutdown().unwrap();
    backend.shutdown().unwrap();
    let stats = std::fs::read_to_string(folder.path().join("stats.txt")).unwrap();
    assert_eq!(stats.lines().count(), 1, "{stats}");
}

/// Checks a document as an editor does, with a delay before the diagnostics.
#[test]
fn only_the_newest_text_gets_diagnostics() {
    let folder = tempdir().unwrap();
    let settings = settings(folder.path(), 300);
    let mut peer = start_with(|client| Backend::new(client, Config::default()));
    peer.request(1, "initialize", json!({}));

    let uri = "untitled:Untitled-1";
    let document =
        json!({"uri": uri, "languageId": "markdown", "version": 1, "text": "This is a test."});
    change(
        &mut peer,
        &settings,
        "textDocument/didOpen",
        json!({"textDocument": document}),
    );
    assert_eq!(found(peer.receive()), 0);

    for (version, text) in [
        (2, "This is an test."),
        (3, "This is an test. This is an test."),
    ] {
        let document = json!({"uri": uri, "version": version});
        let params = json!({"textDocument": document, "contentChanges": [{"text": text}]});
        change(&mut peer, &settings, "textDocument/didChange", params);
    }
    assert_eq!(found(peer.receive()), 2);

    // Closing the document drops what is still to come.
    let document = json!({"uri": uri, "version": 4});
    let params = json!({"textDocument": document, "contentChanges": [{"text": "An test."}]});
    change(&mut peer, &settings, "textDocument/didChange", params);
    let params = json!({"textDocument": {"uri": uri}});
    peer.send(json!({"jsonrpc": "2.0", "method": "textDocument/didClose", "params": params}));
    assert_eq!(found(peer.receive()), 0);
    thread::sleep(Duration::from_millis(400));
    peer.send(json!({"jsonrpc": "2.0", "method": "exit"}));
    peer.sees_the_end();
}

#[test]
fn code_actions_follow_a_preceding_change() {
    let folder = tempdir().unwrap();
    let settings = settings(folder.path(), 0);
    let mut peer = start_with(|client| Backend::new(client, Config::default()));
    peer.request(
        1,
        "initialize",
        json!({"capabilities": {"workspace": {"workspaceEdit": {"documentChanges": true}}}}),
    );

    let uri = "untitled:Untitled-2";
    let filler = "This sentence fills the document. ".repeat(400);
    let before = format!("The errorz is here. {filler}");
    change(
        &mut peer,
        &settings,
        "textDocument/didOpen",
        json!({"textDocument": {"uri": uri, "languageId": "markdown", "version": 1, "text": before}}),
    );
    assert!(found(peer.receive()) > 0);

    let after = format!("Some more words come first. The errorz is here. {filler}");
    let position = after.find("errorz").unwrap() as i32;
    change(
        &mut peer,
        &settings,
        "textDocument/didChange",
        json!({"textDocument": {"uri": uri, "version": 2}, "contentChanges": [{"text": after}]}),
    );
    let point = json!({"line": 0, "character": position + 1});
    peer.send(json!({
        "jsonrpc": "2.0", "id": 2, "method": "textDocument/codeAction",
        "params": {"textDocument": {"uri": uri}, "range": {"start": point, "end": point}, "context": {"diagnostics": []}}
    }));

    let response = loop {
        let message = peer.receive();
        if message["id"] == 2 {
            break message;
        }
        assert_eq!(message["method"], "textDocument/publishDiagnostics");
    };
    let actions = response["result"].as_array().unwrap();
    let positions: Vec<i64> = actions
        .iter()
        .filter_map(|action| action.get("edit"))
        .flat_map(|edit| {
            let change = &edit["documentChanges"][0];
            assert_eq!(change["textDocument"]["uri"], uri);
            assert_eq!(change["textDocument"]["version"], 2);
            change["edits"].as_array().unwrap()
        })
        .map(|edit| edit["range"]["start"]["character"].as_i64().unwrap())
        .collect();
    assert!(
        !positions.is_empty(),
        "no text edits were offered: {response}"
    );
    assert!(positions.iter().all(|&at| at == i64::from(position)));
}
