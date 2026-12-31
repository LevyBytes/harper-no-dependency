//! The protocol's transport and lifecycle: messages framed by `Content-Length` headers,
//! requests answered concurrently, notifications handled one at a time in the order they
//! arrive, and requests from the server to the client matched to their responses.
//!
//! Before a successful `initialize`, requests are answered with "Server not initialized" and
//! notifications are dropped. After `shutdown`, requests are answered with "Invalid request".
//! `exit` stops the server, as does the end of the input, or a message whose end is unknown.
//! `$/cancelRequest` stops a running request and answers it with "Canceled", except for a command,
//! which can have changed files already. An `initialize` or `shutdown` that fails or is cancelled
//! leaves the server as it was before.

use std::collections::HashMap;
use std::fmt::Display;
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use harper_json::{DeserializeOwned, Map, Serialize, Value};

use super::jsonrpc::{Error, Result};
use super::types::*;
use crate::log::{error, info, warn};

/// The handlers of the messages harper-ls answers. Every request has a thread of its own, and all
/// notifications share one.
pub trait LanguageServer: Send + Sync + 'static {
    fn initialize(&self, params: InitializeParams) -> Result<InitializeResult>;
    fn initialized(&self, params: InitializedParams);
    fn shutdown(&self) -> Result<()>;
    fn did_open(&self, params: DidOpenTextDocumentParams);
    fn did_change(&self, params: DidChangeTextDocumentParams);
    fn did_close(&self, params: DidCloseTextDocumentParams);
    fn did_change_watched_files(&self, params: DidChangeWatchedFilesParams);
    fn did_change_configuration(&self, params: DidChangeConfigurationParams);
    fn execute_command(&self, params: ExecuteCommandParams) -> Result<Option<Value>>;
    /// Nothing is done with the answer once `is_cancelled` is set.
    fn code_action(
        &self,
        params: CodeActionParams,
        is_cancelled: &AtomicBool,
    ) -> Result<Option<CodeActionResponse>>;
}

/// The largest message body read, to keep a bad header from asking for any amount of memory.
const MAX_BODY: usize = 1 << 30;

/// How long the work that is not finished can go on after the last message.
const GRACE: Duration = Duration::from_millis(200);

const UNINITIALIZED: u8 = 0;
const INITIALIZING: u8 = 1;
const INITIALIZED: u8 = 2;
const SHUT_DOWN: u8 = 3;

fn message(entries: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    let mut map = Map::new();
    map.insert("jsonrpc".to_owned(), Value::from("2.0"));
    for (key, value) in entries {
        map.insert(key.to_owned(), value);
    }
    Value::Object(map)
}

fn response(id: Value, outcome: Result<Value>) -> Value {
    match outcome {
        Ok(result) => message([("id", id), ("result", result)]),
        Err(error) => message([("id", id), ("error", error.to_value())]),
    }
}

/// Parameters a method requires.
fn parse_params<P: DeserializeOwned>(params: Option<Value>) -> Result<P> {
    let params = params.ok_or_else(|| Error::invalid_params("Missing params field"))?;
    harper_json::from_value(params).map_err(|e| Error::invalid_params(e.to_string()))
}

/// Parameters a method has none of: absent or `null`.
fn no_params(params: Option<Value>) -> Result<()> {
    match params {
        None | Some(Value::Null) => Ok(()),
        Some(p) => Err(Error::invalid_params(format!("Unexpected params: {p}"))),
    }
}

/// A handle for sending messages to the client.
#[derive(Clone)]
pub struct Client {
    inner: Arc<ClientInner>,
}

struct ClientInner {
    out: Sender<Option<Value>>,
    next_id: AtomicI64,
    waiting: Mutex<HashMap<i64, Sender<Result<Value>>>>,
}

impl Client {
    pub(crate) fn new(out: Sender<Option<Value>>) -> Self {
        Self {
            inner: Arc::new(ClientInner {
                out,
                next_id: AtomicI64::new(0),
                waiting: Mutex::new(HashMap::new()),
            }),
        }
    }

