//! Native `.Call`, `.External`, and internal adapters backing the `stats` package.

mod arima;
mod deriv;
mod dpq;
mod filters_misc;
mod helpers;
mod rowsum_bincode;
mod splines;
mod t_test;

pub(super) use arima::{
    arima_css_native_adapter, arima_gradtrans_native_adapter, arima_invtrans_native_adapter,
    arima_like_native_adapter, arima_trans_pars_native_adapter, arima_undo_pars_native_adapter,
    getq0_native_adapter, getq0bis_native_adapter, kalman_fore_native_adapter,
    kalman_like_native_adapter, kalman_smooth_native_adapter, pacf1_native_adapter,
    tsconv_native_adapter,
};
pub use arima::{
    arima_like_primitive, getq0_primitive, kalman_fore_primitive, kalman_like_primitive,
    kalman_smooth_primitive,
};
pub(super) use deriv::derivative_external;
pub(super) use dpq::{dpq_entry_for, dpq_native_adapter};
pub(super) use filters_misc::{
    cdqrls_native_adapter, cfilter_native_adapter, dpermdist1_native_adapter,
    dpermdist2_native_adapter, nextn_native_adapter, rfilter_native_adapter,
};
pub use filters_misc::{
    legacy_stats_closure, pansari_primitive, polyroot_primitive, stl_fit_primitive,
};
pub(super) use helpers::{
    named_list_element, scalar_numeric_value, strict_integer_vector, strict_real_vector,
};
pub use rowsum_bincode::{bincode_primitive, rowsum_df_primitive, rowsum_matrix_primitive};
pub(super) use splines::{
    approx_native_adapter, approx_test_native_adapter, interpolation_knots, mono_fc_native_adapter,
    spline_coef_native_adapter, spline_eval_native_adapter, spline_eval_primitive,
    spline_fit_primitive,
};
pub(super) use t_test::one_sample_t;
