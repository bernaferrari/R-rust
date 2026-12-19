use super::*;

mod deparse;
mod format;
mod format_info;
mod format_real;
mod format_spec;
mod print;
mod print_default;
mod recursive;
mod sprintf;

/// Positional-then-named operand split exactly as the binary-connection
/// argument collector shapes it.
pub type BinArgs = (Vec<ValueId>, Vec<(String, ValueId)>);

pub(crate) use deparse::deparse_control_bits;
pub(super) use deparse::deparse1_builtin;
pub(super) use format::format_builtin;
pub(super) use format_info::{format_info_builtin, format_real_vector_params};
pub use format_spec::{ConvSpec, format_spec, formatc_primitive, parse_format_pieces};
pub(crate) use print::print_builtin;
pub(super) use print::prmatrix;
pub use print::{coerce_s3_method, print_value_through_base_print};
pub(super) use print_default::encode_string_fields;
pub use print_default::{print_default_internal_primitive, print_default_render};
pub use sprintf::sprintf_primitive;