    fn send(&self, message: Value) {
        // The writer is gone only once the server has stopped.
        let _ = self.inner.out.send(Some(message));
    }

    fn notify(&self, method: &str, params: impl Serialize) {
        self.send(message([
            ("method", Value::from(method)),
            ("params", harper_json::to_value(&params)),
        ]));
    }

    fn request(&self, method: &str, params: impl Serialize) -> Result<Value> {
        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = mpsc::channel();
        self.inner.waiting.lock().unwrap().insert(id, sender);
        self.send(message([
            ("id", Value::from(id)),
            ("method", Value::from(method)),
            ("params", harper_json::to_value(&params)),
        ]));
        receiver
            .recv()
            .unwrap_or_else(|_| Err(Error::internal_error()))
    }

    /// Hands a response from the client to the request waiting for it.
    fn resolve(&self, id: &Value, outcome: Result<Value>) {
        let Some(id) = id.as_i64() else {
            warn!("Response to an unknown request: {id}");
            return;
        };
        match self.inner.waiting.lock().unwrap().remove(&id) {
            Some(sender) => {
                let _ = sender.send(outcome);
            }
            None => warn!("Response to an unknown request: {id}"),
        }
    }

    pub fn log_message(&self, typ: MessageType, message: impl Display) {
        self.notify(
            "window/logMessage",
            LogMessageParams {
                typ,
                message: message.to_string(),
            },
        );
    }

    pub fn publish_diagnostics(&self, params: PublishDiagnosticsParams) {
        self.notify("textDocument/publishDiagnostics", params);
    }

    pub fn configuration(&self, items: Vec<ConfigurationItem>) -> Result<Vec<Value>> {
        let result = self.request("workspace/configuration", ConfigurationParams { items })?;
        harper_json::from_value(result).map_err(|_| Error::parse_error())
    }

    pub fn register_capability(&self, registrations: Vec<Registration>) -> Result<()> {
        self.request(
            "client/registerCapability",
            RegistrationParams { registrations },
        )
        .map(|_| ())
    }
}

/// Reads one message body, or `None` at the end of the input. Without a length that can be read,
/// nothing tells where the body ends and the next message starts, so that is an error of the kind
/// [`ErrorKind::InvalidData`].
fn read_body(reader: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let invalid = |what: String| io::Error::new(ErrorKind::InvalidData, what);
    let mut length = None;
    let mut in_header = false;
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let header = line.trim_end_matches(['\r', '\n']);
        if header.is_empty() {
            if in_header {
                break;
            }
            // Line endings between two messages.
            continue;
        }
        in_header = true;
        if let Some((name, value)) = header.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            let value = value.trim();
            let valid = value.parse().ok().filter(|&n: &usize| n <= MAX_BODY);
            length = Some(valid.ok_or_else(|| invalid(format!("a length of {value:?}")))?);
        }
    }
    let length = length.ok_or_else(|| invalid("a header without a length".to_owned()))?;
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    Ok(Some(body))
}

/// Writes messages until there is `None`.
fn write_messages(mut output: impl Write, messages: Receiver<Option<Value>>) {
    while let Ok(Some(message)) = messages.recv() {
        let body = harper_json::to_string(&message);
        let written = write!(output, "Content-Length: {}\r\n\r\n{body}", body.len());
        if let Err(err) = written.and_then(|()| output.flush()) {
            error!("Unable to write a message: {err}");
            return;
        }
    }
}

/// Whether `id` has one of the types that the protocol allows for a request's ID. In a response, it
/// can also be `null`.
fn is_request_id(id: &Value) -> bool {
    id.is_string() || id.as_i64().is_some()
}

/// A request still running.
struct Task {
    /// Tells this request apart from a later one that reuses its id.
    token: u64,
    /// The state to go back to unless the request succeeds, if it is one that changes the state.
    state_before: Option<u8>,
    is_cancelled: Arc<AtomicBool>,
    is_command: bool,
}

