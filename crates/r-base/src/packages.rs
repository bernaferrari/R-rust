//! Baked package lazy-load database access.
//!
//! The conversion assets carry GNU's lazy database in a compact per-record
//! container: `index.rds` maps variable and persistent-environment names to
//! `(offset, size)` pairs in `<pkg>.rdb`; each record is a big-endian
//! uncompressed length followed by one zlib stream whose plaintext is a
//! complete RBG1 frame. This module owns the inventory and byte-container
//! mechanics. Namespace construction and the hidden fetch primitive build
//! on these primitives without ever re-parsing the database layout.

use r_core::env;
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::{RObject, TaggedResource};

mod bundled;
#[cfg(feature = "compact-packages")]
mod compact;
mod container;
mod lazy;
pub(crate) mod lookup;
mod namespace;
mod native;
mod s3;
#[cfg(test)]
mod tests;

pub use crate::native_inventory::NativeRoutineRegistration;
pub(crate) use bundled::{load_grid_namespace, load_parallel_namespace};
pub use container::{
    PACKAGE_ASSETS, PackageAsset, asset_for_package, decode_index_inventory, inflate_outer_gzip,
    inflate_package_record,
};
pub(crate) use lazy::{
    builtin_package_path, install_reference_record, make_lazy_variable_promise_shared,
    name_package_attachment,
};
pub use lazy::{
    ensure_reference_materialized, load_package_variable, make_lazy_variable_promise,
    name_environment, rewrite_bytecode_bodies,
};
pub(crate) use lookup::registration as native_registration_of;
pub(crate) use namespace::resolve_imported_binding;
pub use namespace::{
    initialize_baked_package_namespaces, link_primitive_namespace_bindings,
    refresh_attached_package_environments, refresh_package_imports,
    remove_rehomed_primitive_base_bindings, seal_namespace_environments,
};
pub use native::install_registered_native_symbols;
#[cfg(test)]
pub(crate) use native::make_native_symbol_object;
pub(crate) use native::{BASE_REGISTRATIONS, install_source_native_symbols};
use native::{RegisteredAddress, native_symbol_list, small_string, tagged_resource};
pub use s3::refresh_s3_method_tables;
