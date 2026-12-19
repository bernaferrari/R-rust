//! Narrow fast-path dispatch for already-factored primitives.

use super::super::apply::{apply_family, filter_primitive, mapply_primitive, negate_primitive};
use super::super::arithmetic::{
    arithmetic, comparison, complex_ctor, logic_elementwise, logic_not, logic_short_circuit,
    math_unary, pminmax_primitive, range_primitive, reduction, seq_int_primitive, sign_primitive,
    stat_primitive, summary_primitive,
};
use super::super::attributes::{
    attr_assign_primitive, attr_primitive, attrib_getter, attrib_replacement,
    attributes_assign_primitive, attributes_primitive, class_getter, dim_assign_primitive,
    length_assign_primitive, names_assign_primitive, names_primitive, rowcolnames,
    rowcolnames_assign,
};
use super::super::conditions::{
    find_restart_primitive, invoke_restart_primitive, stopifnot_primitive,
    with_calling_handlers_primitive, with_restarts_primitive,
};
use super::super::connections::{
    close_primitive, file_copy_primitive, file_exists_primitive, file_path_primitive,
    file_primitive, file_remove_primitive, file_rename_primitive, gzcon_primitive,
    isopen_primitive, mem_compress_primitive, mem_decompress_primitive, pipe_primitive,
    rawconnection_primitive, rawconnectionvalue_primitive, readbin_primitive, readchar_primitive,
    readlines_primitive, scan_primitive, sink_primitive, standard_connection_primitive,
    writebin_primitive, writechar_primitive, writelines_primitive,
};
use super::super::dataframe::{
    aggregate_primitive, as_data_frame_primitive, bind_primitive, data_frame_primitive,
    datamatrix_primitive, expand_grid_primitive, merge_primitive, transform_primitive,
    within_primitive,
};
use super::super::datetime::{as_posixlt_primitive, strptime_primitive};
use super::super::dispatch::{
    boxplot_generic, lines_generic, nextmethod_primitive, plot_generic, points_generic,
    usemethod_primitive,
};
use super::super::environment::{
    assign_primitive, dollar_assign_primitive, dollar_primitive, find_primitive, parent_env_set,
};
use super::super::evaluation::{
    alist_primitive, assign_form, function_form, gc_primitive, loop_jump_or_site_error,
    matchcall_primitive, parse_primitive, return_form, substitute_primitive, switch_primitive,
    trycatch_primitive,
};
use super::super::factor::{
    factor_primitive, levels_assign_primitive, ordered_primitive, relevel_primitive,
};
use super::super::foreign::foreign_interface_stub;
use super::super::fourier::{fft_c_primitive, fft_primitive};
use super::super::linalg::solve_primitive;
use super::super::matching::{
    SetOp, match_primitive, matcharg_primitive, pmatch_primitive, setop_primitive, table_primitive,
    unique_primitive,
};
use super::super::matrix::{
    array_primitive, as_matrix_primitive, is_matrix_primitive, matrix_ops_primitive,
    matrix_primitive, prop_table_primitive, rowcol_primitive, tabulate_primitive, xtabs_primitive,
};
use super::super::optim::nlm_fit_primitive;
use super::super::options::options_primitive;
use super::super::order::{
    find_interval_primitive, ifelse_primitive, na_action_primitive, order_internal_primitive,
    ordering_primitive, psort_internal_primitive, qsort_internal_primitive,
    radixsort_internal_primitive, rank_internal_primitive, sort_internal_primitive,
    sort_list_primitive, sorted_fpass_primitive, wrap_meta_primitive, xtfrm_primitive,
};
use super::super::packages::{
    asnamespace_primitive, library_primitive, ns_get_primitive, rport_attachnamespace_primitive,
    rport_isnamespaceloaded_primitive, rport_loadednamespaces_primitive,
    rport_loadnamespace_primitive, source_primitive,
};
use super::super::printing::{formatc_primitive, sprintf_primitive};
use super::super::regex::{
    gregexpr_primitive, grep_primitive, gsub_primitive, pcre_config_primitive, regexec_primitive,
    regexpr_primitive,
};
use super::super::registry::builtins_primitive;
use super::super::s4::{
    is_s4_primitive, new_s4_primitive, setclass_primitive, slot_primitive, slotnames_primitive,
};
use super::super::serialization::{
    data_primitive, load_primitive, save_primitive, serialize_primitive, unserialize_primitive,
};
use super::super::stats_native::{
    arima_like_primitive, getq0_primitive, kalman_fore_primitive, kalman_like_primitive,
    kalman_smooth_primitive, legacy_stats_closure, pansari_primitive, polyroot_primitive,
    spline_eval_primitive, spline_fit_primitive, stl_fit_primitive,
};
use super::super::strings::{
    abbreviate_primitive, case_transform_primitive, charexpand_primitive, chartr_primitive,
    encoding_assign_primitive, encoding_primitive, inttoutf8_primitive, make_names_primitive,
    make_unique_primitive, nchar_primitive, paste_primitive, rawtochar_primitive,
    startsendswith_primitive, strsplit_primitive, strwrap_primitive, trimws_primitive,
    utf8toint_primitive, validutf8_primitive,
};
use super::super::subassign::{subset_assign_primitive, subset2_assign_primitive};
use super::super::subset::{extract_primitive, extract_primitive_with_dispatch, subset_primitive};
use super::super::system::{
    path_expand_primitive, system_time_primitive, system2_primitive, tempfile_primitive,
};
use super::super::types::{interactive_primitive, tracemem_primitive, type_predicate_primitive};
use super::super::vectors::{
    colon_primitive, concat_primitive, length_primitive, lengths_primitive, rep_dispatch,
    rep_int_primitive, rep_len_primitive, sequence_primitive, single_primitive, split_primitive,
};
use super::super::{
    apply, call_primitive, connections, datetime, environment, lazy_package_variable_primitive,
    packages, regex, seq_primitive_attributed, splice_internal_dots, transpose_with_dimnames,
};
use r_core::eval::{EvalResult, brace_form, for_form, if_form, repeat_form, while_form};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::pairlist_parts;
use r_core::primitive_ids::{
    ABBREVIATE, ABLINE_FN, ABS, ACOSH, ADD, AGGREGATE, ALIST, AND, ARIMA_LIKE, ARIMA0_EVAL, ARRAY,
    ARROWS_FN, AS_DATA_FRAME, AS_MATRIX, AS_POSIXLT, ASINH, ASNAMESPACE, ASSIGN, ASSIGN_FN, ATANH,
    ATTR, ATTR_ASSIGN, ATTRIBUTES, ATTRIBUTES_ASSIGN, AXIS_FN, BARPLOT, BESSEL_I, BESSEL_J,
    BESSEL_K, BESSEL_Y, BOX_FN, BOXPLOT, BOXPLOT_STATS, BRACE, BREAK, BUILTINS, BZFILE, CBIND,
    CEILING, CHAREXPAND, CHARTR, CLASS, CLASS_ASSIGN, CLOSE_FN, CM_COLORS, COL_FN, COLNAMES,
    COLNAMES_ASSIGN, COLON, COLORS_FN, COLOURS_FN, COMPLEX_CTOR, CONCAT, COR_FN, COSPI, CROSSPROD,
    CURVE_FN, DATA_FN, DATA_FRAME, DATAMATRIX, DBETA, DBINOM, DCAUCHY, DCHISQ, DENSITY_FN, DEV_CUR,
    DEV_LIST, DEV_NEXT, DEV_OFF, DEV_PREV, DEV_SET, DEXP, DF, DGAMMA, DGEOM, DIM_ASSIGN, DIMNAMES,
    DIMNAMES_ASSIGN, DIV, DNBINOM, DNORM, DOLLAR, DOLLAR_ASSIGN, DOT_C, DOT_CALL, DOT_EXTERNAL,
    DOT_EXTERNAL2, DOT_FORTRAN, DOT_SUBSET, DOT_SUBSET2, DOTCHART, DPOIS, DT, DUNIF, DWEIBULL,
    EIGEN_GENERAL, EMPTYENV, ENCODING_ASSIGN, ENCODING_FN, ENDSWITH, EQ, EXISTS, EXP, EXPAND_GRID,
    EXPM1, EXTERNAL_GRAPHICS, EXTRACT, FACTOR, FFT, FFT_C, FILE_COPY, FILE_EXISTS, FILE_FN,
    FILE_PATH, FILE_REMOVE, FILE_RENAME, FILTER_FN, FIND_FN, FIND_RESTART, FINDINTERVAL, FIVENUM,
    FLOOR, FOR, FORMATC, FUNCTION, GC_FN, GE, GET, GETQ0, GRAY_FN, GREGEXPR, GREP, GREPL, GREPRAW,
    GREY_FN, GRID_FN, GSUB, GT, GZCON, GZFILE, HEAT_COLORS, HIST, HSV_FN, IDIV, IF, IFELSE,
    INTERACTIVE, INTERNAL, INTERSECT, INTTOUTF8, INVOKE_RESTART, IS_ATOMIC, IS_EXPRESSION,
    IS_LANGUAGE, IS_MATRIX, IS_PAIRLIST, IS_RECURSIVE, IS_S4, IS_SINGLE, IS_SYMBOL, ISOPEN,
    KALMAN_FORE, KALMAN_LIKE, KALMAN_SMOOTH, LAPPLY, LAYOUT, LAZY_PACKAGE_VARIABLE, LBFGSB_FIT, LE,
    LENGTH, LENGTH_ASSIGN, LENGTHS, LEVELS, LEVELS_ASSIGN, LIBRARY, LINES_FN, LOAD, LOESS_FN,
    LOG1P, LOGLIN_FIT, LOWESS, LT, MAD, MAKE_NAMES, MAKE_UNIQUE, MAPPLY, MATCH, MATCHARG,
    MATCHCALL, MATPLOT, MATRIX, MATRIX_MULT, MAX, MAXCOL, MEAN, MEDIAN, MEM_COMPRESS,
    MEM_DECOMPRESS, MERGE_DF, MIN, MOD, MTEXT, MUL, NA_EXCLUDE, NA_OMIT, NAMES, NAMES_ASSIGN,
    NCHAR, NE, NEGATE, NEW_S4, NEXT, NEXTMETHOD, NLM_FIT, NOT, NS_GET, NS_GET3, OPTIONS_FN, OR,
    ORDER_FN, ORDERED_FN, PALETTE_FN, PANSARI, PAR, PARENT_ENV_SET, PARSE_FN, PASTE, PASTE0,
    PATH_EXPAND, PBETA, PBINOM, PCAUCHY, PCHISQ, PCRE_CONFIG, PDF_FN, PEXP, PF, PGAMMA, PGEOM,
    PIE_FN, PIPE_FN, PLOT_FN, PLOT_NEW, PLOT_WINDOW, PMATCH, PMAX, PMIN, PNBINOM, PNG_FN, PNORM,
    POINTS_FN, POLYGON_FN, POLYROOT, POSTSCRIPT_FN, POW, PPOIS, PREDICT_FN, PRETTY_FN, PRETTYNUM,
    PRINT_DEFERRED_WARNINGS, PROD, PROP_TABLE, PSORT, PT, PTUKEY, PUNIF, PWEIBULL, PrimitiveId,
    QBETA, QBINOM, QCAUCHY, QCHISQ, QEXP, QF, QGAMMA, QGEOM, QNBINOM, QNORM, QPOIS, QR_APPLY,
    QR_FACTOR, QSORT, QT, QUANTILE, QUNIF, QWEIBULL, R2DTABLE, RADIXSORT, RAINBOW, RANGE_FN,
    RANK_FN, RASTER_IMAGE, RAWCONNECTION, RAWCONNECTION_VALUE, RAWTOCHAR, RBETA, RBIND, RBINOM,
    RCAUCHY, RCHISQ, READBIN, READCHAR, READLINES, RECT_FN, REGEXEC, REGEXPR, RELEVEL, REP,
    REP_INT, REP_LEN, REPEAT, REQUIRE, RETRACEMEM, RETURN, REV, REXP, RF_DIST, RGAMMA, RGB_FN,
    RGB2HSV, RGEOM, RHYPER, RLNORM, RLOGIS, RNBINOM, RNGKIND, RNORM, ROW_FN, ROWNAMES,
    ROWNAMES_ASSIGN, RPOIS, RPORT_ATTACHNAMESPACE, RPORT_ISNAMESPACELOADED, RPORT_LOADEDNAMESPACES,
    RPORT_LOADNAMESPACE, RPORT_PACKAGE_VERSION, RSMIRNOV, RT, RUG_FN, RUNIF, RWEIBULL, SAMPLE,
    SAMPLE_INT, SAVE, SCAN, SD, SEGMENTS_FN, SEQ, SEQ_INT, SEQUENCE, SERIALIZE, SET_SEED, SETCLASS,
    SETDIFF, SETEQUAL, SHORT_AND, SHORT_OR, SIGN, SINGLE, SINK, SINK_NUMBER, SINPI, SLOT,
    SLOTNAMES, SOLVE_FN, SORT, SORT_LIST, SORTED_FPASS, SOURCE, SPLINE_EVAL, SPLINE_FIT, SPLIT,
    SPRINTF, SQRT, STARTSWITH, STDERR_CONN, STDIN_CONN, STDOUT_CONN, STEM, STL_FIT, STOPIFNOT,
    STRIPCHART, STRPTIME, STRSPLIT, STRWRAP, SUB, SUB_FN, SUBSET, SUBSET_ASSIGN, SUBSET2_ASSIGN,
    SUBSTITUTE_FN, SUM, SUMMARY_FN, SUPERASSIGN, SVD_FACTOR, SVG_FN, SWITCH, SYS_SOURCE,
    SYSTEM_TIME, SYSTEM2, TABLE, TABULATE, TANPI, TCROSSPROD, TEMPFILE, TERRAIN_COLORS, TEXT_FN,
    TITLE_FN, TOLOWER, TOPO_COLORS, TOUPPER, TRACEMEM, TRANSFORM, TRANSPOSE, TRIMWS, TRUNC,
    TRY_INVOKE_RESTART, TRYCATCH, TSP, UNCFILL_POSIXLT, UNION, UNIQUE, UNSERIALIZE, UNTRACEMEM,
    USEMETHOD, UTF8TOINT, VALIDENC, VALIDUTF8, VAPPLY, VAR, VAR_COV, WEIGHTED_MEAN, WHILE,
    WITH_CALLING_HANDLERS, WITH_RESTARTS, WITHIN, WRAP_META, WRITEBIN, WRITECHAR, WRITELINES,
    XTABS, XTFRM, XZFILE,
};
use r_graphics::{
    abline_primitive, arrows_primitive, axis_primitive, barplot_primitive, box_primitive,
    boxplot_stats_primitive, color_ramp_primitive, colors_primitive, curve_primitive,
    density_primitive, dev_cur_primitive, dev_list_primitive, dev_next_prev_primitive,
    dev_off_primitive, dev_set_primitive, dotchart_primitive, fivenum_primitive, gray_primitive,
    grid_primitive, hist_primitive, hsv_primitive, layout_primitive, matplot_primitive,
    mtext_primitive, palette_primitive, par_primitive, pdf_primitive, pie_primitive,
    plot_new_primitive, plot_window_primitive, png_primitive, polygon_primitive,
    postscript_primitive, pretty_primitive, prettynum_primitive, raster_image_primitive,
    rect_primitive, rgb_primitive, rgb2hsv_primitive, rug_primitive, segments_primitive,
    stem_primitive, stripchart_primitive, svg_primitive, text_primitive, title_primitive,
};
use r_stats::{
    cor_primitive, cov_primitive, dpq_primitive, loess_primitive, mad_primitive, predict_primitive,
    ptukey_primitive, quantile_primitive, rbeta_primitive, rbinom_primitive, rcauchy_primitive,
    rchisq_primitive, rexp_primitive, rf_primitive, rgamma_primitive, rgeom_primitive,
    rhyper_primitive, rlnorm_primitive, rlogis_primitive, rnbinom_primitive, rngkind_primitive,
    rnorm_primitive, rpois_primitive, rt_primitive, runif_primitive, rweibull_primitive,
    sample_primitive, set_seed_primitive, weighted_mean_primitive,
};

