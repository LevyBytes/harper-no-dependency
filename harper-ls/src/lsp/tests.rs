use std::sync::Mutex;
use std::time::Duration;

use harper_json::{Value, json};
use tokio::io::{
    AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, DuplexStream, ReadHalf, WriteHalf,
};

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
    async fn initialize(&self, params: InitializeParams) -> Result<InitializeResult> {
        // A root path of "slow" stands for slow work, to be cancelled.
        if params.root_path.as_deref() == Some("slow") {
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
        Ok(InitializeResult {
            server_info: Some(ServerInfo {
                name: "probe".to_owned(),
                version: None,
            }),
            ..Default::default()
        })
    }

    async fn initialized(&self, _: InitializedParams) {
        let settings = self
            .client
            .configuration(vec![ConfigurationItem::default()])
            .await;
        let message = match settings {
            Ok(values) => harper_json::to_string(&values).unwrap(),
            Err(err) => err.to_string(),
        };
        self.client.log_message(MessageType::INFO, message).await;
    }

    async fn shutdown(&self) -> Result<()> {
        let command = std::mem::take(&mut *self.command.lock().unwrap());
        match command.as_str() {
            // To be cancelled.
            "slow shutdown" => tokio::time::sleep(Duration::from_secs(30)).await,
            "failing shutdown" => return Err(Error::internal_error()),
            _ => {}
        }
        Ok(())
    }

    async fn did_open(&self, params: DidOpenTextDocumentParams) {
        self.client
            .publish_diagnostics(PublishDiagnosticsParams {
                uri: params.text_document.uri,
                diagnostics: vec![],
                version: None,
            })
            .await;
    }

    async fn did_change(&self, _: DidChangeTextDocumentParams) {}
    async fn did_close(&self, _: DidCloseTextDocumentParams) {}
    async fn did_change_watched_files(&self, _: DidChangeWatchedFilesParams) {}
    async fn did_change_configuration(&self, _: DidChangeConfigurationParams) {}

    async fn execute_command(&self, params: ExecuteCommandParams) -> Result<Option<Value>> {
        *self.command.lock().unwrap() = params.command;
        Ok(None)
    }

    async fn code_action(&self, params: CodeActionParams) -> Result<Option<CodeActionResponse>> {
        // Line 99 stands for slow work, to be cancelled; lines 97 and 98 take a moment.
        let delay = match params.range.start.line {
            99 => Duration::from_secs(30),
            98 => Duration::from_millis(200),
            97 => Duration::from_millis(600),
            _ => Duration::ZERO,
        };
        tokio::time::sleep(delay).await;
        Ok(Some(vec![]))
    }
}

struct Peer {
    writer: WriteHalf<DuplexStream>,
    reader: BufReader<ReadHalf<DuplexStream>>,
}

impl Peer {
    async fn send(&mut self, message: Value) {
        let body = harper_json::to_vec(&message).unwrap();
        let framed = format!("Content-Length: {}\r\n\r\n", body.len());
        self.writer.write_all(framed.as_bytes()).await.unwrap();
        self.writer.write_all(&body).await.unwrap();
    }

    async fn receive(&mut self) -> Value {
        let mut length = 0;
        loop {
            let mut line = String::new();
            self.reader.read_line(&mut line).await.unwrap();
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            let (name, value) = line.split_once(':').unwrap();
            assert_eq!(name, "Content-Length");
            length = value.trim().parse().unwrap();
        }
        let mut body = vec![0; length];
        self.reader.read_exact(&mut body).await.unwrap();
        harper_json::from_slice(&body).unwrap()
    }

    async fn request(&mut self, id: i64, method: &str, params: Value) -> Value {
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await;
        self.receive().await
    }
}

fn start() -> (Peer, tokio::task::JoinHandle<()>) {
    start_with(|client| Probe {
        client,
        command: Mutex::default(),
    })
}

