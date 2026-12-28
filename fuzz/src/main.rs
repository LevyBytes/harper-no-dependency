//! Looks for texts that make Harper's parsers fail or hang. See the README.

mod change;
mod random;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use change::Changes;
use harper_args::{Arguments, Value};
use harper_comments::CommentParser;
use harper_core::parsers::{Markdown, MarkdownOptions, OrgMode, Parser, PlainEnglish};
use random::Random;

/// Look for texts that make a parser fail or hang.
#[derive(Arguments)]
struct Options {
    /// What to parse.
    format: Format,
    /// The programming language for `comments`, such as `rust`.
    #[arg(short, long, default = "rust")]
    language: String,
    /// Files or folders with texts to start from. Without any, the documents of Harper's tests.
    texts: Vec<PathBuf>,
    /// How many seconds to look.
    #[arg(short, long, default = "60")]
    seconds: u64,
    /// How many seconds a parser can take for one text.
    #[arg(short, long, default = "2")]
    timeout: u64,
    /// The number that all texts come from.
    #[arg(long, default = "1")]
    seed: u64,
}

#[derive(Clone, Copy, Value)]
enum Format {
    Asciidoc,
    Comments,
    English,
    GitCommit,
    Html,
    Ink,
    Jjdescription,
    LiterateHaskell,
    Markdown,
    OrgMode,
    Python,
    Tex,
    Typst,
}

/// The text that a thread reads now, and since when.
type Running = Option<(Instant, Vec<char>)>;

/// Why a text is reported.
#[derive(Clone, Copy, PartialEq)]
enum Failure {
    /// The parser panicked, or gave a token outside of the text.
    Wrong,
    TooSlow,
}

fn parser(options: &Options) -> Option<Box<dyn Parser>> {
    let markdown = MarkdownOptions::default();
    Some(match options.format {
        Format::Asciidoc => Box::new(harper_asciidoc::AsciidocParser::default()),
        Format::Comments => Box::new(CommentParser::new_from_language_id(
            &options.language,
            markdown,
        )?),
        Format::English => Box::new(PlainEnglish),
        Format::GitCommit => Box::new(harper_git_commit::GitCommitParser::default()),
        Format::Html => Box::new(harper_html::HtmlParser::default()),
        Format::Ink => Box::new(harper_ink::InkParser::default()),
        Format::Jjdescription => Box::new(harper_jjdescription::JJDescriptionParser::new(markdown)),
        Format::LiterateHaskell => {
            Box::new(harper_literate_haskell::LiterateHaskellParser::new_markdown(markdown))
        }
        Format::Markdown => Box::new(Markdown::new(markdown)),
        Format::OrgMode => Box::new(OrgMode),
        Format::Python => Box::new(harper_python::PythonParser::default()),
        Format::Tex => Box::new(harper_tex::TeX::default()),
        Format::Typst => Box::new(harper_typst::Typst),
    })
}

/// Whether a parser reads a text without a panic, and gives only tokens that are in it.
fn is_read(parser: &dyn Parser, text: &[char]) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        parser
            .parse(text)
            .iter()
            .all(|token| token.span.start <= token.span.end && token.span.end <= text.len())
    }))
    .unwrap_or(false)
}

/// Read a text on a thread of its own, which goes on if the text takes too long.
fn check(options: &Options, text: Vec<char>, timeout: Duration) -> Option<Failure> {
    let (send, receive) = mpsc::channel();
    let parser = parser(options)?;
    std::thread::spawn(move || send.send(is_read(parser.as_ref(), &text)));
    match receive.recv_timeout(timeout) {
        Ok(true) => None,
        Ok(false) => Some(Failure::Wrong),
        Err(_) => Some(Failure::TooSlow),
    }
}

/// Leave out parts of a text as long as it still fails in the same way.
fn shorten(
    options: &Options,
    mut text: Vec<char>,
    failure: Failure,
    timeout: Duration,
) -> Vec<char> {
    // Each try can take as long as the timeout.
    let end = Instant::now() + timeout * 60;
    let mut size = text.len().div_ceil(2);
    while size > 0 {
        let mut start = 0;
        while start < text.len() && Instant::now() < end {
            let mut shorter = text.clone();
            shorter.drain(start..(start + size).min(text.len()));
            if check(options, shorter.clone(), timeout) == Some(failure) {
                text = shorter;
            } else {
                start += size;
            }
        }
        size /= 2;
    }
    text
}

