//! What Harper asks of the operating system: which folders are for a user's files, what a path
//! in a setting means, and to open a URL. Written for Harper with no dependencies.

mod folders;
mod launch;
#[cfg(windows)]
mod windows;

pub use folders::{config_dir, data_local_dir, resolve_in};
pub use launch::open_url;