/// Requests still running, by their id, for `$/cancelRequest`. A task commits its outcome only
/// while its own entry is here, under this lock, so a cancelled task never commits. Its thread goes
/// on until it is done.
type Running = Arc<Mutex<HashMap<String, Task>>>;

/// A request starts only after notifications received before it have updated the server.
/// The reader continues reading while the notification worker reaches the barrier, so a
/// notification that asks the client for configuration cannot deadlock with its reply.
enum NotificationWork {
    Notify(String, Option<Value>),
    Barrier(Sender<()>),
}

struct Request {
    method: String,
    id: Value,
    params: Option<Value>,
    preceding_notifications: Option<Receiver<()>>,
}

static NEXT_TOKEN: AtomicU64 = AtomicU64::new(0);

/// Serves the protocol on `input` and `output` with the server `build` makes, until `exit` or
/// the end of the input.
pub fn serve<S: LanguageServer>(
    input: impl Read,
    output: impl Write + Send + 'static,
    build: impl FnOnce(Client) -> S,
) {
    let (out, messages) = mpsc::channel();
    let (writer, written) = mpsc::channel::<()>();
    thread::spawn(move || {
        write_messages(output, messages);
        drop(writer);
    });
    let client = Client::new(out.clone());
    let server = Arc::new(build(client.clone()));
    let state = Arc::new(AtomicU8::new(UNINITIALIZED));
    let running: Running = Arc::new(Mutex::new(HashMap::new()));

    let (notify, notifications) = mpsc::channel::<NotificationWork>();
    thread::spawn({
        let server = server.clone();
        move || {
            for work in notifications {
                match work {
                    NotificationWork::Notify(method, params) => {
                        handle_notification(&*server, &method, params);
                    }
                    NotificationWork::Barrier(ready) => {
                        let _ = ready.send(());
                    }
                }
            }
        }
    });

    let mut reader = BufReader::new(input);
    loop {
        let body = match read_body(&mut reader) {
            Ok(Some(body)) => body,
            Ok(None) => break,
            Err(err) => {
                error!("Unable to read a message: {err}");
                if err.kind() == ErrorKind::InvalidData {
                    let _ = out.send(Some(response(Value::Null, Err(Error::parse_error()))));
                }
                break;
            }
        };
        let Ok(incoming) = harper_json::from_slice::<Value>(&body) else {
            let _ = out.send(Some(response(Value::Null, Err(Error::parse_error()))));
            continue;
        };

        let method = incoming.get("method").and_then(Value::as_str);
        let id = incoming.get("id").cloned();
        let params = incoming.get("params").cloned();
        let has_version = incoming.get("jsonrpc").and_then(Value::as_str) == Some("2.0");
        let is_valid = |id: &Value| is_request_id(id) || (method.is_none() && id.is_null());
        if !has_version || !id.as_ref().is_none_or(is_valid) {
            // The ID in a response is the server's own, so it is not sent back.
            let id = id.filter(|id| method.is_some() && is_request_id(id));
            let id = id.unwrap_or(Value::Null);
            let _ = out.send(Some(response(id, Err(Error::invalid_request()))));
            continue;
        }
        match (method, id) {
            (Some(method), Some(id)) => {
                let preceding_notifications = if matches!(
                    method,
                    "textDocument/codeAction" | "workspace/executeCommand"
                ) {
                    let (ready, wait) = mpsc::channel();
                    let _ = notify.send(NotificationWork::Barrier(ready));
                    Some(wait)
                } else {
                    None
                };
                handle_request(
                    &server,
                    &state,
                    &running,
                    &out,
                    Request {
                        method: method.to_owned(),
                        id,
                        params,
                        preceding_notifications,
                    },
                );
            }
            (Some("exit"), None) => {
                info!("exit notification received, stopping");
                break;
            }
            (Some("$/cancelRequest"), None) => {
                let Some(id) = params.as_ref().and_then(|p| p.get("id")).cloned() else {
                    continue;
                };
                let key = id.to_string();
                let entry = running
                    .lock()
                    .unwrap()
                    .extract_if(|other, task| *other == key && !task.is_command)
                    .next();
                if let Some((_, task)) = entry {
                    task.is_cancelled.store(true, Ordering::Relaxed);
                    // The task can no longer commit, so the state is free to change.
                    if let Some(before) = task.state_before {
                        state.store(before, Ordering::SeqCst);
                    }
                    let _ = out.send(Some(response(id, Err(Error::request_cancelled()))));
                }
            }
            (Some(method), None) => {
                if state.load(Ordering::SeqCst) == INITIALIZED {
                    let _ = notify.send(NotificationWork::Notify(method.to_owned(), params));
                }
            }
            (None, Some(id)) if incoming.get("result").is_some() => {
                client.resolve(&id, Ok(incoming["result"].clone()));
            }
            (None, Some(id)) if incoming.get("error").is_some() => {
                client.resolve(&id, Err(Error::from_value(&incoming["error"])));
            }
            (None, id) => {
                let _ = out.send(Some(response(
                    id.unwrap_or(Value::Null),
                    Err(Error::invalid_request()),
                )));
            }
        }
    }

    // A request that saves something should not stop halfway, as long as it is quick, and messages
    // already queued, such as the response to `shutdown`, should go out.
    let begun = Instant::now();
    while begun.elapsed() < GRACE && !running.lock().unwrap().is_empty() {
        thread::sleep(Duration::from_millis(1));
    }
    let _ = out.send(None);
    let _ = written.recv_timeout(GRACE);

    // A thread that waits for the client would wait forever.
    client.inner.waiting.lock().unwrap().clear();
}

