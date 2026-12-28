#![doc = include_str!("../README.md")]

use std::io;
use std::net::TcpListener;

use config::Config;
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
use harper_args::Arguments;

static DEFAULT_ADDRESS: &str = "127.0.0.1:4000";

/// Start a language server to provide grammar checking inside of developer
/// environments.
///
/// Will listen on 127.0.0.1:4000 by default.
#[derive(Debug, Arguments)]
struct Args {
    /// Set to listen on standard input / output rather than TCP.
    #[arg(short, long)]
    stdio: bool,
}

fn main() -> harper_error::Result<()> {
    let args = Args::parse();
    let config = Config::default();

    if args.stdio {
        lsp::serve(io::stdin(), io::stdout(), |client| {
            Backend::new(client, config)
        });
    } else {
        let listener = TcpListener::bind(DEFAULT_ADDRESS)?;
        println!("Listening on {DEFAULT_ADDRESS}");
        let (stream, _) = listener.accept()?;
        lsp::serve(stream.try_clone()?, stream, |client| {
            Backend::new(client, config)
        });
    }

    Ok(())
}
