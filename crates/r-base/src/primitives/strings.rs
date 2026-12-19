//! Facade re-exporting string primitives, builtins, and encoding helpers.

mod coerce;
mod encoding;
mod inspect;
mod names;
mod paste;
mod strwrap;
mod transform;

pub(super) use coerce::gnu_boolean_scalar;
pub use coerce::{strings_of_value, transform_strings};

pub(super) use encoding::char_to_raw_builtin;
pub use encoding::{
    encoding_assign_primitive, encoding_primitive, inttoutf8_primitive, rawtochar_primitive,
    utf8toint_primitive, validutf8_primitive,
};

pub(super) use inspect::nzchar_builtin;
pub use inspect::{nchar_primitive, startsendswith_primitive, strsplit_primitive};

pub(super) use names::charmatch_builtin;
pub use names::{
    char_expand_impl, charexpand_primitive, make_names_primitive, make_names_texts, make_one_name,
    make_one_name_allow, make_unique_primitive,
};

pub use paste::paste_primitive;
pub(super) use paste::visit_ascii_as_utf8;

pub use strwrap::strwrap_primitive;
pub(super) use strwrap::utf8_byte_substitute;

pub use transform::{
    abbreviate_primitive, case_transform_primitive, chartr_primitive, substr_assign_primitive,
    trimws_primitive,
};
pub(super) use transform::{casing_message, substr_builtin};
