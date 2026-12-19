//! GNU lazy-load database reading for installed binary packages.
//!
//! The container is exactly GNU's lazyload arrangement: a gzip-wrapped
//! serialization stream in `.rdx` carrying `variables`, `references` and the
//! compression integer, then independently seekable records in `.rdb`. Every
//! record plaintext is one ordinary GNU serialization stream; environments
//! inside it cross as PERSISTSXP names resolved through the database-local
//! placeholder table. All file access goes through vfile so browser-hosted
//! sessions use the same code path as native sessions.

mod codec;
mod discovery;
mod fetch;
mod index;
mod reader;
#[cfg(test)]
mod tests;
mod writer;

pub(crate) use codec::decompress_record;
pub(crate) use fetch::fetch_record;
pub(crate) use reader::{
    has_code_database, install_namespace_database, load_database_variable,
    load_database_variable_result,
};
pub use writer::{LazyDatabaseArchive, store_database, write_database};

pub(crate) type RecordInventory = std::collections::HashMap<String, (u32, u32)>;

const LAZY_DATABASE_SERIALIZE_VERSION: u32 = 3;
