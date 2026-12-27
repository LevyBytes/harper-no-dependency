//! The trace files of `third_party/typst-timing`, Harper's copy of the crate below `typst-syntax`.
//!
//! The copy writes them with `harper-json` and keeps the events behind the standard library's
//! `Mutex`. It is no member of the workspace, whose tests are the ones that run, so its tests are
//! here.

use std::io::{self, Write};
use std::num::NonZeroU64;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;

use harper_json::Value;
use typst_timing::{TimingScope, clear, enable, export_json};

/// Starts with no events. The program has one list of them, so its tests take turns.
fn recording() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    clear();
    enable();
    turn
}

fn no_source(span: NonZeroU64) -> (String, u32) {
    panic!("no event has a span, but {span} was looked up")
}

fn exported(source: impl FnMut(NonZeroU64) -> (String, u32)) -> String {
    let mut written = Vec::new();
    export_json(&mut written, source).unwrap();
    String::from_utf8(written).unwrap()
}

/// The events of a trace, which has to be a JSON list.
fn events(trace: &str) -> Vec<Value> {
    harper_json::from_str(trace).unwrap()
}

#[test]
fn no_events_are_an_empty_list() {
    let _turn = recording();
    assert_eq!(exported(no_source), "[]");
}

#[test]
fn names_and_paths_are_escaped() {
    let _turn = recording();
    let _open = TimingScope::with_span("a \"b\" \\ c\n\u{1} é", NonZeroU64::new(9));

    let trace = exported(|span| {
        assert_eq!(span.get(), 9);
        ("C:\\docs\\\"new\"\\é.typ".to_owned(), 7)
    });
    let thread = events(&trace)[0]["tid"].as_u64().unwrap();
    assert_eq!(
        trace,
        format!(
            r#"[{{"name":"a \"b\" \\ c\n\u0001 é","cat":"typst","ph":"B","ts":0.0,"pid":1,"tid":{thread},"args":{{"file":"C:\\docs\\\"new\"\\é.typ","line":7}}}}]"#
        )
    );
}

#[test]
fn a_scope_is_a_start_and_an_end() {
    let _turn = recording();
    {
        let _outer = TimingScope::new("outer");
        let _inner = TimingScope::with_span("inner", NonZeroU64::new(u64::MAX));
    }

    let trace = events(&exported(|span| (span.to_string(), u32::MAX)));
    let steps: Vec<_> = trace
        .iter()
        .map(|event| {
            (
                event["name"].as_str().unwrap(),
                event["ph"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        steps,
        [
            ("outer", "B"),
            ("inner", "B"),
            ("inner", "E"),
            ("outer", "E")
        ]
    );
    for event in &trace {
        assert!(event["ts"].as_f64().unwrap() >= 0.0);
        if event["name"] == "outer" {
            assert!(event["args"].is_null());
        } else {
            assert_eq!(event["args"]["file"], "18446744073709551615");
            assert_eq!(event["args"]["line"], u32::MAX);
        }
    }
}

#[test]
fn threads_have_numbers_of_their_own() {
    let _turn = recording();
    drop(TimingScope::new("here"));
    thread::spawn(|| drop(TimingScope::new("there")))
        .join()
        .unwrap();

    let trace = events(&exported(no_source));
    let threads: Vec<_> = trace.iter().map(|event| event["tid"].as_u64()).collect();
    assert_eq!(threads.len(), 4);
    assert_eq!(threads[0], threads[1]);
    assert_eq!(threads[2], threads[3]);
    assert_ne!(threads[0], threads[2]);
}

/// Fails once, after a number of bytes, and then takes the rest.
struct Limited {
    left: usize,
    written: Vec<u8>,
}

impl Write for Limited {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.left == 0 {
            self.left = usize::MAX;
            return Err(io::Error::other("the disk is full"));
        }
        let taken = bytes.len().min(self.left);
        self.left -= taken;
        self.written.extend_from_slice(&bytes[..taken]);
        Ok(taken)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_failed_write_ends_the_export() {
    let _turn = recording();
    drop(TimingScope::with_span("saved", NonZeroU64::new(1)));

    let source = |_: NonZeroU64| ("main.typ".to_owned(), 1);
    let whole = exported(source);
    for left in 0..=whole.len() {
        let mut writer = Limited {
            left,
            written: Vec::new(),
        };
        let result = export_json(&mut writer, source);
        assert_eq!(writer.written, &whole.as_bytes()[..left]);
        if left == whole.len() {
            assert_eq!(result, Ok(()));
        } else {
            // The brackets belong to the list, everything between them to an event.
            let bracket = left == 0 || left + 1 == whole.len();
            let part = if bracket { "events" } else { "event" };
            let message = format!("failed to serialize {part}: the disk is full");
            assert_eq!(result, Err(message));
        }
    }
}

/// A panic poisons the standard library's `Mutex`, which `export_json` holds as it looks up spans.
#[test]
fn a_panic_while_exporting_leaves_the_events() {
    let _turn = recording();
    drop(TimingScope::with_span("kept", NonZeroU64::new(1)));

    let mut unfinished = Vec::new();
    let export = AssertUnwindSafe(|| export_json(&mut unfinished, |_| panic!("no such span")));
    assert!(catch_unwind(export).is_err());

    drop(TimingScope::new("later"));
    let trace = events(&exported(|_| ("main.typ".to_owned(), 1)));
    let names: Vec<_> = trace.iter().map(|event| event["name"].as_str()).collect();
    assert_eq!(
        names,
        [Some("kept"), Some("kept"), Some("later"), Some("later")]
    );
}