/// Collect the texts of a file, or of all files in a folder.
fn read_texts(path: &Path, texts: &mut Vec<Vec<char>>) -> std::io::Result<()> {
    if path.is_dir() {
        // The same order everywhere, for the same texts from the same seed.
        let mut paths = path
            .read_dir()?
            .map(|entry| Ok(entry?.path()))
            .collect::<std::io::Result<Vec<_>>>()?;
        paths.sort();
        for path in paths {
            read_texts(&path, texts)?;
        }
    } else if let Ok(text) = std::fs::read_to_string(path) {
        // What is long takes long, and has little more to offer.
        texts.push(text.chars().take(8_000).collect());
    }
    Ok(())
}

fn main() -> std::io::Result<()> {
    let options = Options::parse();
    if parser(&options).is_none() {
        eprintln!("Harper does not know the language `{}`.", options.language);
        std::process::exit(2);
    }

    let mut paths = options.texts.clone();
    if paths.is_empty() {
        let crates = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."));
        for entry in crates.read_dir()? {
            let tests = entry?.path().join("tests");
            if tests.is_dir() {
                paths.push(tests);
            }
        }
        paths.sort();
    }
    let mut texts = Vec::new();
    for path in paths {
        read_texts(&path, &mut texts)?;
    }

    // What fails is reported once, at the end.
    std::panic::set_hook(Box::new(|_| {}));
    let changes = Changes::new(texts);
    let timeout = Duration::from_secs(options.timeout);
    let threads = std::thread::available_parallelism().map_or(1, |count| count.get().div_ceil(2));
    let running: Vec<Mutex<Running>> = (0..threads).map(|_| Mutex::new(None)).collect();
    let count = AtomicU64::new(0);
    let end = Instant::now() + Duration::from_secs(options.seconds);

    let failed = std::thread::scope(|scope| {
        let (send, receive) = mpsc::channel();
        let mut handles = Vec::new();
        for (thread, running) in running.iter().enumerate() {
            let (send, options, changes, count) = (send.clone(), &options, &changes, &count);
            handles.push(scope.spawn(move || {
                let mut random =
                    Random::new(options.seed.wrapping_mul(1_000).wrapping_add(thread as u64));
                let Some(parser) = parser(options) else {
                    return;
                };
                while Instant::now() < end {
                    let text = changes.text(&mut random);
                    *running.lock().unwrap() = Some((Instant::now(), text.clone()));
                    let is_read = is_read(parser.as_ref(), &text);
                    *running.lock().unwrap() = None;
                    count.fetch_add(1, Ordering::Relaxed);
                    if !is_read {
                        let _ = send.send((Failure::Wrong, text));
                        return;
                    }
                }
            }));
        }

        while handles.iter().any(|handle| !handle.is_finished()) {
            if let Ok(failed) = receive.recv_timeout(Duration::from_millis(100)) {
                report(&options, failed, timeout);
            }
            for running in &running {
                let text = running.lock().unwrap().clone();
                if let Some((start, text)) = text
                    && start.elapsed() > timeout
                {
                    report(&options, (Failure::TooSlow, text), timeout);
                }
            }
        }
        receive.try_recv().ok()
    });
    if let Some(failed) = failed {
        report(&options, failed, timeout);
    }

    println!("{} texts, and nothing found.", count.into_inner());
    Ok(())
}

/// Print a text that fails, and end the program.
fn report(options: &Options, (failure, text): (Failure, Vec<char>), timeout: Duration) -> ! {
    println!(
        "{}. The text is shortened now.",
        match failure {
            Failure::Wrong => "A text fails",
            Failure::TooSlow => "A text takes too long",
        }
    );
    let text: String = shorten(options, text, failure, timeout).iter().collect();
    println!("{text:?}");
    std::process::exit(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(arguments: &[&str]) -> Options {
        Options::read_from(arguments.iter().copied()).ok().unwrap()
    }

    #[test]
    fn every_parser_reads_changed_texts() {
        let tests = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."));
        for format in [
            "asciidoc",
            "comments",
            "english",
            "git-commit",
            "html",
            "ink",
            "jjdescription",
            "literate-haskell",
            "markdown",
            "org-mode",
            "python",
            "tex",
            "typst",
        ] {
            let mut texts = Vec::new();
            let folder = tests.join(format!("harper-{format}/tests/test_sources"));
            if folder.is_dir() {
                read_texts(&folder, &mut texts).unwrap();
                assert!(!texts.is_empty());
            }
            let changes = Changes::new(texts);
            let parser = parser(&options(&[format])).unwrap();
            let mut random = Random::new(1);
            for _ in 0..100 {
                let text = changes.text(&mut random);
                assert!(is_read(parser.as_ref(), &text), "{format} {text:?}");
            }
        }
    }

    #[test]
    fn knows_only_some_languages() {
        assert!(parser(&options(&["comments", "--language", "go"])).is_some());
        assert!(parser(&options(&["comments", "--language", "none"])).is_none());
    }
}
