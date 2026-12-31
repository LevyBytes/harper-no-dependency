//! What Harper asks of the operating system: which folders are for a user's files, what a path
//! in a setting means, what the file about a document is called, and to open a URL. Written for
//! Harper with no dependencies.

mod access_list;
mod documents;
mod folders;
mod launch;
mod replacement;
#[cfg(windows)]
mod windows;

pub use access_list::copy_access_list;
pub use documents::{document_file_name, existing_document_file};
pub use folders::{config_dir, data_local_dir, resolve_in};
pub use launch::open_url;
pub use replacement::{copy_owner, create_like, put_in_place};
#[cfg(windows)]
pub use windows::copy_alternate_streams;