fn handle_request<S: LanguageServer>(
    server: &Arc<S>,
    state: &Arc<AtomicU8>,
    running: &Running,
    out: &Sender<Option<Value>>,
    request: Request,
) {
    let Request {
        method,
        id,
        params,
        preceding_notifications,
    } = request;
    let refuse = |out: &Sender<Option<Value>>, current: u8| {
        let error = if current <= INITIALIZING {
            Error::not_initialized()
        } else {
            Error::invalid_request()
        };
        let _ = out.send(Some(response(id.clone(), Err(error))));
    };

    let current = state.load(Ordering::SeqCst);
    match method.as_str() {
        "initialize" => {
            if state
                .compare_exchange(
                    UNINITIALIZED,
                    INITIALIZING,
                    Ordering::SeqCst,
                    Ordering::SeqCst,
                )
                .is_err()
            {
                warn!("received duplicate `initialize` request, ignoring");
                let _ = out.send(Some(response(id, Err(Error::invalid_request()))));
                return;
            }
        }
        "shutdown" => {
            if current != INITIALIZED {
                refuse(out, current);
                return;
            }
            // Bad parameters leave the server running.
            if let Err(err) = no_params(params.clone()) {
                let _ = out.send(Some(response(id, Err(err))));
                return;
            }
            info!("shutdown request received, shutting down");
            state.store(SHUT_DOWN, Ordering::SeqCst);
        }
        _ if current != INITIALIZED => {
            refuse(out, current);
            return;
        }
        "textDocument/codeAction" | "workspace/executeCommand" => {}
        _ => {
            let mut error = Error::method_not_found();
            error.data = Some(Value::from(method));
            let _ = out.send(Some(response(id, Err(error))));
            return;
        }
    }

    let key = id.to_string();
    let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
    let is_cancelled = Arc::new(AtomicBool::new(false));
    let state_before = match method.as_str() {
        "initialize" => Some(UNINITIALIZED),
        "shutdown" => Some(INITIALIZED),
        _ => None,
    };
    running.lock().unwrap().insert(
        key.clone(),
        Task {
            token,
            state_before,
            is_cancelled: is_cancelled.clone(),
            is_command: method == "workspace/executeCommand",
        },
    );
    let (server, state) = (server.clone(), state.clone());
    let (running, out) = (running.clone(), out.clone());
    thread::spawn(move || {
        if let Some(wait) = preceding_notifications {
            // A cancelled request has already been answered by the reader. If the
            // notification worker has ended, the request cannot safely use its state.
            if !wait_for_notifications(&wait, &is_cancelled) {
                return;
            }
        }
        if is_cancelled.load(Ordering::Relaxed) {
            return;
        }
        let outcome = match method.as_str() {
            "initialize" => match parse_params::<InitializeParams>(params) {
                Ok(p) => server
                    .initialize(p)
                    .map(|result| harper_json::to_value(&result)),
                Err(err) => Err(err),
            },
            "shutdown" => server.shutdown().map(|()| Value::Null),
            "textDocument/codeAction" => match parse_params::<CodeActionParams>(params) {
                Ok(p) => server
                    .code_action(p, &is_cancelled)
                    .map(|result| harper_json::to_value(&result)),
                Err(err) => Err(err),
            },
            "workspace/executeCommand" => match parse_params::<ExecuteCommandParams>(params) {
                Ok(p) => server.execute_command(p).map(|v| v.unwrap_or(Value::Null)),
                Err(err) => Err(err),
            },
            _ => Err(Error::method_not_found()),
        };
        // A cancelled request has already been answered, and a replaced one belongs to
        // the request that reused its id.
        let mut running = running.lock().unwrap();
        if running.get(&key).is_some_and(|task| task.token == token) {
            running.remove(&key);
            if outcome.is_ok() && method == "initialize" {
                state.store(INITIALIZED, Ordering::SeqCst);
            } else if outcome.is_err()
                && let Some(before) = state_before
            {
                state.store(before, Ordering::SeqCst);
            }
            let _ = out.send(Some(response(id, outcome)));
        }
    });
}

