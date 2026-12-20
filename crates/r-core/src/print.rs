//! GNU print formatting — the exact text shape `print`/`cat` produce.
//!
//! The conformance corpus is print-driven: cases prove semantics through
//! captured output, so parity is parity of this formatting. The rules
//! implemented here mirror R's `format()` machinery for the migrated types:
//! seven significant digits for reals, scientific notation outside the
//! `%g` exponent window, integral reals without a decimal point, element
//! separators and the `[1]` positional prefix.

mod deparse;
mod number;
mod value;

pub use deparse::{
    DEFAULT_DEPARSE_OPTS, DELAYPROMISES, DIGITS17, HEXNUMERIC, KEEPINTEGER, KEEPNA, NICE_NAMES,
    QUOTEEXPRESSIONS, S_COMPAT, SHOWATTRIBUTES, USESOURCE, WARNINCOMPLETE, closure_source_text,
    deparse, deparse_is_sourceable, deparse_name, deparse_with_backtick, deparse_with_control,
    deparse_with_width, deparse_with_width_control, try_deparse_with_control,
    try_deparse_with_width_control,
};
pub use number::{
    encode_real, format_complex, format_complex_scalar_d, format_complex_scalar_with_scipen,
    format_real, format_real_params, format_real_params_d, format_real_scalar_d,
    format_real_scalar_with_scipen,
};
pub use value::{
    closure_bytecode_line, closure_environment_line, encode_character_field, encode_environment,
    encode_string_field, format_cat_element, format_cat_element_with_scipen, format_value,
    format_value_with_array_options, squote_marks,
};
