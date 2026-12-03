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
    DEFAULT_DEPARSE_OPTS, DELAYPROMISES, DIGITS17, DeparseControlGuard, HEXNUMERIC, KEEPINTEGER,
    KEEPNA, NICE_NAMES, QUOTEEXPRESSIONS, SHOWATTRIBUTES, S_COMPAT, USESOURCE, WARNINCOMPLETE,
    deparse, deparse_control, deparse_name, deparse_with_backtick, deparse_with_width,
    set_deparse_control,
};
pub use number::{
    encode_real, format_complex, format_real, format_real_params, format_real_params_d,
    format_real_scalar_d,
};
pub use value::{
    closure_environment_line, encode_character_field, encode_environment, format_cat_element,
    format_value, format_value_with_array_options,
};