fn start_with<S: LanguageServer>(
    build: impl FnOnce(Client) -> S + Send + 'static,
) -> (Peer, tokio::task::JoinHandle<()>) {
    let (client_side, server_side) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_side);
    let (client_read, client_write) = tokio::io::split(client_side);
    let served = tokio::spawn(serve(server_read, server_write, build));
    let peer = Peer {
        writer: client_write,
        reader: BufReader::new(client_read),
    };
    (peer, served)
}

async fn initialized_peer() -> (Peer, tokio::task::JoinHandle<()>) {
    let (mut peer, served) = start();
    let response = peer.request(1, "initialize", json!({})).await;
    assert_eq!(response["result"]["serverInfo"]["name"], "probe");
    (peer, served)
}

#[tokio::test]
async fn refuses_requests_before_initialize() {
    let (mut peer, _) = start();
    let response = peer
        .request(1, "workspace/executeCommand", json!({"command": "x"}))
        .await;
    assert_eq!(response["id"], 1);
    assert_eq!(response["error"]["code"], -32002);
    assert_eq!(response["error"]["message"], "Server not initialized");
}

#[tokio::test]
async fn refuses_malformed_messages() {
    let (mut peer, _) = initialized_peer().await;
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
        peer.send(message).await;
        let response = peer.receive().await;
        assert_eq!(response["id"], id);
        assert_eq!(response["error"]["code"], -32600);
    }

    // None of them stopped the server.
    peer.send(shutdown(json!("last"))).await;
    let response = peer.receive().await;
    assert_eq!(response["id"], "last");
    assert!(response.get("error").is_none());
}

#[tokio::test]
async fn lifecycle() {
    let (mut peer, served) = initialized_peer().await;

    let again = peer.request(2, "initialize", json!({})).await;
    assert_eq!(again["error"]["code"], -32600);

    let unknown = peer.request(3, "textDocument/hover", json!({})).await;
    assert_eq!(unknown["error"]["code"], -32601);
    assert_eq!(unknown["error"]["data"], "textDocument/hover");

    peer.send(json!({"jsonrpc": "2.0", "id": 4, "method": "workspace/executeCommand"}))
        .await;
    let missing = peer.receive().await;
    assert_eq!(missing["error"]["code"], -32602);
    assert_eq!(missing["error"]["message"], "Missing params field");

    let shutdown = peer.request(5, "shutdown", Value::Null).await;
    assert_eq!(shutdown["result"], Value::Null);
    assert!(shutdown.get("error").is_none());

    let after = peer
        .request(6, "workspace/executeCommand", json!({"command": "x"}))
        .await;
    assert_eq!(after["error"]["code"], -32600);

    peer.send(json!({"jsonrpc": "2.0", "method": "exit"})).await;
    tokio::time::timeout(Duration::from_secs(5), served)
        .await
        .expect("exit stops the server")
        .unwrap();
}

#[tokio::test]
async fn server_requests_reach_the_client_and_back() {
    let (mut peer, _) = initialized_peer().await;
    peer.send(json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}))
        .await;

    let request = peer.receive().await;
    assert_eq!(request["method"], "workspace/configuration");
    assert_eq!(request["params"], json!({"items": [{}]}));
    let id = request["id"].clone();
    peer.send(json!({"jsonrpc": "2.0", "id": id, "result": [{"harper-ls": {"x": 1}}]}))
        .await;

    let log = peer.receive().await;
    assert_eq!(log["method"], "window/logMessage");
    assert_eq!(log["params"]["type"], 3);
    assert_eq!(log["params"]["message"], r#"[{"harper-ls":{"x":1}}]"#);
}

#[tokio::test]
async fn notifications_run_in_order() {
    let (mut peer, _) = initialized_peer().await;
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
        }))
        .await;
    }
    for n in 0..20 {
        let published = peer.receive().await;
        assert_eq!(published["method"], "textDocument/publishDiagnostics");
        assert_eq!(published["params"]["uri"], format!("file:///doc{n}.md"));
        assert_eq!(published["params"]["diagnostics"], json!([]));
    }
}

