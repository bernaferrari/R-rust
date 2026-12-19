//! Statistical distributions, random samplers, modeling, summaries, and base graphics primitives.

use super::super::arithmetic::{self, stat_primitive, summary_primitive};
use super::super::dispatch::{boxplot_generic, lines_generic, plot_generic, points_generic};
use super::super::fourier::{fft_c_primitive, fft_primitive};
use super::super::optim::nlm_fit_primitive;
use super::super::stats_native::{
    arima_like_primitive, bincode_primitive, getq0_primitive, kalman_fore_primitive,
    kalman_like_primitive, kalman_smooth_primitive, legacy_stats_closure, pansari_primitive,
    polyroot_primitive, rowsum_df_primitive, rowsum_matrix_primitive, spline_eval_primitive,
    spline_fit_primitive, stl_fit_primitive,
};
use r_core::eval::EvalResult;
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::primitive_ids::{
    ABLINE_FN, ADDMARGINS, ARIMA_LIKE, ARIMA0_EVAL, ARROWS_FN, AXIS_FN, BARPLOT, BESSEL_I,
    BESSEL_J, BESSEL_K, BESSEL_Y, BINCODE, BOX_FN, BOXPLOT, BOXPLOT_STATS, CM_COLORS, COLORS_FN,
    COLOURS_FN, COR_FN, CURVE_FN, DBETA, DBINOM, DCAUCHY, DCHISQ, DENSITY_FN, DEV_CUR, DEV_LIST,
    DEV_NEXT, DEV_OFF, DEV_PREV, DEV_SET, DEXP, DF, DGAMMA, DGEOM, DMULTINOM, DNBINOM, DNORM,
    DOTCHART, DPOIS, DT, DUNIF, DWEIBULL, EIGEN_GENERAL, FFT, FFT_C, FIVENUM, GETQ0, GRAY_FN,
    GREY_FN, GRID_FN, HEAT_COLORS, HIST, HSV_FN, IQR_FN, KALMAN_FORE, KALMAN_LIKE, KALMAN_SMOOTH,
    LAYOUT, LBFGSB_FIT, LINES_FN, LOESS_FN, LOGLIN_FIT, LOWESS, MAD, MATPLOT, MEAN, MEDIAN, MTEXT,
    NLM_FIT, PALETTE_FN, PANSARI, PAR, PBETA, PBINOM, PCAUCHY, PCHISQ, PDF_FN, PEXP, PF, PGAMMA,
    PGEOM, PIE_FN, PLOT_FN, PLOT_NEW, PLOT_WINDOW, PNBINOM, PNG_FN, PNORM, POINTS_FN, POLYGON_FN,
    POLYROOT, POSTSCRIPT_FN, PPOIS, PREDICT_FN, PRETTY_FN, PT, PTUKEY, PUNIF, PWEIBULL,
    PrimitiveId, QBETA, QBINOM, QCAUCHY, QCHISQ, QEXP, QF, QGAMMA, QGEOM, QNBINOM, QNORM, QPOIS,
    QR_APPLY, QR_FACTOR, QT, QUANTILE, QUNIF, QWEIBULL, R2DTABLE, RAINBOW, RBETA, RBINOM, RCAUCHY,
    RCHISQ, RECT_FN, REXP, RF_DIST, RGAMMA, RGB_FN, RGB2HSV, RGEOM, RHYPER, RLNORM, RLOGIS,
    RNBINOM, RNGKIND, RNORM, ROWSUM_DF, ROWSUM_MATRIX, RPOIS, RSMIRNOV, RT, RUG_FN, RUNIF,
    RWEIBULL, SAMPLE, SAMPLE_INT, SD, SEGMENTS_FN, SET_SEED, SPLINE_EVAL, SPLINE_FIT, STEM,
    STL_FIT, STRIPCHART, SUMMARY_FN, SVD_FACTOR, SVG_FN, TERRAIN_COLORS, TEXT_FN, TITLE_FN,
    TOPO_COLORS, VAR, VAR_COV, WEIGHTED_MEAN,
};
use r_graphics::{
    abline_primitive, arrows_primitive, axis_primitive, barplot_primitive, box_primitive,
    boxplot_stats_primitive, color_ramp_primitive, colors_primitive, curve_primitive,
    density_primitive, dev_cur_primitive, dev_list_primitive, dev_next_prev_primitive,
    dev_off_primitive, dev_set_primitive, dotchart_primitive, fivenum_primitive, gray_primitive,
    grid_primitive, hist_primitive, hsv_primitive, layout_primitive, matplot_primitive,
    mtext_primitive, palette_primitive, par_primitive, pdf_primitive, pie_primitive,
    plot_new_primitive, plot_window_primitive, png_primitive, polygon_primitive,
    postscript_primitive, pretty_primitive, rect_primitive, rgb_primitive, rgb2hsv_primitive,
    rug_primitive, segments_primitive, stem_primitive, stripchart_primitive, svg_primitive,
    text_primitive, title_primitive,
};
use r_stats::{
    cor_primitive, cov_primitive, dpq_primitive, loess_primitive, mad_primitive, predict_primitive,
    ptukey_primitive, quantile_primitive, rbeta_primitive, rbinom_primitive, rcauchy_primitive,
    rchisq_primitive, rexp_primitive, rf_primitive, rgamma_primitive, rgeom_primitive,
    rhyper_primitive, rlnorm_primitive, rlogis_primitive, rnbinom_primitive, rngkind_primitive,
    rnorm_primitive, rpois_primitive, rt_primitive, runif_primitive, rweibull_primitive,
    sample_primitive, set_seed_primitive, weighted_mean_primitive,
};

