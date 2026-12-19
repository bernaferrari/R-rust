use super::*;

mod ar;
mod archive;
mod cluster_adapters;
mod colors;
mod countfields;
mod dispatch;
mod distance;
mod input;
mod linpack;
mod marshal;
pub(super) mod nnet;
pub(super) mod random;
mod registration;
mod runmed;
mod series;
mod smooth;
pub(super) mod stats_sim;
mod ts_adapters;
mod utils_adapters;

pub(super) use ar::{acf, ar2ma, burg};
pub(crate) use archive::read_zip_member;
pub(super) use cluster_adapters::stats_bindist_native_adapter;
use colors::alpha_flag;
pub(super) use colors::{col2rgb, hcl};
pub use dispatch::foreign_interface_stub;
pub(super) use distance::cdist;
use marshal::{
    coerce_to_real_vec, dotcode_naok_value, foreign_copyback_result, foreign_dimension,
    foreign_integer_arg, foreign_real_arg, foreign_scalar_integer, foreign_type_error,
    incorrect_foreign_count, integer_copyback, real_copyback, require_foreign_length,
    value_pairlist,
};
pub(super) use marshal::{pairlist_tag_text, raw_args_tagged};
pub(super) use runmed::runmed;
pub(super) use series::{intgrt_vec, pp_sum};
pub(super) use ts_adapters::logit;
pub(super) use utils_adapters::{
    grdevices_create_at_vector_native_adapter, grdevices_gaxispars_native_adapter,
};

#[cfg(test)]
mod tests;