#[tokio::test]
async fn cancelled_requests_answer_canceled() {
    let (mut peer, _) = initialized_peer().await;
    let range = json!({"start": {"line": 99, "character": 0}, "end": {"line": 99, "character": 1}});
    peer.send(json!({
        "jsonrpc": "2.0",
        "id": 7,
        "method": "textDocument/codeAction",
        "params": {"textDocument": {"uri": "file:///a.md"}, "range": range, "context": {"diagnostics": []}}
    }))
    .await;
    peer.send(json!({"jsonrpc": "2.0", "method": "$/cancelRequest", "params": {"id": 7}}))
        .await;
    let response = tokio::time::timeout(Duration::from_secs(5), peer.receive())
        .await
        .unwrap();
    assert_eq!(response["id"], 7);
    assert_eq!(response["error"]["code"], -32800);
}

#[tokio::test]
async fn shutdown_with_bad_params_leaves_the_server_running() {
    let (mut peer, _) = initialized_peer().await;
    let response = peer
        .request(2, "shutdown", json!({"unexpected": true}))
        .await;
    assert_eq!(response["error"]["code"], -32602);
    let response = peer
        .request(3, "workspace/executeCommand", json!({"command": "x"}))
        .await;
    assert_eq!(response["result"], Value::Null);
    assert!(response.get("error").is_none());
    let response = peer.request(4, "shutdown", Value::Null).await;
    assert_eq!(response["result"], Value::Null);
}

#[tokio::test]
async fn a_shutdown_without_success_leaves_the_server_running() {
    let (mut peer, _) = initialized_peer().await;

    // Asks the server for a command, and says whether it is still there to follow it.
    async fn follows(peer: &mut Peer, id: i64, command: &str) -> bool {
        let params = json!({"command": command});
        let response = peer.request(id, "workspace/executeCommand", params).await;
        assert_eq!(response["id"], id);
        match response.get("error") {
            Some(error) => {
                assert_eq!(error["code"], -32600);
                false
            }
            None => true,
        }
    }

    assert!(follows(&mut peer, 2, "slow shutdown").await);
    peer.send(json!({"jsonrpc": "2.0", "id": 3, "method": "shutdown"}))
        .await;
    assert!(!follows(&mut peer, 4, "during the shutdown").await);
    peer.send(json!({"jsonrpc": "2.0", "method": "$/cancelRequest", "params": {"id": 3}}))
        .await;
    let response = tokio::time::timeout(Duration::from_secs(5), peer.receive())
        .await
        .unwrap();
    assert_eq!(response["id"], 3);
    assert_eq!(response["error"]["code"], -32800);

    assert!(follows(&mut peer, 5, "failing shutdown").await);
    let response = peer.request(6, "shutdown", Value::Null).await;
    assert_eq!(response["error"]["code"], -32603);

    assert!(follows(&mut peer, 7, "").await);
    let response = peer.request(8, "shutdown", Value::Null).await;
    assert!(response.get("error").is_none());
    assert!(!follows(&mut peer, 9, "").await);
}

#[tokio::test]
async fn a_message_whose_end_is_unknown_stops_the_server() {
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
        let (mut peer, served) = initialized_peer().await;
        // Line endings before a header are no message.
        peer.writer.write_all(b"\r\n\r\n").await.unwrap();
        let response = peer
            .request(2, "workspace/executeCommand", json!({"command": "x"}))
            .await;
        assert_eq!(response["id"], 2, "{header}");

        // The body could hold anything, so nothing after the header is taken for a message.
        let request = r#"{"jsonrpc":"2.0","id":3,"method":"shutdown"}"#;
        let next = format!("Content-Length: {}\r\n\r\n{request}", request.len());
        let input = format!("{header}\r\n\r\n{next}\r\n{next}");
        peer.writer.write_all(input.as_bytes()).await.unwrap();

        let response = peer.receive().await;
        assert_eq!(response["id"], Value::Null, "{header}");
        assert_eq!(response["error"]["code"], -32700, "{header}");
        tokio::time::timeout(Duration::from_secs(5), served)
            .await
            .expect("the server stops")
            .unwrap();
        let mut rest = Vec::new();
        peer.reader.read_to_end(&mut rest).await.unwrap();
        assert!(rest.is_empty(), "{header}: {rest:?}");
    }
}

