#![doc = include_str!("../README.md")]

use config::Config;
use tokio::net::TcpListener;
mod backend;
mod config;
mod diagnostics;
mod document_state;
mod glob;

mod ignored_lints_io;
mod io_utils;
mod log;
mod lsp;
mod pos_conv;

use backend::Backend;
use clap::Parser;

static DEFAULT_ADDRESS: &str = "127.0.0.1:4000";

/// Start a language server to provide grammar checking inside of developer
/// environments.
///
/// Will listen on 127.0.0.1:4000 by default.
#[derive(Debug, Parser)]
#[command(version, about)]
struct Args {
    /// Set to listen on standard input / output rather than TCP.
    #[arg(short, long, default_value_t = false)]
    stdio: bool,
}

// Setting worker threads to one means the process will use about two threads total
// This is because worker threads do not include blocking threads
#[tokio::main(worker_threads = 1)]
async fn main() -> harper_error::Result<()> {
    let args = Args::parse();
    let config = Config::default();

    if args.stdio {
        let stdin = tokio::io::stdin();
        let stdout = tokio::io::stdout();
        lsp::serve(stdin, stdout, |client| Backend::new(client, config)).await;
    } else {
        let listener = TcpListener::bind(DEFAULT_ADDRESS).await.unwrap();
        println!("Listening on {DEFAULT_ADDRESS}");
        let (stream, _) = listener.accept().await.unwrap();
        let (read, write) = tokio::io::split(stream);
        lsp::serve(read, write, |client| Backend::new(client, config)).await;
    }

    Ok(())
}
