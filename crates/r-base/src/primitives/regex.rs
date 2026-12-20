use super::*;

mod admission;
mod agrep;
mod common;
mod grep;
mod gsub;
mod gsub_bytes;
mod perl;
mod perl_dialect;
mod positions;
mod regexec;
mod regexpr;

use admission::{BuildError, Delegate};
use perl_dialect::control::RunError;
use r_core::heap::WorkspaceCharge;
use r_core::intern::InternedStr;

pub(super) use agrep::agrep_builtin;
pub(super) use common::{
    STRING_ELEMENT_BYTES, subject_snapshot, validate_tre_pattern, wide_chars, workspace_vec,
};
pub(super) use grep::fixed_flags;
pub use grep::grep_primitive;
pub use gsub::gsub_primitive;
use perl::PerlRegex;
pub use perl::regex_workspace_guard;
pub(super) use perl::{compile_perl, compile_perl_with_report};
pub use positions::grep_raw_primitive;
pub(super) use positions::{SplitPieces, invalid_wide_input, position_text};
pub use regexec::regexec_primitive;
pub use regexpr::{gregexpr_primitive, pcre_config_primitive, regexpr_primitive};