#[tokio::test]
async fn a_cancelled_initialize_can_be_sent_again() {
    let (mut peer, _) = start();
    peer.send(
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"rootPath": "slow"}}),
    )
    .await;
    peer.send(json!({"jsonrpc": "2.0", "method": "$/cancelRequest", "params": {"id": 1}}))
        .await;
    let response = tokio::time::timeout(Duration::from_secs(5), peer.receive())
        .await
        .unwrap();
    assert_eq!(response["error"]["code"], -32800);
    let response = peer.request(2, "initialize", json!({})).await;
    assert_eq!(response["result"]["serverInfo"]["name"], "probe");
}

#[tokio::test]
async fn a_reused_id_answers_only_its_own_request() {
    let (mut peer, _) = initialized_peer().await;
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
    peer.send(action(98)).await;
    peer.send(action(97)).await;
    let response = tokio::time::timeout(Duration::from_secs(5), peer.receive())
        .await
        .unwrap();
    assert_eq!(response["id"], 7);
    assert_eq!(response["result"], json!([]));
    assert!(started.elapsed() >= Duration::from_millis(500));
    let response = peer
        .request(8, "workspace/executeCommand", json!({"command": "x"}))
        .await;
    assert_eq!(response["id"], 8);
}

#[tokio::test]
async fn bad_json_is_a_parse_error() {
    let (mut peer, _) = start();
    let body = b"{not json";
    let framed = format!("Content-Length: {}\r\n\r\n", body.len());
    peer.writer.write_all(framed.as_bytes()).await.unwrap();
    peer.writer.write_all(body).await.unwrap();
    let response = peer.receive().await;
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
        harper_json::to_value(&result).unwrap(),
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
        code: Some(NumberOrString::String("SpellCheck".to_owned())),
        message: "m".to_owned(),
        ..Default::default()
    };
    assert_eq!(
        harper_json::to_value(&diagnostic).unwrap(),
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
        harper_json::to_value(&action).unwrap(),
        json!({"title": "t", "kind": "quickfix", "edit": {"changes": {"file:///a.md": []}}})
    );

    let watcher = DidChangeWatchedFilesRegistrationOptions {
        watchers: vec![FileSystemWatcher {
            glob_pattern: GlobPattern::String("**/*".to_owned()),
            kind: Some(WatchKind::DELETE),
        }],
    };
    assert_eq!(
        harper_json::to_value(&watcher).unwrap(),
        json!({"watchers": [{"globPattern": "**/*", "kind": 4}]})
    );

    let event: FileEvent =
        harper_json::from_value(json!({"uri": "file:///a.md", "type": 3})).unwrap();
    assert_eq!(event.typ, FileChangeType::DELETED);
}

/// A request whose handler panics gets no answer at all.
#[tokio::test]
async fn commands_with_bad_arguments_are_answered() {
    let (mut peer, _) = start_with(|client| Backend::new(client, Config::default()));
    let response = peer.request(1, "initialize", json!({})).await;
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
            let response = tokio::time::timeout(
                Duration::from_secs(5),
                peer.request(id, "workspace/executeCommand", params),
            )
            .await
            .expect("the command is answered");

            assert_eq!(response["id"], id);
            assert_eq!(response["result"], Value::Null);
            assert!(response.get("error").is_none());
        }
    }
}
