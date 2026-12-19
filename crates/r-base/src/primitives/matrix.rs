//! Matrix construction, tabulation, shape conversion, algebra, and builtins.

mod algebra;
mod builtins;
mod construct;
mod shape;
mod tabulate;

pub use algebra::{crossprod_dimnames, matrix_ops_primitive};
pub use construct::{array_primitive, matrix_primitive};
pub use shape::{
    as_matrix_primitive, extract_matrix_margin, is_matrix_primitive, matrix_shape,
    rowcol_primitive, transpose_primitive,
};
pub use tabulate::{prop_table_primitive, tabulate_primitive, xtabs_primitive};

pub(super) use builtins::{
    aperm_builtin, asplit_builtin, diag_builtin, nrow_builtin, nrow_or_length_builtin,
};