/// Dispatch primitives whose implementations already live behind helper
/// functions without entering the monolithic cold dispatcher.
///
/// The evaluator is recursive for nested eager arguments: `+(a, ^(b, 2))`
/// dispatches `+` and evaluates the power before the outer primitive can
/// return. In an unoptimized build the historical single match reserves
/// stack for every inline primitive implementation on each one of those
/// recursive entries, so a routine optimizer callback can exhaust a normal
/// test-thread stack even though its R-level recursion depth is shallow.
/// Keeping the already-factored implementations in this narrow dispatch
/// preserves their exact semantics while making each recursive primitive
/// frame proportional to the primitive actually running. Anything not
/// listed here falls through to the cold dispatcher below unchanged.
pub(in crate::primitives) fn call_delegated_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> Option<EvalResult> {
    let result = match id {
        LAZY_PACKAGE_VARIABLE => lazy_package_variable_primitive(heap, interner, args, caller_env),
        ADD | SUB | MUL | DIV | POW | MOD | IDIV => {
            arithmetic(heap, interner, id, args, caller_env)
        }
        IF => if_form(heap, interner, args, caller_env),
        BRACE => brace_form(heap, interner, args, caller_env),
        ASSIGN => assign_form(heap, interner, args, caller_env, false),
        SUPERASSIGN => assign_form(heap, interner, args, caller_env, true),
        RETURN => return_form(heap, interner, args, caller_env),
        WHILE => while_form(heap, interner, args, caller_env),
        REPEAT => repeat_form(heap, interner, args, caller_env),
        FOR => for_form(heap, interner, args, caller_env),
        BREAK => loop_jump_or_site_error(heap, caller_env, true),
        NEXT => loop_jump_or_site_error(heap, caller_env, false),
        LT | GT | LE | GE | EQ | NE => comparison(heap, interner, id, args, caller_env),
        FUNCTION => function_form(heap, interner, args, caller_env),
        CONCAT => concat_primitive(heap, interner, args, caller_env),
        SUBSET | DOT_SUBSET => subset_primitive(heap, interner, args, caller_env, id == SUBSET),
        LENGTH => length_primitive(heap, interner, args, caller_env),
        COLON => colon_primitive(heap, interner, args, caller_env),
        AND | OR => logic_elementwise(heap, interner, id, args, caller_env),
        NOT => logic_not(heap, interner, args, caller_env),
        SHORT_AND | SHORT_OR => logic_short_circuit(heap, interner, id, args, caller_env),
        SUM | PROD | MIN | MAX => reduction(heap, interner, id, args, caller_env),
        EXTRACT => extract_primitive(heap, interner, args, caller_env),
        DOT_SUBSET2 => extract_primitive_with_dispatch(heap, interner, args, caller_env, false),
        SUBSET_ASSIGN => subset_assign_primitive(heap, interner, args, caller_env),
        SUBSET2_ASSIGN => subset2_assign_primitive(heap, interner, args, caller_env),
        RNGKIND => rngkind_primitive(heap, interner, args, caller_env),
        SOLVE_FN => solve_primitive(heap, interner, args, caller_env),
        LOESS_FN => loess_primitive(heap, interner, args, caller_env),
        LOWESS => legacy_stats_closure("lowess", heap, interner, args, caller_env),
        PREDICT_FN => predict_primitive(heap, interner, args, caller_env),
        NAMES => names_primitive(heap, interner, args, caller_env),
        NAMES_ASSIGN => names_assign_primitive(heap, interner, args, caller_env),
        DOLLAR => dollar_primitive(heap, interner, args, caller_env),
        // Keep both the wrapper and its loop out of the large cold
        // dispatcher. Nested callbacks otherwise retain two cold frames
        // per vapply level. Preserve the normal inner primitive boundary.
        INTERNAL => {
            let (expr, _, _) = pairlist_parts(heap, args)?;
            let &RObject::Language { car, cdr, .. } = heap.object(expr)? else {
                return None;
            };
            let &RObject::Symbol { name, .. } = heap.object(car)? else {
                return None;
            };
            let inner = match interner.symbol_name(name) {
                "lapply" => LAPPLY,
                "vapply" => VAPPLY,
                _ => return None,
            };
            let inner_args = splice_internal_dots(heap, interner, cdr, caller_env);
            call_primitive(heap, interner, inner, inner_args, caller_env)
        }
        VAPPLY => apply::vapply_builtin(heap, interner, args, caller_env),
        LAPPLY => apply_family(heap, interner, args, caller_env),
        SEQ => seq_primitive_attributed(heap, interner, args, caller_env),
        REP => rep_dispatch(heap, interner, args, caller_env),
        MEAN | VAR | SD | MEDIAN => stat_primitive(heap, interner, id, args, caller_env),
        SORT => sort_internal_primitive(heap, interner, args, caller_env),
        REV => ordering_primitive(heap, interner, id, args, caller_env),
        UNIQUE => unique_primitive(heap, interner, args, caller_env),
        IFELSE => ifelse_primitive(heap, interner, args, caller_env),
        MATCH => match_primitive(heap, interner, args, caller_env),
        EXISTS => environment::lookup_variable(
            heap,
            interner,
            args,
            caller_env,
            environment::Lookup::Exists,
        ),
        DOLLAR_ASSIGN => dollar_assign_primitive(heap, interner, args, caller_env),
        TRYCATCH => trycatch_primitive(heap, interner, args, caller_env),
        ASSIGN_FN => assign_primitive(heap, interner, args, caller_env),
        GET => {
            environment::lookup_variable(heap, interner, args, caller_env, environment::Lookup::Get)
        }
        TEMPFILE => tempfile_primitive(heap, interner, args, caller_env),
        WRITELINES => writelines_primitive(heap, interner, args, caller_env),
        READLINES => readlines_primitive(heap, interner, args, caller_env),
        FILE_EXISTS => file_exists_primitive(heap, interner, args, caller_env),
        FILE_REMOVE => file_remove_primitive(heap, interner, args, caller_env),
        FILE_COPY => file_copy_primitive(heap, interner, args, caller_env),
        FILE_RENAME => file_rename_primitive(heap, interner, args, caller_env),
        ATTR => attr_primitive(heap, interner, args, caller_env),
        ATTR_ASSIGN => attr_assign_primitive(heap, interner, args, caller_env),
        ATTRIBUTES => attributes_primitive(heap, interner, args, caller_env),
        ATTRIBUTES_ASSIGN => attributes_assign_primitive(heap, interner, args, caller_env),
        LENGTH_ASSIGN => length_assign_primitive(heap, interner, args, caller_env),
        FILE_PATH => file_path_primitive(heap, interner, args, caller_env),
        DATA_FRAME => data_frame_primitive(heap, interner, args, caller_env),
        AGGREGATE => aggregate_primitive(heap, interner, args, caller_env),
        FACTOR => factor_primitive(heap, interner, args, caller_env),
        LEVELS => attrib_getter(heap, interner, args, caller_env, "levels"),
        LEVELS_ASSIGN => levels_assign_primitive(heap, interner, args, caller_env),
        SPRINTF => sprintf_primitive(heap, interner, args, caller_env),
        PARENT_ENV_SET => parent_env_set(heap, interner, args, caller_env),
        EMPTYENV => Ok(ValueId::EMPTY_ENV),
        STOPIFNOT => stopifnot_primitive(heap, interner, args, caller_env),
        SEQUENCE => sequence_primitive(heap, interner, args, caller_env),
        REP_INT => rep_int_primitive(heap, interner, args, caller_env),
        REP_LEN => rep_len_primitive(heap, interner, args, caller_env),
        SAMPLE => sample_primitive(heap, interner, args, caller_env, false),
        SAMPLE_INT => sample_primitive(heap, interner, args, caller_env, true),
        BUILTINS => builtins_primitive(heap, interner, args, caller_env),
        REGEXEC => regexec_primitive(heap, interner, args, caller_env),
        FILE_FN => file_primitive(heap, interner, args, caller_env),
        GZFILE => connections::compressed_file_primitive(
            heap,
            interner,
            args,
            caller_env,
            connections::CompressionCodec::Gzip,
        ),
        BZFILE => connections::compressed_file_primitive(
            heap,
            interner,
            args,
            caller_env,
            connections::CompressionCodec::Bzip2,
        ),
        XZFILE => connections::compressed_file_primitive(
            heap,
            interner,
            args,
            caller_env,
            connections::CompressionCodec::Xz,
        ),
        MEM_COMPRESS => mem_compress_primitive(heap, interner, args, caller_env),
        MEM_DECOMPRESS => mem_decompress_primitive(heap, interner, args, caller_env),
        GZCON => gzcon_primitive(heap, interner, args, caller_env),
        STDIN_CONN => standard_connection_primitive(heap, interner, args, caller_env, 0),
        STDOUT_CONN => standard_connection_primitive(heap, interner, args, caller_env, 1),
        STDERR_CONN => standard_connection_primitive(heap, interner, args, caller_env, 2),
        PIPE_FN => pipe_primitive(heap, interner, args, caller_env),
        IS_SYMBOL | IS_EXPRESSION | IS_LANGUAGE | IS_PAIRLIST | IS_SINGLE | IS_ATOMIC
        | IS_RECURSIVE => type_predicate_primitive(heap, interner, args, caller_env, id),
        INTERACTIVE => interactive_primitive(heap, interner, args, caller_env),
        DOT_C | DOT_FORTRAN | DOT_EXTERNAL | DOT_EXTERNAL2 | DOT_CALL | EXTERNAL_GRAPHICS => {
            foreign_interface_stub(heap, interner, args, caller_env, id)
        }
        TRACEMEM | RETRACEMEM | UNTRACEMEM => {
            tracemem_primitive(heap, interner, args, caller_env, id)
        }
        ISOPEN => isopen_primitive(heap, interner, args, caller_env),
        CLOSE_FN => close_primitive(heap, interner, args, caller_env),
        WRITECHAR => writechar_primitive(heap, interner, args, caller_env),
        READCHAR => readchar_primitive(heap, interner, args, caller_env),
        UNION => setop_primitive(heap, interner, args, caller_env, SetOp::Union),
        INTERSECT => setop_primitive(heap, interner, args, caller_env, SetOp::Intersect),
        SETDIFF => setop_primitive(heap, interner, args, caller_env, SetOp::Diff),
        SETEQUAL => setop_primitive(heap, interner, args, caller_env, SetOp::Equal),
        TABLE => table_primitive(heap, interner, args, caller_env),
        SETCLASS => setclass_primitive(heap, interner, args, caller_env),
        NEW_S4 => new_s4_primitive(heap, interner, args, caller_env),
        IS_S4 => is_s4_primitive(heap, interner, args, caller_env),
        SLOT => slot_primitive(heap, interner, args, caller_env),
        SLOTNAMES => slotnames_primitive(heap, interner, args, caller_env),
        STRPTIME => strptime_primitive(heap, interner, args, caller_env),
        PANSARI => pansari_primitive(heap, interner, args, caller_env),
        ARIMA_LIKE => arima_like_primitive(heap, interner, args, caller_env),
        GETQ0 => getq0_primitive(heap, interner, args, caller_env),
        KALMAN_LIKE => kalman_like_primitive(heap, interner, args, caller_env),
        KALMAN_FORE => kalman_fore_primitive(heap, interner, args, caller_env),
        KALMAN_SMOOTH => kalman_smooth_primitive(heap, interner, args, caller_env),
        STL_FIT => stl_fit_primitive(heap, interner, args, caller_env),
        FFT_C => fft_c_primitive(heap, interner, args, caller_env),
        AS_POSIXLT => as_posixlt_primitive(heap, interner, args, caller_env),
        UNCFILL_POSIXLT => datetime::uncfill_posixlt_primitive(heap, interner, args, caller_env),
        WRITEBIN => writebin_primitive(heap, interner, args, caller_env),
        READBIN => readbin_primitive(heap, interner, args, caller_env),
        DIM_ASSIGN => dim_assign_primitive(heap, interner, args, caller_env),
        DGAMMA | DGEOM | DNBINOM => dpq_primitive(heap, interner, id, args, caller_env),
        MATCHCALL => matchcall_primitive(heap, interner, args, caller_env),
        PAR => par_primitive(heap, interner, args, caller_env),
        LAYOUT => layout_primitive(heap, interner, args, caller_env),
        DWEIBULL => dpq_primitive(heap, interner, id, args, caller_env),
        SUMMARY_FN => summary_primitive(heap, interner, args, caller_env),
        MATRIX_MULT | CROSSPROD | TCROSSPROD | MAXCOL => {
            matrix_ops_primitive(heap, interner, id, args, caller_env)
        }
        USEMETHOD => usemethod_primitive(heap, interner, args, caller_env),
        NEXTMETHOD => nextmethod_primitive(heap, interner, args, caller_env),
        ORDER_FN => order_internal_primitive(heap, interner, args, caller_env),
        SORTED_FPASS => sorted_fpass_primitive(heap, interner, args, caller_env),
        QSORT => qsort_internal_primitive(heap, interner, args, caller_env),
        PSORT => psort_internal_primitive(heap, interner, args, caller_env),
        RADIXSORT => radixsort_internal_primitive(heap, interner, args, caller_env),
        WRAP_META => wrap_meta_primitive(heap, interner, args, caller_env),
        FIND_FN => find_primitive(heap, interner, args, caller_env),
        RANK_FN => rank_internal_primitive(heap, interner, args, caller_env),
        ORDERED_FN => ordered_primitive(heap, interner, args, caller_env),
        NA_OMIT | NA_EXCLUDE => na_action_primitive(heap, interner, id, args, caller_env),
        PRINT_DEFERRED_WARNINGS => {
            // GNU's R_PrintDeferredWarnings exactly: pending warnings drain
            // under the `In addition: ` header the moment try() renders its
            // caught error, exactly as errors.c arranges.
            if !heap.conditions.pending_warnings.is_empty() {
                let pending = std::mem::take(&mut heap.conditions.pending_warnings);
                crate::session::save_last_warning(heap, interner, &pending);
                let block = format!(
                    "In addition: {}",
                    crate::session::format_warning_block(&pending, heap.warning_limit())
                );
                heap.io.emit_message(&block);
            }
            Ok(ValueId::NIL)
        }
        SAVE => save_primitive(heap, interner, args, caller_env),
        LOAD => load_primitive(heap, interner, args, caller_env),
        DATA_FN => data_primitive(heap, interner, args, caller_env),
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
        TSP => attrib_getter(heap, interner, args, caller_env, "tsp"),
        ARRAY => array_primitive(heap, interner, args, caller_env),
        STRSPLIT => strsplit_primitive(heap, interner, args, caller_env),
        TRANSPOSE => transpose_with_dimnames(heap, interner, args, caller_env),
        IS_MATRIX => is_matrix_primitive(heap, interner, args, caller_env),
        AS_MATRIX => as_matrix_primitive(heap, interner, args, caller_env),
        SET_SEED => set_seed_primitive(heap, interner, args, caller_env),
        RUNIF => runif_primitive(heap, interner, args, caller_env),
        RNORM => rnorm_primitive(heap, interner, args, caller_env),
        FILTER_FN => filter_primitive(heap, interner, args, caller_env),
        MAPPLY => mapply_primitive(heap, interner, args, caller_env),
        VAR_COV => cov_primitive(heap, interner, args, caller_env),
        COR_FN => cor_primitive(heap, interner, args, caller_env),
        QUANTILE => quantile_primitive(heap, interner, args, caller_env),
        MAD => mad_primitive(heap, interner, args, caller_env),
        WEIGHTED_MEAN => weighted_mean_primitive(heap, interner, args, caller_env),
        NEGATE => negate_primitive(heap, interner, args, caller_env),
        EXPAND_GRID => expand_grid_primitive(heap, interner, args, caller_env),
        FINDINTERVAL => find_interval_primitive(heap, interner, args, caller_env),
        MAKE_NAMES => make_names_primitive(heap, interner, args, caller_env),
        MAKE_UNIQUE => make_unique_primitive(heap, interner, args, caller_env),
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
        UTF8TOINT => utf8toint_primitive(heap, interner, args, caller_env),
        INTTOUTF8 => inttoutf8_primitive(heap, interner, args, caller_env),
        VALIDUTF8 => validutf8_primitive(heap, interner, args, caller_env, false),
        VALIDENC => validutf8_primitive(heap, interner, args, caller_env, true),
        ENCODING_FN => encoding_primitive(heap, interner, args, caller_env),
        ENCODING_ASSIGN => encoding_assign_primitive(heap, interner, args, caller_env),
        RCAUCHY => rcauchy_primitive(heap, interner, args, caller_env),
        RGEOM => rgeom_primitive(heap, interner, args, caller_env),
        RWEIBULL => rweibull_primitive(heap, interner, args, caller_env),
        RNBINOM => rnbinom_primitive(heap, interner, args, caller_env),
        RHYPER => rhyper_primitive(heap, interner, args, caller_env),
        TRANSFORM => transform_primitive(heap, interner, args, caller_env),
        WITHIN => within_primitive(heap, interner, args, caller_env),
        AS_DATA_FRAME => as_data_frame_primitive(heap, interner, args, caller_env),
        MERGE_DF => merge_primitive(heap, interner, args, caller_env),
        ABBREVIATE => abbreviate_primitive(heap, interner, args, caller_env),
        FORMATC => formatc_primitive(heap, interner, args, caller_env),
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
        RASTER_IMAGE => raster_image_primitive(heap, interner, args, caller_env),
        DEV_OFF => dev_off_primitive(heap, interner, args, caller_env),
        DEV_CUR => dev_cur_primitive(heap, interner, args, caller_env),
        DEV_SET => dev_set_primitive(heap, interner, args, caller_env),
        DEV_LIST => dev_list_primitive(heap, interner, args, caller_env),
        DEV_NEXT => dev_next_prev_primitive(heap, interner, true, args, caller_env),
        DEV_PREV => dev_next_prev_primitive(heap, interner, false, args, caller_env),
        PIE_FN => pie_primitive(heap, interner, args, caller_env),
        STRIPCHART => stripchart_primitive(heap, interner, args, caller_env),
        DOTCHART => dotchart_primitive(heap, interner, args, caller_env),
        PRETTYNUM => prettynum_primitive(heap, interner, args, caller_env),
        SYSTEM_TIME => system_time_primitive(heap, interner, args, caller_env),
        DENSITY_FN => density_primitive(heap, interner, args, caller_env),
        GRID_FN => grid_primitive(heap, interner, args, caller_env),
        RUG_FN => rug_primitive(heap, interner, args, caller_env),
        DNORM | PNORM | QNORM | DPOIS | PPOIS | DBINOM | PBINOM | PBETA | DBETA | QBETA | DT
        | PT | QT | DF | PF | QF | DCAUCHY | DCHISQ | DEXP | PCAUCHY | QCAUCHY | PCHISQ
        | QCHISQ | PEXP | QEXP | PGAMMA | QGAMMA | PGEOM | QGEOM | PNBINOM | QNBINOM | PWEIBULL
        | QWEIBULL | QPOIS | QBINOM | DUNIF | PUNIF | QUNIF => {
            dpq_primitive(heap, interner, id, args, caller_env)
        }
        WITH_RESTARTS => with_restarts_primitive(heap, interner, args, caller_env),
        INVOKE_RESTART => invoke_restart_primitive(heap, interner, args, caller_env, false),
        TRY_INVOKE_RESTART => invoke_restart_primitive(heap, interner, args, caller_env, true),
        FIND_RESTART => find_restart_primitive(heap, interner, args, caller_env),
        WITH_CALLING_HANDLERS => with_calling_handlers_primitive(heap, interner, args, caller_env),
        NS_GET => ns_get_primitive(heap, interner, args, caller_env, false),
        NS_GET3 => ns_get_primitive(heap, interner, args, caller_env, true),
        LIBRARY => library_primitive(heap, interner, args, caller_env, false),
        REQUIRE => library_primitive(heap, interner, args, caller_env, true),
        GC_FN => gc_primitive(heap, interner, args, caller_env),
        SERIALIZE => serialize_primitive(heap, interner, args, caller_env),
        UNSERIALIZE => unserialize_primitive(heap, interner, args, caller_env),
        RAWCONNECTION => rawconnection_primitive(heap, interner, args, caller_env),
        RAWCONNECTION_VALUE => rawconnectionvalue_primitive(heap, interner, args, caller_env),
        ASNAMESPACE => asnamespace_primitive(heap, interner, args, caller_env),
        RPORT_LOADNAMESPACE => rport_loadnamespace_primitive(heap, interner, args, caller_env),
        RPORT_PACKAGE_VERSION => packages::source_package_version(heap, interner, args, caller_env),
        RPORT_ATTACHNAMESPACE => rport_attachnamespace_primitive(heap, interner, args, caller_env),
        RPORT_LOADEDNAMESPACES => {
            rport_loadednamespaces_primitive(heap, interner, args, caller_env)
        }
        RPORT_ISNAMESPACELOADED => {
            rport_isnamespaceloaded_primitive(heap, interner, args, caller_env)
        }
        FFT => fft_primitive(heap, interner, args, caller_env),
        POLYROOT => polyroot_primitive(heap, interner, args, caller_env),
        MATCHARG => matcharg_primitive(heap, interner, args, caller_env),
        CHAREXPAND => charexpand_primitive(heap, interner, args, caller_env),
        DATAMATRIX => datamatrix_primitive(heap, interner, args, caller_env),
        ALIST => alist_primitive(heap, interner, args, caller_env),
        TOUPPER | TOLOWER => case_transform_primitive(heap, interner, id, args, caller_env),
        CHARTR => chartr_primitive(heap, interner, args, caller_env),
        TRIMWS => trimws_primitive(heap, interner, args, caller_env),
        TABULATE => tabulate_primitive(heap, interner, args, caller_env),
        SYSTEM2 => system2_primitive(heap, interner, args, caller_env),
        LENGTHS => lengths_primitive(heap, interner, args, caller_env),
        SPLIT => split_primitive(heap, interner, args, caller_env),
        SWITCH => switch_primitive(heap, interner, args, caller_env),
        STRWRAP => strwrap_primitive(heap, interner, args, caller_env),
        XTFRM => xtfrm_primitive(heap, interner, args, caller_env),
        STARTSWITH | ENDSWITH => startsendswith_primitive(heap, interner, id, args, caller_env),
        SINGLE => single_primitive(heap, interner, args, caller_env),
        SINK => sink_primitive(heap, interner, args, caller_env),
        SINK_NUMBER => connections::sink_number(heap, interner, args, caller_env),
        SORT_LIST => sort_list_primitive(heap, interner, args, caller_env),
        SOURCE => source_primitive(heap, interner, args, caller_env, false),
        SYS_SOURCE => source_primitive(heap, interner, args, caller_env, true),
        SIGN => sign_primitive(heap, interner, args, caller_env),
        SEQ_INT => seq_int_primitive(heap, interner, args, caller_env),
        SCAN => scan_primitive(heap, interner, args, caller_env),
        RANGE_FN => range_primitive(heap, interner, args, caller_env),
        PMIN | PMAX => pminmax_primitive(heap, interner, id, args, caller_env),
        PMATCH => pmatch_primitive(heap, interner, args, caller_env),
        PROP_TABLE => prop_table_primitive(heap, interner, args, caller_env),
        ROW_FN | COL_FN => rowcol_primitive(heap, interner, id, args, caller_env),
        RELEVEL => relevel_primitive(heap, interner, args, caller_env),
        PATH_EXPAND => path_expand_primitive(heap, interner, args, caller_env),
        PCRE_CONFIG => pcre_config_primitive(heap, interner),
        RAWTOCHAR => rawtochar_primitive(heap, interner, args, caller_env),
        PTUKEY => ptukey_primitive(heap, interner, args, caller_env),
        COMPLEX_CTOR => complex_ctor(heap, interner, args, caller_env),
        PARSE_FN => parse_primitive(heap, interner, args, caller_env),
        SUBSTITUTE_FN => substitute_primitive(heap, interner, args, caller_env),
        GREGEXPR => gregexpr_primitive(heap, interner, args, caller_env),
        GSUB | SUB_FN => gsub_primitive(heap, interner, id, args, caller_env),
        OPTIONS_FN => options_primitive(heap, interner, args, caller_env),
        CBIND | RBIND => bind_primitive(heap, interner, id, args, caller_env),
        XTABS => xtabs_primitive(heap, interner, args, caller_env),
        GREPL => grep_primitive(heap, interner, args, caller_env, true),
        GREP => grep_primitive(heap, interner, args, caller_env, false),
        GREPRAW => regex::grep_raw_primitive(heap, interner, args, caller_env),
        REGEXPR => regexpr_primitive(heap, interner, args, caller_env),
        DIMNAMES => attrib_getter(heap, interner, args, caller_env, "dimnames"),
        DIMNAMES_ASSIGN => attrib_replacement(heap, interner, args, caller_env, "dimnames"),
        CLASS => class_getter(heap, interner, args, caller_env),
        CLASS_ASSIGN => attrib_replacement(heap, interner, args, caller_env, "class"),
        ROWNAMES => rowcolnames(heap, interner, args, caller_env, true),
        ROWNAMES_ASSIGN => rowcolnames_assign(heap, interner, args, caller_env, true),
        COLNAMES => rowcolnames(heap, interner, args, caller_env, false),
        COLNAMES_ASSIGN => rowcolnames_assign(heap, interner, args, caller_env, false),
        MATRIX => matrix_primitive(heap, interner, args, caller_env),
        PASTE => paste_primitive(heap, interner, args, caller_env, " "),
        PASTE0 => paste_primitive(heap, interner, args, caller_env, ""),
        NCHAR => nchar_primitive(heap, interner, args, caller_env),
        SQRT | EXP | ABS | FLOOR | CEILING | TRUNC | EXPM1 | LOG1P | ACOSH | ASINH | ATANH
        | COSPI | SINPI | TANPI => math_unary(heap, interner, id, args, caller_env),
        _ => return None,
    };
    Some(result)
}