fn wait_for_notifications(wait: &Receiver<()>, is_cancelled: &AtomicBool) -> bool {
    loop {
        if is_cancelled.load(Ordering::Relaxed) {
            return false;
        }
        match wait.recv_timeout(Duration::from_millis(25)) {
            Ok(()) => return true,
            Err(RecvTimeoutError::Disconnected) => return false,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

#[cfg(test)]
mod barrier_tests {
    use super::wait_for_notifications;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, mpsc};
    use std::thread;
    use std::time::Duration;

    #[test]
    fn cancellation_releases_a_request_while_the_notification_is_blocked() {
        let (barrier, wait) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let task_cancelled = cancelled.clone();
        let (done, result) = mpsc::channel();
        let task = thread::spawn(move || {
            done.send(wait_for_notifications(&wait, &task_cancelled))
                .unwrap();
        });
        assert!(result.recv_timeout(Duration::from_millis(50)).is_err());
        cancelled.store(true, Ordering::Relaxed);
        assert_eq!(result.recv_timeout(Duration::from_secs(1)), Ok(false));
        task.join().unwrap();
        drop(barrier);
    }
}

fn handle_notification<S: LanguageServer>(server: &S, method: &str, params_value: Option<Value>) {
    macro_rules! with_params {
        ($handler:ident) => {
            match parse_params(params_value) {
                Ok(p) => server.$handler(p),
                Err(err) => warn!("Ignoring {method} with bad parameters: {err}"),
            }
        };
    }
    match method {
        "initialized" => with_params!(initialized),
        "textDocument/didOpen" => with_params!(did_open),
        "textDocument/didChange" => with_params!(did_change),
        "textDocument/didClose" => with_params!(did_close),
        "workspace/didChangeWatchedFiles" => with_params!(did_change_watched_files),
        "workspace/didChangeConfiguration" => with_params!(did_change_configuration),
        _ => info!("Ignoring the {method} notification"),
    }
}
