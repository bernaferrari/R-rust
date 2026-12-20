mod attributes;
mod comparison;
mod complex;
pub(super) mod complex_ops;
mod extrema;
mod logic;
mod math2;
mod math_unary;
mod numeric;
mod ops;
mod predicates;
mod rounding;
mod seq;
mod subtotal;
mod summary;

pub use r_core::support::number_parse::parse_double_str as parse_gnu_double;

pub use attributes::propagate_attributes;
pub(super) use attributes::{build_attribute_chain, copy_most_attribs, install_attribute_in_place};

pub use comparison::comparison;

pub use complex::{as_complex_vec, complex_arithmetic, complex_na};
pub(super) use complex::{as_complex_vec_checked, complex_ctor, conj_c_builtin, re_c_builtin};

pub(super) use extrema::{iqr_builtin, which_min_builtin};
pub use extrema::{pminmax_primitive, range_primitive, summary_primitive};

pub(super) use logic::any_builtin;
pub use logic::{logic_elementwise, logic_not, logic_short_circuit, logicals_of_value};

pub use math2::math2_primitive;

pub(super) use math_unary::log_builtin;
pub use math_unary::{cospi_exact, lgamma1p, math_unary, sinpi_exact, tanpi_exact, trig_unary};

pub use numeric::{
    Numeric, as_reals, eval_args_up_to, fold_numeric, numeric_operands, numerics_of, sign_primitive,
};
// Referenced by `complex_ops::power` via `super::r_pow_gnu`.
use numeric::r_pow_gnu;

pub use ops::arithmetic;

pub use predicates::is_na_primitive;
pub(super) use predicates::{anyna_builtin, is_finite_builtin};

pub(super) use rounding::round_builtin;
pub use rounding::round_half_even;

pub use seq::{concat_vectors, droplevels_impl, seq_int_primitive};
pub(super) use seq::{cumsum_builtin, diff_builtin};

pub(super) use summary::gnu_real_mean_exact;
pub use summary::{reduction, stat_primitive};