pub(super) fn dispatch(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> Option<EvalResult> {
    let mut handled = true;
    let result = dispatch_impl(heap, interner, id, args, caller_env, &mut handled);
    handled.then_some(result)
}

fn dispatch_impl(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
    handled: &mut bool,
) -> EvalResult {
    match id {
        RNGKIND => rngkind_primitive(heap, interner, args, caller_env),
        LOESS_FN => loess_primitive(heap, interner, args, caller_env),
        LOWESS => legacy_stats_closure("lowess", heap, interner, args, caller_env),
        PREDICT_FN => predict_primitive(heap, interner, args, caller_env),
        MEAN | VAR | SD | MEDIAN => stat_primitive(heap, interner, id, args, caller_env),
        SAMPLE => sample_primitive(heap, interner, args, caller_env, false),
        SAMPLE_INT => sample_primitive(heap, interner, args, caller_env, true),
        BINCODE => bincode_primitive(heap, interner, args, caller_env),
        ROWSUM_MATRIX => rowsum_matrix_primitive(heap, interner, args, caller_env),
        ROWSUM_DF => rowsum_df_primitive(heap, interner, args, caller_env),
        PANSARI => pansari_primitive(heap, interner, args, caller_env),
        ARIMA_LIKE => arima_like_primitive(heap, interner, args, caller_env),
        GETQ0 => getq0_primitive(heap, interner, args, caller_env),
        KALMAN_LIKE => kalman_like_primitive(heap, interner, args, caller_env),
        KALMAN_FORE => kalman_fore_primitive(heap, interner, args, caller_env),
        KALMAN_SMOOTH => kalman_smooth_primitive(heap, interner, args, caller_env),
        STL_FIT => stl_fit_primitive(heap, interner, args, caller_env),
        FFT_C => fft_c_primitive(heap, interner, args, caller_env),
        IQR_FN => arithmetic::iqr_builtin(heap, interner, args, caller_env),
        ADDMARGINS => legacy_stats_closure("addmargins", heap, interner, args, caller_env),
        DGAMMA | DGEOM | DNBINOM => dpq_primitive(heap, interner, id, args, caller_env),
        DMULTINOM => legacy_stats_closure("dmultinom", heap, interner, args, caller_env),
        PAR => par_primitive(heap, interner, args, caller_env),
        LAYOUT => layout_primitive(heap, interner, args, caller_env),
        DWEIBULL => dpq_primitive(heap, interner, id, args, caller_env),
        SUMMARY_FN => summary_primitive(heap, interner, args, caller_env),
        PLOT_NEW => plot_new_primitive(heap, interner, args, caller_env),
        PLOT_WINDOW => plot_window_primitive(heap, interner, args, caller_env),
        LINES_FN => lines_generic(heap, interner, args, caller_env),
        RECT_FN => rect_primitive(heap, interner, args, caller_env),
        POINTS_FN => points_generic(heap, interner, args, caller_env),
        TEXT_FN => text_primitive(heap, interner, args, caller_env),
        PRETTY_FN => pretty_primitive(heap, interner, args, caller_env),
        AXIS_FN => axis_primitive(heap, interner, args, caller_env),
        BOX_FN => box_primitive(heap, interner, args, caller_env),
        PLOT_FN => plot_generic(heap, interner, args, caller_env),
        TITLE_FN => title_primitive(heap, interner, args, caller_env),
        SEGMENTS_FN => segments_primitive(heap, interner, args, caller_env),
        ABLINE_FN => abline_primitive(heap, interner, args, caller_env),
        POLYGON_FN => polygon_primitive(heap, interner, args, caller_env),
        SET_SEED => set_seed_primitive(heap, interner, args, caller_env),
        RUNIF => runif_primitive(heap, interner, args, caller_env),
        RNORM => rnorm_primitive(heap, interner, args, caller_env),
        VAR_COV => cov_primitive(heap, interner, args, caller_env),
        COR_FN => cor_primitive(heap, interner, args, caller_env),
        QUANTILE => quantile_primitive(heap, interner, args, caller_env),
        MAD => mad_primitive(heap, interner, args, caller_env),
        WEIGHTED_MEAN => weighted_mean_primitive(heap, interner, args, caller_env),
        RBINOM => rbinom_primitive(heap, interner, args, caller_env),
        RPOIS => rpois_primitive(heap, interner, args, caller_env),
        RGAMMA => rgamma_primitive(heap, interner, args, caller_env),
        REXP => rexp_primitive(heap, interner, args, caller_env),
        RBETA => rbeta_primitive(heap, interner, args, caller_env),
        RCHISQ => rchisq_primitive(heap, interner, args, caller_env),
        RT => rt_primitive(heap, interner, args, caller_env),
        RF_DIST => rf_primitive(heap, interner, args, caller_env),
        RLNORM => rlnorm_primitive(heap, interner, args, caller_env),
        RLOGIS => rlogis_primitive(heap, interner, args, caller_env),
        RSMIRNOV => r_stats::rsmirnov_primitive(heap, interner, args, caller_env),
        R2DTABLE => r_stats::r2dtable_primitive(heap, interner, args, caller_env),
        EIGEN_GENERAL => r_stats::eigen_general_primitive(heap, interner, args, caller_env),
        QR_FACTOR => r_stats::qr::qr_factor_primitive(heap, interner, args, caller_env),
        QR_APPLY => r_stats::qr::qr_apply_primitive(heap, interner, args, caller_env),
        SVD_FACTOR => r_stats::qr::svd_primitive(heap, interner, args, caller_env),
        LOGLIN_FIT => r_stats::loglin::primitive(heap, interner, args, caller_env),
        NLM_FIT => nlm_fit_primitive(heap, interner, args, caller_env),
        LBFGSB_FIT => r_stats::optimlbfgsb::primitive(heap, interner, args, caller_env),
        ARIMA0_EVAL => r_stats::arima0eval::primitive(heap, interner, args, caller_env),
        SPLINE_FIT => spline_fit_primitive(heap, interner, args, caller_env),
        SPLINE_EVAL => spline_eval_primitive(heap, interner, args, caller_env),
        BESSEL_J => r_stats::bessel_j_primitive(heap, interner, args, caller_env),
        BESSEL_I => r_stats::bessel_i_primitive(heap, interner, args, caller_env),
        BESSEL_K => r_stats::bessel_k_primitive(heap, interner, args, caller_env),
        BESSEL_Y => r_stats::bessel_y_primitive(heap, interner, args, caller_env),
        RCAUCHY => rcauchy_primitive(heap, interner, args, caller_env),
        RGEOM => rgeom_primitive(heap, interner, args, caller_env),
        RWEIBULL => rweibull_primitive(heap, interner, args, caller_env),
        RNBINOM => rnbinom_primitive(heap, interner, args, caller_env),
        RHYPER => rhyper_primitive(heap, interner, args, caller_env),
        RGB_FN => rgb_primitive(heap, interner, args, caller_env),
        MTEXT => mtext_primitive(heap, interner, args, caller_env),
        HSV_FN => hsv_primitive(heap, interner, args, caller_env),
        RAINBOW => color_ramp_primitive(heap, interner, RAINBOW, args, caller_env),
        HEAT_COLORS => color_ramp_primitive(heap, interner, HEAT_COLORS, args, caller_env),
        TERRAIN_COLORS => color_ramp_primitive(heap, interner, TERRAIN_COLORS, args, caller_env),
        TOPO_COLORS => color_ramp_primitive(heap, interner, TOPO_COLORS, args, caller_env),
        CM_COLORS => color_ramp_primitive(heap, interner, CM_COLORS, args, caller_env),
        GRAY_FN | GREY_FN => gray_primitive(heap, interner, args, caller_env),
        COLORS_FN | COLOURS_FN => colors_primitive(heap, interner, args, caller_env),
        PALETTE_FN => palette_primitive(heap, interner, args, caller_env),
        ARROWS_FN => arrows_primitive(heap, interner, args, caller_env),
        RGB2HSV => rgb2hsv_primitive(heap, interner, args, caller_env),
        HIST => hist_primitive(heap, interner, args, caller_env),
        STEM => stem_primitive(heap, interner, args, caller_env),
        BARPLOT => barplot_primitive(heap, interner, args, caller_env),
        FIVENUM => fivenum_primitive(heap, interner, args, caller_env),
        BOXPLOT_STATS => boxplot_stats_primitive(heap, interner, args, caller_env),
        BOXPLOT => boxplot_generic(heap, interner, args, caller_env),
        CURVE_FN => curve_primitive(heap, interner, args, caller_env),
        MATPLOT => matplot_primitive(heap, interner, args, caller_env),
        SVG_FN => svg_primitive(heap, interner, args, caller_env),
        PNG_FN => png_primitive(heap, interner, args, caller_env),
        PDF_FN => pdf_primitive(heap, interner, args, caller_env),
        POSTSCRIPT_FN => postscript_primitive(heap, interner, args, caller_env),
        DEV_OFF => dev_off_primitive(heap, interner, args, caller_env),
        DEV_CUR => dev_cur_primitive(heap, interner, args, caller_env),
        DEV_SET => dev_set_primitive(heap, interner, args, caller_env),
        DEV_LIST => dev_list_primitive(heap, interner, args, caller_env),
        DEV_NEXT => dev_next_prev_primitive(heap, interner, true, args, caller_env),
        DEV_PREV => dev_next_prev_primitive(heap, interner, false, args, caller_env),
        PIE_FN => pie_primitive(heap, interner, args, caller_env),
        STRIPCHART => stripchart_primitive(heap, interner, args, caller_env),
        DOTCHART => dotchart_primitive(heap, interner, args, caller_env),
        DENSITY_FN => density_primitive(heap, interner, args, caller_env),
        GRID_FN => grid_primitive(heap, interner, args, caller_env),
        RUG_FN => rug_primitive(heap, interner, args, caller_env),
        DNORM | PNORM | QNORM | DPOIS | PPOIS | DBINOM | PBINOM | PBETA | DBETA | QBETA | DT
        | PT | QT | DF | PF | QF | DCAUCHY | DCHISQ | DEXP | PCAUCHY | QCAUCHY | PCHISQ
        | QCHISQ | PEXP | QEXP | PGAMMA | QGAMMA | PGEOM | QGEOM | PNBINOM | QNBINOM | PWEIBULL
        | QWEIBULL | QPOIS | QBINOM | DUNIF | PUNIF | QUNIF => {
            dpq_primitive(heap, interner, id, args, caller_env)
        }
        FFT => fft_primitive(heap, interner, args, caller_env),
        POLYROOT => polyroot_primitive(heap, interner, args, caller_env),
        PTUKEY => ptukey_primitive(heap, interner, args, caller_env),
        _ => {
            *handled = false;
            Ok(ValueId::NIL)
        }
    }
}
