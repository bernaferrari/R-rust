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

pub use deparse::{deparse, deparse_name, deparse_with_backtick, deparse_with_width};
pub use number::{
    encode_real, format_complex, format_real, format_real_params, format_real_params_d,
    format_real_scalar_d,
};
pub use value::{
    encode_character_field, format_cat_element, format_cat_real_d, format_value,
    format_value_with_array_options,
};
