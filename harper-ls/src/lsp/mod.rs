//! The Language Server Protocol, as much of it as harper-ls speaks, over JSON-RPC.

pub mod jsonrpc;
mod server;
pub mod types;
mod uri;

pub use server::{Client, LanguageServer, serve};

#[cfg(test)]
mod tests;
