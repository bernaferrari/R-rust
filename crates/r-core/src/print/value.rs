//! Whole-value print formatting — vectors, matrices, attributes, tables,
//! factors, data frames, and cat elements.

mod array;
mod data_frame;
mod env;
mod format;
mod list;
mod matrix;
mod options;
mod s3;
mod string;
#[cfg(test)]
mod tests;
mod vector;

pub use env::{closure_bytecode_line, closure_environment_line, encode_environment};
pub use format::{
    format_cat_element, format_cat_element_with_scipen, format_value,
    format_value_with_array_options,
};
pub use options::squote_marks;
pub(super) use string::write_character_literal;
pub use string::{encode_character_field, encode_string_field};
