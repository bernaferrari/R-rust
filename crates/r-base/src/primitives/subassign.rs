mod array;
mod complex;
mod extract_assign;
mod helpers;
mod replace;
mod replace_typed;
mod s3_dispatch;

pub use array::subset_assign_primitive;
pub(super) use array::{array_bounds_error, signal_missing_subscript_error, subset_assign_default};
pub use complex::assign_replacement;
pub(super) use complex::setter_diagnostic;
pub use extract_assign::subset2_assign_primitive;
pub use replace::subset_replace;
pub use s3_dispatch::replace_s3_dispatch;
