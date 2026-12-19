//! Source reconstruction for language objects and attributed values — GNU's
//! deparse logic.

mod atomic;
mod base;
mod context;
mod core;
mod language;
mod layout;
mod names;
mod sourceable;
#[cfg(test)]
mod tests;

pub use base::closure_source_text;
pub use core::{
    deparse, deparse_with_backtick, deparse_with_control, deparse_with_width,
    deparse_with_width_control, try_deparse_with_control, try_deparse_with_width_control,
};
pub use names::deparse_name;
pub use sourceable::deparse_is_sourceable;

/// GNU's deparse control bit flags exactly as Defn.h arranges — the
/// integer .deparseOpts(control) computes, each bit governing one
/// rendering decision inside vector2buff/attr1.
pub const KEEPINTEGER: u32 = 1;
pub const QUOTEEXPRESSIONS: u32 = 2;
pub const SHOWATTRIBUTES: u32 = 4;
pub const USESOURCE: u32 = 8;
pub const WARNINCOMPLETE: u32 = 16;
pub const DELAYPROMISES: u32 = 32;
pub const KEEPNA: u32 = 64;
pub const S_COMPAT: u32 = 128;
pub const HEXNUMERIC: u32 = 256;
pub const DIGITS17: u32 = 512;
pub const NICE_NAMES: u32 = 1024;

/// The control the public deparse()/dput() defaults arrange —
/// keepNA + keepInteger + niceNames + showAttributes exactly as the
/// formals pin. Every rendering entry that never threads an explicit
/// control reads this default.
pub const DEFAULT_DEPARSE_OPTS: u32 = KEEPINTEGER | SHOWATTRIBUTES | KEEPNA | NICE_NAMES;
