//! Ordering, sorting, ranking, missing-value filtering, interval lookup, and vector selection.

mod keys;
mod order_internal;
mod ordering;
mod rank_order;
mod selection;
mod sort_internal;

pub use keys::{OrderKey, collect_order_args, compare_keys, flag_lookup, order_keys};
pub use order_internal::{
    order_internal_primitive, radixsort_internal_primitive, rank_internal_primitive,
};
pub use ordering::{ordering_primitive, sort_list_primitive, xtfrm_primitive};
pub use rank_order::{order_primitive, rank_primitive};
pub(super) use selection::is_unsorted_builtin;
pub use selection::{
    find_interval_primitive, ifelse_primitive, na_action_primitive, quantifier_primitive,
    which_primitive,
};
pub use sort_internal::{
    psort_internal_primitive, qsort_internal_primitive, sort_internal_primitive,
    sorted_fpass_primitive, wrap_meta_primitive,
};
