#![forbid(unsafe_code)]
//! Primitive builtin dispatch for the `ValueId` evaluator.
//! Domain modules implement the builtins. The registry maps their R names
//! to the identities used by both the evaluator and the dispatcher.

mod allnames;
mod apply;
pub use apply::{
    apply_family, apply_fun_multi, apply_fun_to, apply_fun_to_extra, apply_sequence_elements,
    asplit_impl, filter_primitive, mapply_primitive, negate_primitive, negation_body,
    simplify_sapply,
};

mod arithmetic;
use arithmetic::complex_ctor;
pub use arithmetic::{
    Numeric, arithmetic, as_complex_vec, as_reals, comparison, complex_arithmetic, complex_na,
    concat_vectors, cospi_exact, droplevels_impl, eval_args_up_to, fold_numeric, is_na_primitive,
    lgamma1p, logic_elementwise, logic_not, logic_short_circuit, logicals_of_value, math_unary,
    math2_primitive, numeric_operands, numerics_of, parse_gnu_double, pminmax_primitive,
    propagate_attributes, range_primitive, reduction, round_half_even, seq_int_primitive,
    sign_primitive, sinpi_exact, stat_primitive, summary_primitive, tanpi_exact, trig_unary,
};

mod attributes;
use attributes::reorder_attributes;
pub use attributes::{
    attr_assign_primitive, attr_primitive, attrib_getter, attrib_replacement,
    attributes_assign_primitive, attributes_primitive, class_getter, dim_assign_primitive,
    length_assign_primitive, names_assign_core, names_assign_primitive, names_primitive,
    remove_attrib, resize_vector, rowcolnames, rowcolnames_assign, strip_attrib,
};

mod bytecode;
mod char_class;
mod cholesky;
mod rd;

mod coercion;
mod sampling;
pub use coercion::{
    alloc_homogeneous, coerce_character, coerce_integer, coerce_logical, coerce_real,
    unify_slice_elements,
};
use coercion::{
    copy_shallow_attributes, first_as_integer, first_as_logical, matrix_rows_cols,
    scalar_logical_value,
};

mod conditions;
pub use conditions::{
    apply_closure_value, build_restart_object, find_restart_primitive, fire_calling_handlers,
    fire_calling_handlers_classes, fire_calling_handlers_classes_nl, fire_calling_handlers_nl,
    invoke_restart_primitive, promise_args, restart_field_string, signal_deprecated_warning,
    signal_warning, signal_warning_conditional_newline, signal_warning_with_call,
    stopifnot_primitive, with_calling_handlers_primitive, with_restarts_primitive,
};

mod connections;
mod write_table;
pub use connections::{
    ConnCell, ConnKind, ConnState, cat_internal_primitive, close_primitive, collect_bin_args,
    connection_write, file_copy_primitive, file_exists_primitive, file_path_primitive,
    file_primitive, file_remove_primitive, file_rename_primitive, gzcon_primitive, is_connection,
    isopen_primitive, mem_compress_primitive, mem_decompress_primitive, open_file_connection,
    pipe_primitive, rawconnection_primitive, rawconnectionvalue_primitive, read_dcf_primitive,
    readbin_primitive, readchar_primitive, readlines_primitive, scalar_usize, scan_primitive,
    sink_primitive, standard_connection_primitive, with_conn, writebin_primitive,
    writechar_primitive, writelines_primitive,
};

mod dataframe;
use dataframe::prepare_df_column;
pub use dataframe::{
    aggregate_primitive, as_data_frame_primitive, bind_primitive, build_data_frame,
    coerce_column_piece, concat_columns, data_frame_env, data_frame_primitive, data_frame_shape,
    datamatrix_primitive, element_text, expand_grid_primitive, merge_key_encode, merge_primitive,
    na_column_like, transform_primitive, within_primitive,
};

mod datetime;
pub use datetime::{
    as_posixlt_primitive, auto_difftime_units, civil_from_days, days_in_month, difftime_units,
    is_difftime_classed, is_posixlt_classed, posixlt_carry_names, posixlt_to_epochs, seq_datetime,
    strip_all_attributes, strptime_primitive, unit_seconds,
};

mod dispatch;
pub use dispatch::{
    bind_ops_generic, boxplot_generic, class_vector, dispatch_or_eval_probe, first_frame_value,
    implicit_class_vector, lines_generic, nextmethod_primitive, ops_generic_name, plot_generic,
    points_generic, s3_apply, try_method_dispatch, try_method_dispatch_evaluated,
    usemethod_primitive,
};
use dispatch::{eval_ops_method_call, lookup_method_function_in_chain, s3_apply_args};

mod environment;
use environment::bind_list_to_env;
pub use environment::{
    assign_primitive, dollar_assign_primitive, dollar_primitive, enclosure_chain, env_search_name,
    find_primitive, invoke_active_write, ls_primitive, parent_env_set, read_binding,
    search_path_names,
};

pub(crate) use evaluation::{build_traceback_pairlist, make_srcfilecopy};
mod evaluation;
pub use evaluation::{
    alist_primitive, assign_form, function_form, gc_primitive, internal_transparent_call_text,
    is_ordered_classed, language_elements, language_rebuild, loop_jump_or_site_error,
    matchcall_primitive, parse_primitive, parse_source, reconstruct_call_text, return_form,
    substitute_in_tree, substitute_primitive, switch_primitive, trycatch_primitive,
};
use evaluation::{
    coerce_logical_scalar, collect_pairlist_cells, eval_internal_args, evaluated_pairlist,
    force_arg, format_block_stmt, name_sym_obj,
};
pub use r_core::eval::{
    brace_form, for_form, if_form, repeat_form, sequence_elements, truthy, while_form,
};

mod factor;
mod fexact;
pub use factor::{
    aperm_impl, class_contains, factor_primitive, levels_assign_primitive, ordered_primitive,
    rebuild_factor, refactor_dropping_unused, relevel_primitive,
};

mod foreign;
mod surface;
use crate::packages::native_registration_of;
pub use foreign::foreign_interface_stub;
use foreign::{pairlist_tag_text, raw_args_tagged};

mod layers;
mod linalg;
pub use linalg::solve_primitive;
use linalg::{la_dgecon_internal, la_dtrcon_internal, la_zgecon_internal, la_ztrcon_internal};

mod matching;
pub use matching::{
    SetOp, element_keys, match_keys, match_positions, match_primitive, matcharg_primitive,
    membership_primitive, pmatch_primitive, setop_primitive, table_primitive, unique_primitive,
};

mod margins;
mod matrix;
pub use matrix::{
    array_primitive, as_matrix_primitive, crossprod_dimnames, extract_matrix_margin,
    is_matrix_primitive, matrix_ops_primitive, matrix_primitive, matrix_shape,
    prop_table_primitive, rowcol_primitive, tabulate_primitive, transpose_primitive,
    xtabs_primitive,
};

mod optim;
use optim::{
    nlm_fit_primitive, optim_bfgs_native_adapter, optim_cg_native_adapter, optim_nm_native_adapter,
    optim_sann_native_adapter, optimhess_native_adapter, real_values,
};

mod options;
pub use options::{args_has_false_tag, has_true_tag, lookup_option, options_primitive};

mod order;
pub use order::{
    OrderKey, collect_order_args, compare_keys, find_interval_primitive, flag_lookup,
    ifelse_primitive, na_action_primitive, order_internal_primitive, order_keys, order_primitive,
    ordering_primitive, psort_internal_primitive, qsort_internal_primitive, quantifier_primitive,
    radixsort_internal_primitive, rank_internal_primitive, rank_primitive, sort_internal_primitive,
    sort_list_primitive, sorted_fpass_primitive, which_primitive, wrap_meta_primitive,
    xtfrm_primitive,
};

mod packages;
use packages::load_source_package;
pub use packages::{
    asnamespace_primitive, library_primitive, ns_get_primitive, rport_attachnamespace_primitive,
    rport_isnamespaceloaded_primitive, rport_loadednamespaces_primitive,
    rport_loadnamespace_primitive, source_primitive,
};

pub(crate) mod printing;
use printing::format_real_vector_params;
pub use printing::{
    BinArgs, ConvSpec, coerce_s3_method, format_spec, formatc_primitive, parse_format_pieces,
    print_default_internal_primitive, print_default_render, sprintf_primitive,
};

mod regex;
pub use regex::{
    gregexpr_primitive, grep_primitive, gsub_primitive, pcre_config_primitive,
    regex_workspace_guard, regexec_primitive, regexpr_primitive,
};

mod registry;
use registry::{DirectInternal, gnu_internal_only_primitive};
pub use registry::{builtins_primitive, primitive_id_for_name, primitive_names};

mod s4;
pub use s4::{
    is_s4_primitive, new_s4_primitive, s4_all_slots, s4_inherits, s4_slot_get, s4_slot_set,
    setclass_primitive, slot_primitive, slotnames_primitive,
};

mod serialization;
#[cfg(test)]
pub(crate) use serialization::{RdsCompression, compress_rds_bytes};
pub use serialization::{
    data_primitive, decompress_transparent, load_primitive, read_rds_primitive, save_primitive,
    save_rds_primitive, serialize_primitive, sniff_decompress, unserialize_primitive,
};

mod splines_native;
use splines_native::{spline_basis_native_adapter, spline_value_native_adapter};

mod fourier;
mod htest_native;
mod port_native;
mod stats_direct;
pub use fourier::{fft_c_primitive, fft_primitive};
use fourier::{fft_native_adapter, mvfft_native_adapter};
mod stats_native;
use stats_native::{
    approx_native_adapter, approx_test_native_adapter, arima_css_native_adapter,
    arima_gradtrans_native_adapter, arima_invtrans_native_adapter, arima_like_native_adapter,
    arima_trans_pars_native_adapter, arima_undo_pars_native_adapter, cdqrls_native_adapter,
    cfilter_native_adapter, dpermdist1_native_adapter, dpermdist2_native_adapter, dpq_entry_for,
    dpq_native_adapter, getq0_native_adapter, getq0bis_native_adapter, kalman_fore_native_adapter,
    kalman_like_native_adapter, kalman_smooth_native_adapter, mono_fc_native_adapter,
    named_list_element, nextn_native_adapter, pacf1_native_adapter, rfilter_native_adapter,
    scalar_numeric_value, spline_coef_native_adapter, spline_eval_native_adapter,
    spline_eval_primitive, spline_fit_primitive, strict_integer_vector, strict_real_vector,
    tsconv_native_adapter,
};
pub use stats_native::{
    arima_like_primitive, bincode_primitive, getq0_primitive, kalman_fore_primitive,
    kalman_like_primitive, kalman_smooth_primitive, legacy_stats_closure, pansari_primitive,
    polyroot_primitive, rowsum_df_primitive, rowsum_matrix_primitive, stl_fit_primitive,
};

mod bits;
mod iconv;
mod native_encoding;
mod strings;
mod strtrim;
mod tools_text;
use strings::gnu_boolean_scalar;
pub use strings::{
    abbreviate_primitive, case_transform_primitive, char_expand_impl, charexpand_primitive,
    chartr_primitive, encoding_assign_primitive, encoding_primitive, inttoutf8_primitive,
    make_names_primitive, make_names_texts, make_one_name, make_one_name_allow,
    make_unique_primitive, nchar_primitive, paste_primitive, rawtochar_primitive,
    startsendswith_primitive, strings_of_value, strsplit_primitive, strwrap_primitive,
    substr_assign_primitive, transform_strings, trimws_primitive, utf8toint_primitive,
    validutf8_primitive,
};
use tools_text::tools_delim_match_native_adapter;

mod subassign;
pub use subassign::{
    assign_replacement, replace_s3_dispatch, subset_assign_primitive, subset_replace,
    subset2_assign_primitive,
};

mod subset;
pub use subset::{
    coordinate_positions, data_frame_matrix_subset, extract_elements, extract_positions,
    extract_primitive, extract_primitive_with_dispatch, extract_s3_dispatch, interner_na_string,
    matrix_subset, subset_impl, subset_positions, subset_primitive,
};
use subset::{language_from_subset_list, parse_diag_dim, prepare_first_operand};

mod system;
pub use system::{
    path_expand_primitive, system_time_primitive, system2_primitive, tempfile_primitive,
};

mod types;
pub use types::{
    any_na_in_value, charsxp_identical, element_is_na, inherits_any_class, interactive_primitive,
    is_factor, structural_identical, tracemem_primitive, type_predicate_primitive,
};

mod vectors;
pub use vectors::{
    collect_variadic_inputs, colon_primitive, concat_primitive, concat_primitive_inner,
    finish_rep_classed, islistfactor_primitive, iteration_names, iteration_names_impl,
    length_primitive, lengths_primitive, rep_dispatch, rep_dispatch_inner, rep_each,
    rep_int_primitive, rep_len_primitive, rep_per_element, rep_primitive, repeat_elements,
    reverse_value, seq_primitive, sequence_primitive, single_primitive, split_primitive,
    unlist_internal_primitive, unlist_primitive, vector_constructor,
};

use r_core::attrib::string_vec;
pub use r_core::attrib::{
    attrib_names, get_attrib, get_attrib_public, is_date_classed, is_posixct_classed,
    string_vec_pub,
};
#[allow(hidden_glob_reexports)]
pub use r_core::prim::*;
#[allow(hidden_glob_reexports)]
pub use r_graphics::*;
#[allow(hidden_glob_reexports)]
pub use r_stats::*;

use r_core::eval::{EvalError, EvalResult, RSignal, eval, force_if_promise};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;

pub use r_core::primitive_ids;

use r_core::primitive_ids::PrimitiveId;

pub use primitive_ids::LAZY_PACKAGE_VARIABLE;
use primitive_ids::{
    ABBREVIATE, ABLINE_FN, ABS, ACOS, ACOSH, ADD, ADDMARGINS, ADDNA, AGGREGATE, AGREP, AGREPL,
    ALIST, ALL, AND, ANY, ANYDUPLICATED, ANYNA, APERM, APPLY, ARG_C, ARGS, ARIMA_LIKE, ARIMA0_EVAL,
    ARRAY, ARROWS_FN, AS_CALL, AS_CHARACTER, AS_COMPLEX, AS_DATA_FRAME, AS_ENVIRONMENT, AS_FACTOR,
    AS_INTEGER, AS_LIST, AS_LOGICAL, AS_MATRIX, AS_NAME, AS_NUMERIC, AS_ORDERED, AS_PAIRLIST,
    AS_POSIXCT, AS_POSIXLT, AS_RAW, AS_VECTOR, ASIN, ASINH, ASNAMESPACE, ASPLIT, ASSIGN, ASSIGN_FN,
    AT_ASSIGN, AT_OP, ATAN, ATAN2, ATANH, ATTACH, ATTR, ATTR_ASSIGN, ATTRIBUTES, ATTRIBUTES_ASSIGN,
    AVE, AXIS_FN, BACKSOLVE, BARPLOT, BASEENV, BASENAME, BESSEL_I, BESSEL_J, BESSEL_K, BESSEL_Y,
    BETA, BINDING_IS_ACTIVE, BINDING_IS_LOCKED, BINDTEXTDOMAIN, BODY_FN, BOX_FN, BOXPLOT,
    BOXPLOT_STATS, BRACE, BREAK, BROWSER_FN, BUILTINS, BZFILE, C_PKG_DEP_SCAN, CACHE_CLASS,
    CALL_FN, CAPABILITIES, CAPTURE_OUTPUT, CAT, CBIND, CEILING, CHAR_TO_RAW, CHARACTER_CTOR,
    CHAREXPAND, CHARMATCH, CHARTR, CHOOSE, CLASS, CLASS_ASSIGN, CLOSE_FN, CM_COLORS, COL_FN,
    COLMEANS, COLNAMES, COLNAMES_ASSIGN, COLON, COLORS_FN, COLOURS_FN, COLSUMS, COMMENT_ASSIGN,
    COMMENT_FN, COMPLETE_CASES, COMPLEX_CTOR, COMPUTE_RESTARTS, CONCAT, CONDITION_CALL,
    CONDITION_MESSAGE, CONJ_C, COR_FN, COS, COSH, COSPI, CROSSPROD, CSTACK_INFO, CUMMAX, CUMMIN,
    CUMPROD, CUMSUM, CUMVAR, CURVE_FN, CUT, DATA_FN, DATA_FRAME, DATAMATRIX, DATE_FN, DBETA,
    DBINOM, DCAUCHY, DCHISQ, DECLARE, DENSITY_FN, DEPARSE1, DETACH, DEV_CUR, DEV_LIST, DEV_NEXT,
    DEV_OFF, DEV_PREV, DEV_SET, DEXP, DF, DGAMMA, DGEOM, DGET, DIAG, DIFF, DIGAMMA, DIM,
    DIM_ASSIGN, DIMNAMES, DIMNAMES_ASSIGN, DIR_CREATE, DIR_EXISTS, DIRNAME, DIV, DMULTINOM,
    DNBINOM, DNORM, DO_CALL, DOLLAR, DOLLAR_ASSIGN, DOT_C, DOT_CALL, DOT_CLASS2, DOT_EXTERNAL,
    DOT_EXTERNAL2, DOT_FORTRAN, DOT_SUBSET, DOT_SUBSET2, DOTCHART, DOTS_ELT, DOTS_LENGTH,
    DOTS_NAMES, DPOIS, DPUT, DROP_FN, DROPLEVELS, DT, DUNIF, DUPLICATED, DWEIBULL, EIGEN_GENERAL,
    EMPTYENV, ENC2NATIVE, ENC2UTF8, ENCODING_ASSIGN, ENCODING_FN, ENDSWITH, ENV_IS_LOCKED,
    ENV2LIST, ENVIRONMENT, ENVIRONMENT_ASSIGN, ENVIRONMENT_NAME, EQ, EVAL_FN, EXEC, EXISTS, EXP,
    EXPAND_GRID, EXPM1, EXPRESSION_FN, EXTERNAL_GRAPHICS, EXTRACT, EXTSOFTVERSION, FACTOR,
    FACTORIAL, FFT, FFT_C, FILE_ACCESS, FILE_APPEND, FILE_COPY, FILE_CREATE, FILE_EXISTS, FILE_FN,
    FILE_INFO, FILE_LINK, FILE_PATH, FILE_REMOVE, FILE_RENAME, FILE_SYMLINK, FILTER_FN, FIND_FN,
    FIND_PACKAGE, FIND_RESTART, FINDINTERVAL, FIVENUM, FLOOR, FLUSH_FN, FOR, FORCEANDCALL, FORMALS,
    FORMAT, FORMAT_DF, FORMAT_INFO, FORMATC, FUNCTION, GAMMAFN, GC_FN, GC_TIME, GCINFO, GCTORTURE,
    GCTORTURE2, GE, GET, GET_OPTION, GET_RVERSION, GETERRMESSAGE, GETQ0, GETTEXT, GETWD, GL,
    GLOBALENV, GRAY_FN, GREGEXPR, GREP, GREPL, GREPRAW, GREY_FN, GRID_FN, GSUB, GT, GZCON, GZFILE,
    HEAD_FN, HEAT_COLORS, HIST, HSV_FN, ICONV, IDENTICAL, IDENTITY_FN, IDIV, IF, IFELSE, IM_C, IN,
    INHERITS, INTEGER_CTOR, INTERACTION, INTERACTIVE, INTERNAL, INTERRUPTS_SUSPENDED, INTERSECT,
    INTTOUTF8, INVISIBLE, INVOKE_RESTART, IQR_FN, IS_ARRAY, IS_ATOMIC, IS_CALL, IS_CHARACTER_FN,
    IS_COMPLEX, IS_DATA_FRAME, IS_DOUBLE_FN, IS_ENVIRONMENT, IS_EXPRESSION, IS_FACTOR, IS_FINITE,
    IS_FUNCTION, IS_GENERIC, IS_INFINITE, IS_INTEGER_FN, IS_LANGUAGE, IS_LIST, IS_LOADED,
    IS_LOGICAL_FN, IS_MATRIX, IS_METHODS_DISPATCH_ON, IS_NA, IS_NAN, IS_NULL, IS_NUMERIC_FN,
    IS_OBJECT, IS_ORDERED, IS_PAIRLIST, IS_PRIMITIVE, IS_RAW, IS_RECURSIVE, IS_RESTART, IS_S4,
    IS_S4_TEST, IS_SINGLE, IS_SYMBOL, IS_TRUE, IS_UNSORTED, IS_VECTOR, ISOPEN, KALMAN_FORE,
    KALMAN_LIKE, KALMAN_SMOOTH, L10N_INFO, LAPPLY, LAYOUT, LAZYLOADDBFETCH, LBETA, LBFGSB_FIT,
    LCHOOSE, LE, LENGTH, LENGTH_ASSIGN, LENGTHS, LEVELS, LEVELS_ASSIGN, LFACTORIAL, LGAMMAFN,
    LIB_PATHS, LIBRARY, LINES_FN, LIST, LIST_DIRS, LIST_FILES, LIST2ENV, LOAD, LOCAL_FN,
    LOCK_BINDING, LOCK_ENVIRONMENT, LOESS_FN, LOG, LOG1P, LOG2, LOG10, LOGICAL_CTOR, LOGLIN_FIT,
    LOWESS, LS, LT, MAD, MAKE_ACTIVE_BINDING, MAKE_NAMES, MAKE_UNIQUE, MAPPLY, MATCH, MATCHARG,
    MATCHCALL, MATPLOT, MATRIX, MATRIX_MULT, MAX, MAXCOL, MEAN, MEDIAN, MEM_COMPRESS,
    MEM_DECOMPRESS, MEMORY_PROFILE, MERGE_DF, MESSAGE_FN, METHODS, MIN, MISSING_FN, MOD, MOD_C,
    MODE_FN, MTEXT, MUL, NA_EXCLUDE, NA_OMIT, NAMES, NAMES_ASSIGN, NARGS, NCHAR, NCOL, NCOL_FN, NE,
    NEGATE, NEW_ENV, NEW_S4, NEXT, NEXTMETHOD, NGETTEXT, NLM_FIT, NORMALIZE_PATH, NOT, NROW,
    NROW_FN, NS_GET, NS_GET3, NUMERIC, NZCHAR, OLDCLASS, OLDCLASS_ASSIGN, OLSONNAMES, ON_EXIT,
    OPTIONS_FN, OR, ORDER_FN, ORDERED_FN, PAIRLIST_CTOR, PALETTE_FN, PANSARI, PAR, PAREN,
    PARENT_ENV, PARENT_ENV_SET, PARENT_FRAME, PARSE_FN, PASTE, PASTE0, PATH_EXPAND, PBETA, PBINOM,
    PCAUCHY, PCHISQ, PCRE_CONFIG, PDF_FN, PEXP, PF, PGAMMA, PGEOM, PIE_FN, PIPE_FN, PLOT_FN,
    PLOT_NEW, PLOT_WINDOW, PMATCH, PMAX, PMIN, PNBINOM, PNG_FN, PNORM, POINTS_FN, POLYGON_FN,
    POLYROOT, POS_TO_ENV, POSTSCRIPT_FN, POW, PPOIS, PREDICT_FN, PRETTY_FN, PRETTYNUM,
    PRIMITIVE_FN, PRIMTRACE, PRIMUNTRACE, PRINT, PRINT_DEFERRED_WARNINGS, PROC_TIME, PROD,
    PROP_TABLE, PSIGAMMA, PSORT, PT, PTUKEY, PUNIF, PUSH_BACK_LENGTH, PWEIBULL, QBETA, QBINOM,
    QCAUCHY, QCHISQ, QEXP, QF, QGAMMA, QGEOM, QNBINOM, QNORM, QPOIS, QR_APPLY, QR_FACTOR, QSORT,
    QT, QUANTILE, QUNIF, QUOTE, QWEIBULL, R_VERSION_FN, R2DTABLE, RADIXSORT, RAINBOW, RANGE_FN,
    RANK_FN, RASTER_IMAGE, RAW_CTOR, RAWCONNECTION, RAWCONNECTION_VALUE, RAWTOCHAR, RBETA, RBIND,
    RBINOM, RCAUCHY, RCHISQ, RE_C, READ_RDS, READBIN, READCHAR, READLINES, RECT_FN, REG_FINALIZER,
    REGEXEC, REGEXPR, RELEVEL, REP, REP_INT, REP_LEN, REPEAT, REQUIRE, RESTART_DESCRIPTION,
    RETRACEMEM, RETURN, REV, REXP, RF_DIST, RGAMMA, RGB_FN, RGB2HSV, RGEOM, RHYPER, RLNORM, RLOGIS,
    RM, RNBINOM, RNGKIND, RNORM, ROUND, ROW_FN, ROW_NAMES, ROW_NAMES_SET, ROWMEANS, ROWNAMES,
    ROWNAMES_ASSIGN, ROWSUMS, RPOIS, RPORT_ATTACHNAMESPACE, RPORT_ISNAMESPACELOADED,
    RPORT_LOADEDNAMESPACES, RPORT_LOADNAMESPACE, RPORT_PACKAGE_VERSION, RSMIRNOV, RT, RUG_FN,
    RUNIF, RWEIBULL, SAMPLE, SAMPLE_INT, SAVE, SAVE_RDS, SCAN, SD, SEARCH_FN, SEARCHPATHS,
    SEGMENTS_FN, SEQ, SEQ_ALONG, SEQ_INT, SEQ_LEN, SEQUENCE, SERIALIZE, SET_SEED, SETCLASS,
    SETDIFF, SETEQUAL, SETERRMESSAGE, SETNAMES, SETWD, SHORT_AND, SHORT_OR, SIGN, SIGNIF, SIN,
    SINGLE, SINH, SINK, SINK_NUMBER, SINPI, SLOT, SLOTNAMES, SOLVE_FN, SORT, SORT_LIST,
    SORTED_FPASS, SOURCE, SPLINE_EVAL, SPLINE_FIT, SPLIT, SPRINTF, SQRT, STANDARDGENERIC,
    STARTSWITH, STDERR_CONN, STDIN_CONN, STDOUT_CONN, STEM, STL_FIT, STOP, STOPIFNOT, STORAGE_MODE,
    STORAGE_MODE_ASSIGN, STRIPCHART, STRPTIME, STRSPLIT, STRWRAP, SUB, SUB_FN, SUBSET,
    SUBSET_ASSIGN, SUBSET2_ASSIGN, SUBSTITUTE_FN, SUBSTR, SUM, SUMMARY_FN, SUPERASSIGN,
    SUPPRESS_MESSAGES, SUPPRESS_WARNINGS, SVD_FACTOR, SVG_FN, SWITCH, SYS_CALL, SYS_CHMOD,
    SYS_DATE, SYS_FRAME, SYS_FUNCTION, SYS_GETENV, SYS_GETLOCALE, SYS_GETPID, SYS_INFO,
    SYS_LOCALECONV, SYS_NFRAME, SYS_PARENT, SYS_READLINK, SYS_SETENV, SYS_SETLOCALE, SYS_SOURCE,
    SYS_TIME, SYS_UMASK, SYS_UNSETENV, SYS_WHICH, SYSTEM, SYSTEM_FILE, SYSTEM_TIME, SYSTEM2, TABLE,
    TABULATE, TAIL_FN, TAILCALL, TAN, TANH_F, TANPI, TCROSSPROD, TEMPDIR, TEMPFILE, TERRAIN_COLORS,
    TEXT_FN, TILDE, TITLE_FN, TOLOWER, TOPO_COLORS, TOSTRING, TOUPPER, TRACEMEM, TRANSFORM,
    TRANSPOSE, TRIGAMMA, TRIMWS, TRUNC, TRY_INVOKE_RESTART, TRYCATCH, TSP, TSP_ASSIGN, TYPEOF,
    UNCFILL_POSIXLT, UNCLASS, UNION, UNIQUE, UNLINK, UNLIST, UNLOCK_BINDING, UNNAME, UNSERIALIZE,
    UNTRACEMEM, URL_FN, USEMETHOD, UTF8TOINT, VALIDENC, VALIDOBJECT, VALIDUTF8, VAPPLY, VAR,
    VAR_COV, VECTOR_FN, WARNING, WEIGHTED_MEAN, WHICH, WHICH_MAX, WHICH_MIN, WHILE,
    WITH_CALLING_HANDLERS, WITH_RESTARTS, WITHIN, WITHVISIBLE, WRAP_META, WRITEBIN, WRITECHAR,
    WRITELINES, XTABS, XTFRM, XZFILE,
};
use primitive_ids::{
    BINCODE, DFLTSTOP, FILE_CHOOSE, ISLISTFACTOR, PRINT_DEFAULT_INTERNAL, ROWSUM_DF, ROWSUM_MATRIX,
    SUBSTR_ASSIGN,
};

/// Invoke a primitive with an unevaluated argument pairlist in the caller's
/// environment — the same contract GNU primitives receive. The visibility
/// flag lands here centrally: every primitive is visible except GNU's
/// invisible-returning forms, and the flag is set AFTER the body completes
/// so inner evaluations never leak their state into the caller's answer.
/// Expand a bare `...` cell in an internal argument pairlist exactly as
/// GNU's dots forwarding arranges. The visible dots cells copy through with
/// their promise payloads and tags intact; an empty dots pairlist drops the
/// forwarding cell. This is the same lattice the evaluator applies on the
/// normal call path, factored here because .Internal deliberately bypasses
/// ordinary call evaluation before dispatching the inner primitive.
fn splice_internal_dots(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> ValueId {
    let dots_sym = interner.intern_symbol("...");
    let mut source: Vec<(ValueId, ValueId)> = Vec::new();
    let mut cursor = args;
    let mut found = false;
    for _ in 0..100_000 {
        match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => {
                if matches!(heap.object(*car), Some(RObject::Symbol { name, .. }) if *name == dots_sym)
                {
                    found = true;
                }
                source.push((*car, *tag));
                if *cdr == ValueId::NIL {
                    break;
                }
                cursor = *cdr;
            }
            _ => break,
        }
    }
    if !found {
        return args;
    }
    let mut expanded: Vec<(ValueId, ValueId)> = Vec::new();
    let mut spliced = false;
    for (car, tag) in source {
        if matches!(heap.object(car), Some(RObject::Symbol { name, .. }) if *name == dots_sym) {
            if let Some(cells) = r_core::eval::dots_cells(heap, interner, caller_env) {
                expanded.extend(cells);
                spliced = true;
            }
        } else {
            expanded.push((car, tag));
        }
    }
    if !spliced {
        return args;
    }
    let mut rebuilt = ValueId::NIL;
    for (car, tag) in expanded.iter().rev() {
        rebuilt = heap.alloc(RObject::Pairlist {
            car: *car,
            cdr: rebuilt,
            tag: *tag,
        });
    }
    rebuilt
}

/// R.Version() returns the plain named list. Only the version constants
/// carry the simple.list class for printing and subsetting.
pub(crate) fn version_info(heap: &mut Heap, interner: &mut SymbolInterner) -> EvalResult {
    let fields = r_core::compatibility_target::FIELDS.map(|(name, text)| {
        (
            name,
            heap.alloc(RObject::String(vec![interner.intern_string(text)])),
        )
    });
    r_core::prim::named_list(heap, interner, fields.to_vec())
}

/// Hidden lazy-database variable fetch. Arguments are the package and
/// variable strings embedded in the promise call; the returned object is
/// cached by the ordinary promise-force machinery in r-core.
pub fn lazy_package_variable_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let package = string_operand(heap, interner, operands[0])
        .ok_or(EvalError::TypeError("lazy package name must be character"))?;
    let name = string_operand(heap, interner, operands[1])
        .ok_or(EvalError::TypeError("lazy variable name must be character"))?;
    let has_gnu_database = heap
        .packages
        .namespace_runtime
        .get(&package)
        .is_some_and(|runtime| !runtime.lazy_databases.is_empty());
    if has_gnu_database {
        return crate::lazyload::load_database_variable_result(heap, interner, &package, &name)
            .map_err(|error| EvalError::Condition(error).into());
    }
    crate::packages::load_package_variable(heap, interner, &package, &name).ok_or(
        EvalError::Condition(format!(
            "lazy-load database for package '{package}' is corrupt or missing binding '{name}'"
        ))
        .into(),
    )
}

pub fn call_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut result = call_primitive_inner(heap, interner, id, args, caller_env);
    if heap.graphics.discard_overflowed_page() {
        result = Err(EvalError::TypeError("retained graphics scene exceeds byte limit").into());
    }
    // Mathlib warnings collect in the session-owned MathState during
    // evaluation; drain and re-signal each through GNU's warning machinery
    // while the dynamic extent still holds the caller's condition handlers.
    // The drain's handler invocations are user-code windows exactly as the
    // core's protect_eval_result_payload arranges: the dispatch outcome
    // rides a scoped frame across them so a safepoint inside a calling
    // handler can never sweep the value the primitive already produced.
    let drain_roots = heap.eval.eval_roots.frame();
    r_core::eval::protect_eval_result_payload(&drain_roots, &result);
    let drained = heap.math.warnings.drain();
    if !drained.is_empty() {
        // A returning handler must not replace the primitive's visibility.
        let visible = heap.eval.visible;
        let _pending = heap.hold_pending_error(&mut result);
        // GNU's warning-call attribution exactly as findCall answers it:
        // mathlib warnings observe the primitive's own evaluated call —
        // the user's invocation verbatim, alias head included — never an
        // enclosing closure's frame or a synthesized reconstruction. The
        // call rides heap.eval.primitive_call from the core dispatch, threading
        // explicitly into the signal path without touching the context
        // stack or sys.parent's accounting.
        let call = heap.eval.primitive_call;
        // GNU's .Internal attribution exactly — warnings raised inside an
        // internal-wrapped execution attribute to the enclosing wrapper's
        // own call exactly as the user's invocation reads, direct
        // primitives keeping their alias call expression untouched.
        let call = if matches!(
            heap.object(call),
            Some(RObject::Language { car, .. }) if matches!(
                heap.object(*car),
                Some(RObject::Symbol { name, .. }) if matches!(interner.symbol_name(*name), ".Internal" | ".Call")
            )
        ) {
            heap.eval.contexts
                .iter()
                .rev()
                .map(|ctx| ctx.call)
                .find(|c| {
                    matches!(heap.object(*c), Some(RObject::Language { .. }))
                        && !matches!(
                            heap.object(*c),
                            Some(RObject::Language { car, .. }) if matches!(
                                heap.object(*car),
                                Some(RObject::Symbol { name, .. }) if matches!(interner.symbol_name(*name), ".Internal" | ".Call")
                            )
                        )
                })
                .unwrap_or(call)
        } else {
            call
        };
        // Nested handlers can drain their own warnings. Keep this batch's
        // storage charged to its originating heap for the whole callback
        // window, including early exits through errors or restarts.
        let bytes = drained.iter().fold(
            drained.capacity().saturating_mul(size_of::<String>()),
            |bytes, text| bytes.saturating_add(text.capacity()),
        );
        let _batch = heap.reserve_diagnostic(bytes)?;
        for text in &drained {
            // Mathlib's newline is print-side only.
            signal_warning_with_call(
                heap,
                interner,
                text.trim_end_matches('\n'),
                caller_env,
                call,
            )?;
        }
        heap.eval.visible = visible;
    }
    // GNU's FUNTAB print flags (src/main/names.c) distinguish primitives
    // that set visibility themselves from fixed visible/invisible results.
    // Only the former may propagate the last evaluation's visibility. For
    // ordinary builtins it may merely be the visibility of an argument.
    if result.is_ok() {
        heap.eval.visible = match id {
            INTERNAL
            | RETRACEMEM
            | DOT_EXTERNAL2
            | WRITEBIN
            | WRITECHAR
            | RNGKIND
            | EVAL_FN
            | DO_CALL
            | LOCAL_FN
            | BRACE
            | IF
            | SERIALIZE
            | SUPPRESS_WARNINGS
            | USEMETHOD
            | NEXTMETHOD
            | MTEXT
            | SUMMARY_FN
            | STANDARDGENERIC
            | PLOT_FN
            | SYSTEM
            | SYSTEM2
            | OPTIONS_FN
            | WITH_RESTARTS
            | WITH_CALLING_HANDLERS
            | PAR
            | PALETTE_FN
            | HIST
            | BARPLOT
            | BOXPLOT
            | CURVE_FN
            | MATPLOT
            | SVG_FN
            | PNG_FN
            | PDF_FN
            | POSTSCRIPT_FN
            | DEV_OFF
            | PIE_FN
            | STRIPCHART
            | DOTCHART
            | DENSITY_FN
            | GRID_FN
            | RUG_FN
            | CAPTURE_OUTPUT
            | TRYCATCH
            | SWITCH
            | EXEC
            | TAILCALL
            | DOTS_ELT
            | DATA_FN
            | SYS_UMASK => heap.eval.visible,
            ASSIGN
            | SUPERASSIGN
            | PRINT
            | CAT
            | INVISIBLE
            | PrimitiveId::INSPECT
            | WHILE
            | REPEAT
            | FOR
            | PRINT_DEFAULT_INTERNAL
            | WRITELINES
            | ASSIGN_FN
            | SETWD
            | SETERRMESSAGE
            | SYS_SETENV
            | SYS_UNSETENV
            | UNLINK
            | DIR_CREATE
            | SAVE
            | LOAD
            | RM
            | DPUT
            | WARNING
            | MESSAGE_FN
            | CLOSE_FN
            | FLUSH_FN
            | SETCLASS
            | STOPIFNOT
            | ATTACH
            | DETACH
            | LOCK_BINDING
            | UNLOCK_BINDING
            | LOCK_ENVIRONMENT
            | MAKE_ACTIVE_BINDING
            | ON_EXIT
            | LAYOUT
            | LIB_PATHS
            | SINK
            | SOURCE
            | SYS_SOURCE
            | SUPPRESS_MESSAGES
            | SAVE_RDS
            | PLOT_NEW
            | PLOT_WINDOW
            | LINES_FN
            | RECT_FN
            | RASTER_IMAGE
            | POINTS_FN
            | TEXT_FN
            | AXIS_FN
            | BOX_FN
            | TITLE_FN
            | SEGMENTS_FN
            | ABLINE_FN
            | POLYGON_FN
            | ARROWS_FN
            | STEM
            | SET_SEED
            | LIBRARY
            | REQUIRE
            | RPORT_ATTACHNAMESPACE
            | DECLARE
            | PRIMTRACE
            | PRIMUNTRACE
            | BROWSER_FN
            | PRINT_DEFERRED_WARNINGS
            | GCTORTURE
            | SYS_CHMOD => false,
            _ => true,
        };
    }
    result
}

fn transpose_with_dimnames(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let Some((first_expr, rest, first_tag)) = pairlist_parts(heap, args) else {
        return transpose_primitive(heap, interner, args, caller_env);
    };
    let evaluated = eval(heap, interner, first_expr, caller_env)?;
    let x = force_if_promise(heap, interner, evaluated)?;
    let forced_first = heap.alloc(RObject::Promise {
        expr: first_expr,
        env: caller_env,
        value: x,
    });
    let wrapped_args = heap.alloc(RObject::Pairlist {
        car: forced_first,
        cdr: rest,
        tag: first_tag,
    });
    let result = transpose_primitive(heap, interner, wrapped_args, caller_env)?;
    // GNU do_transpose preserves all non-shape attributes, including
    // the tokens and text columns used by utils::getParseData.
    if result != x {
        arithmetic::copy_most_attribs(heap, interner, x, result);
    }
    if get_attrib(heap, interner, result, "dimnames").is_some() {
        return Ok(result);
    }
    if let Some(dn) = get_attrib(heap, interner, x, "dimnames")
        && let Some(RObject::List(parts)) = heap.object(dn).cloned()
        && parts.len() == 2
        && (parts[0] != ValueId::NIL || parts[1] != ValueId::NIL)
    {
        let mut swapped = heap.alloc(RObject::List(vec![parts[1], parts[0]]));
        if let Some(dn_names) = get_attrib(heap, interner, dn, "names")
            && let Some(RObject::String(vals)) = heap.object(dn_names).cloned()
            && vals.len() == 2
        {
            let rev_names = heap.alloc(RObject::String(vec![vals[1], vals[0]]));
            swapped = copy_with_attrib(heap, interner, swapped, "names", rev_names)
                .map_err(RSignal::from)?;
        }
        return copy_with_attrib(heap, interner, result, "dimnames", swapped)
            .map_err(RSignal::from);
    }
    if get_attrib(heap, interner, x, "dim").is_none()
        && let Some(nm) = get_attrib(heap, interner, x, "names")
        && let Some(dim_id) = get_attrib(heap, interner, result, "dim")
        && let Some(RObject::Integer(dims)) = heap.object(dim_id)
        && dims.len() == 2
    {
        let dn = heap.alloc(RObject::List(vec![ValueId::NIL, nm]));
        return copy_with_attrib(heap, interner, result, "dimnames", dn).map_err(RSignal::from);
    }
    Ok(result)
}

/// Validate the positional inputs in graphics/src/plot3d.c:C_contour
/// before the device consumes them. Evaluation of all arguments precedes
/// coercion, including arguments that occur after an invalid level.
fn contour_external_graphics(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    rest: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    roots.protect(rest);
    roots.protect(caller_env);
    let args =
        r_core::prim::eval_args_up_to_rooted(heap, interner, rest, caller_env, usize::MAX, &roots)?;
    if args.len() < 12 {
        return Err(EvalError::Condition("too few arguments".into()).into());
    }
    contour_grid(heap, interner, &args, caller_env, true)
}

fn contour_grid(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: &[ValueId],
    caller_env: ValueId,
    draw: bool,
) -> EvalResult {
    let mut numbers = |value| -> Result<Vec<f64>, RSignal> {
        if value == ValueId::NIL {
            return Ok(Vec::new());
        }
        let real = coercion::coerce_double(heap, interner, value, Some(caller_env))?;
        Ok(reals_of_value(heap, real)?)
    };
    let x = numbers(args[0])?;
    let y = numbers(args[1])?;
    let z = numbers(args[2])?;
    let levels = numbers(args[3])?;
    if x.len().checked_mul(y.len()) != Some(z.len()) {
        return Err(EvalError::Condition("dimension mismatch".into()).into());
    }
    if draw {
        if !(1..=3).contains(&first_as_integer(heap, args[7])) {
            return Err(EvalError::Condition("invalid 'method' value".into()).into());
        }
        if x.len() < 2 || y.len() < 2 {
            return Err(EvalError::Condition("insufficient 'x' or 'y' values".into()).into());
        }
        let dim = get_attrib(heap, interner, args[2], "dim");
        if !matches!(dim.and_then(|v| heap.object(v)), Some(RObject::Integer(d))
        if d.len() == 2 && d[0] as usize == x.len() && d[1] as usize == y.len())
        {
            return Err(EvalError::Condition("dimension mismatch".into()).into());
        }
        if levels.is_empty() {
            return Err(EvalError::Condition("no 'levels'".into()).into());
        }
        for (axis, values) in [("x", &x), ("y", &y)] {
            let mut previous = f64::NEG_INFINITY;
            for &value in values {
                if !value.is_finite() {
                    return Err(EvalError::Condition(format!("missing '{axis}' values")).into());
                }
                if value < previous {
                    return Err(EvalError::Condition(format!(
                        "increasing '{axis}' values expected"
                    ))
                    .into());
                }
                previous = value;
            }
        }
        for (index, level) in levels.iter().enumerate() {
            if !level.is_finite() {
                let sign = if level.is_sign_negative() { "-" } else { "" };
                let kind = if level.is_nan() { "nan" } else { "inf" };
                return Err(EvalError::Condition(format!(
                    "non-finite level values: levels[{}] = {sign}{kind}",
                    index + 1
                ))
                .into());
            }
        }
    }
    let max_segments = lookup_option(heap, interner, "max.contour.segments")
        .map(|v| first_as_integer(heap, v))
        .filter(|&v| v > 0)
        .unwrap_or(25000) as usize;
    let grid = r_graphics::ContourGrid {
        x,
        y,
        z,
        levels,
        max_segments,
    };
    let atom = match grid.check_range() {
        Ok(atom) => atom,
        Err(message) => {
            conditions::signal_warning(heap, interner, message, caller_env)?;
            return Ok(ValueId::NIL);
        }
    };
    let warn = |heap: &mut Heap, interner: &mut SymbolInterner, message: &str| {
        conditions::signal_warning(heap, interner, message, caller_env)
    };
    if draw {
        grid.draw(heap, interner, atom, args, warn)
    } else {
        grid.lines(heap, interner, atom, warn)
    }
}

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
fn call_delegated_primitive(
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

fn primitive_zero_arg_name(id: PrimitiveId) -> Option<&'static str> {
    match id {
        DOTS_LENGTH => Some("...length"),
        DOTS_NAMES => Some("...names"),
        BASEENV => Some("baseenv"),
        EMPTYENV => Some("emptyenv"),
        GLOBALENV => Some("globalenv"),
        NARGS => Some("nargs"),
        PROC_TIME => Some("proc.time"),
        _ => None,
    }
}

fn primitive_single_arg_formal(id: PrimitiveId) -> Option<&'static str> {
    match id {
        ABS | ACOS | ACOSH | AS_CALL | AS_CHARACTER | AS_COMPLEX | AS_ENVIRONMENT | AS_INTEGER
        | AS_LOGICAL | AS_NUMERIC | AS_RAW | ASIN | ASINH | ATAN | ATANH | ATTRIBUTES | CEILING
        | CLASS | CLASS_ASSIGN | COS | COSH | COSPI | DIGAMMA | DIM | DIMNAMES | DOT_CLASS2
        | ENC2NATIVE | ENC2UTF8 | EXP | EXPM1 | FLOOR | GAMMAFN | IS_ARRAY | IS_FINITE
        | IS_INFINITE | IS_MATRIX | IS_NA | IS_NAN | IS_NUMERIC_FN | IS_S4_TEST | IS_SINGLE
        | IS_SYMBOL | LENGTH | LENGTH_ASSIGN | LGAMMAFN | LOG10 | LOG1P | LOG2 | MISSING_FN
        | NAMES | NZCHAR | OLDCLASS | POS_TO_ENV | SIGN | SIN | SINH | SINPI | SQRT
        | STORAGE_MODE_ASSIGN | TAN | TANH_F | TANPI | TRIGAMMA | TRUNC | UNCFILL_POSIXLT
        | UNCLASS | XTFRM | TRACEMEM | UNTRACEMEM => Some("x"),
        DOTS_ELT => Some("n"),
        CACHE_CLASS => Some("class"),
        GC_TIME => Some("on"),
        SEQ_ALONG => Some("along.with"),
        SEQ_LEN => Some("length.out"),
        STANDARDGENERIC => Some("f"),
        _ => None,
    }
}

/// GNU's `Rf_check1arg` (`util.c`): verify that if the first supplied argument
/// carries a tag, that tag is a prefix of the expected formal name.
fn check_primitive_arg_names(
    heap: &Heap,
    interner: &SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
) -> Result<(), RSignal> {
    if let Some(name) = primitive_zero_arg_name(id) {
        if args != ValueId::NIL {
            let count = raw_args(heap, args).len();
            let noun = if count == 1 { "argument" } else { "arguments" };
            return Err(EvalError::Condition(format!(
                "{count} {noun} passed to '{name}' which requires 0"
            ))
            .into());
        }
        return Ok(());
    }
    if let Some(formal) = primitive_single_arg_formal(id)
        && let Some(RObject::Pairlist { tag, .. }) = heap.object(args)
        && *tag != ValueId::NIL
        && let Some(RObject::Symbol { name, .. }) = heap.object(*tag)
    {
        let supplied = interner.symbol_name(*name);
        if supplied.len() > formal.len() || !formal.starts_with(supplied) {
            return Err(EvalError::Condition(format!(
                "supplied argument name '{supplied}' does not match '{formal}'"
            ))
            .into());
        }
    }
    Ok(())
}

pub fn call_primitive_inner(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // These builtins evaluate all actuals before checking argument names.
    if !matches!(id, AS_RAW | GC_TIME | TRACEMEM | UNTRACEMEM) {
        check_primitive_arg_names(heap, interner, id, args)?;
    }
    if let Some(result) = call_delegated_primitive(heap, interner, id, args, caller_env) {
        return result;
    }
    call_primitive_cold(heap, interner, id, args, caller_env)
}

/// Lowercase hex digest helpers for tools' registered hash routines —
/// the pure-Rust md5/sha256 arrangements exactly as GNU's C streams
/// compute them.
fn md5_hex(bytes: &[u8]) -> String {
    use md5::Digest;
    let mut hasher = md5::Md5::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    let mut hasher = sha2::Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Typed adapter for tools' registered Rmd5/Rsha256 .Call symbols exactly
/// as GNU's arrangement: a raw argument hashes the buffer itself into a
/// single hex string; a character argument hashes each file's bytes,
/// unreadable or missing paths answering NA exactly as the fopen failure
/// lattice arranges.
/// tools' nonASCII registration exactly as text.c arranges — a logical
/// vector marking the elements carrying any byte past the ASCII range,
/// NA answering FALSE.
fn tools_nonascii_native_adapter(
    heap: &mut Heap,
    interner: &SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 1 {
        return Err(EvalError::TypeError("nonASCII expects 1 argument").into());
    }
    let vals = match heap.object(values[0]) {
        Some(RObject::String(vals)) => vals.clone(),
        _ => {
            return Err(EvalError::Condition("invalid input".to_string()).into());
        }
    };
    let out: Vec<i32> = vals
        .iter()
        .map(|id| {
            let bytes = interner.string_bytes(*id);
            if bytes == b"\0NA" {
                return 0;
            }
            bytes.iter().any(|b| *b > 127) as i32
        })
        .collect();
    Ok(heap.alloc(RObject::Logical(out)))
}

fn tools_split_string(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    string: ValueId,
    delimiters: ValueId,
) -> EvalResult {
    let read = |value| match heap.object(value) {
        Some(RObject::String(values)) if values.len() == 1 => Ok(values[0]),
        _ => Err(EvalError::TypeError(
            "first arg must be a single character string",
        )),
    };
    let string = read(string)?;
    let delimiters = read(delimiters)?;
    let bytes = interner.string_bytes(string);
    let delims = interner.string_bytes(delimiters);
    if bytes == b"\0NA" || delims == b"\0NA" {
        let missing = interner.intern_string("\0NA");
        return Ok(heap.alloc(RObject::String(vec![missing])));
    }
    let mut spans = Vec::new();
    let mut start = 0;
    for (index, byte) in bytes.iter().enumerate() {
        if delims.contains(byte) {
            if index > start {
                spans.push((start..index, false));
            }
            spans.push((index..index + 1, true));
            start = index + 1;
        }
    }
    if start < bytes.len() {
        spans.push((start..bytes.len(), false));
    }
    let mark = interner.enc_mark(string);
    let bytes = bytes.to_vec();
    let result = spans
        .into_iter()
        .map(|(span, delimiter)| {
            if delimiter {
                interner.intern_bytes(&bytes[span])
            } else {
                interner.intern_bytes_marked(&bytes[span], mark)
            }
        })
        .collect();
    Ok(heap.alloc(RObject::String(result)))
}

fn tools_hash_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
    sha256: bool,
) -> EvalResult {
    if values.len() != 1 {
        return Err(EvalError::TypeError("hash routines expect 1 argument").into());
    }
    let hash: fn(&[u8]) -> String = if sha256 { sha256_hex } else { md5_hex };
    enum HashInput {
        Buffer(Vec<u8>),
        Files(Vec<r_core::intern::InternedStr>),
        Bad,
    }
    let input = match heap.object(values[0]) {
        Some(RObject::Raw(bytes)) => HashInput::Buffer(bytes.clone()),
        Some(RObject::String(vals)) => HashInput::Files(vals.clone()),
        _ => HashInput::Bad,
    };
    match input {
        HashInput::Buffer(bytes) => {
            let text = interner.intern_string(&hash(&bytes));
            Ok(heap.alloc(RObject::String(vec![text])))
        }
        HashInput::Files(vals) => {
            let na = interner_na_string(heap, interner);
            let mut out = Vec::with_capacity(vals.len());
            for v in vals {
                let path = interner.string_text(v).to_string();
                if path == "\0NA" {
                    out.push(na);
                    continue;
                }
                match r_core::vfile::read_file(heap, &path) {
                    Ok(bytes) => out.push(interner.intern_string(&hash(&bytes))),
                    Err(_) => out.push(na),
                }
            }
            Ok(heap.alloc(RObject::String(out)))
        }
        HashInput::Bad => Err(EvalError::TypeError("argument 'files' must be character").into()),
    }
}

#[inline(never)]
fn package_dependencies_scan_result(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> EvalResult {
    if !matches!(heap.object(value), Some(RObject::String(_))) {
        return Err(EvalError::TypeError("non-character argument").into());
    }
    let mut out = Vec::new();
    if let Some(RObject::String(vals)) = heap.object(value) {
        let vals = vals.clone();
        for v in vals {
            let text = interner.string_text(v).to_string();
            if text == "\0NA" {
                continue;
            }
            for piece in text.split(',') {
                let trimmed = piece.trim();
                // Versions drop exactly as the scan arrangement — everything
                // from the opening parenthesis recedes.
                let name = match trimmed.find('(') {
                    Some(pos) => trimmed[..pos].trim(),
                    None => trimmed,
                };
                if !name.is_empty() && name != "R" {
                    out.push(interner.intern_string(name));
                }
            }
        }
    }
    Ok(heap.alloc(RObject::String(out)))
}

fn call_primitive_cold(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    match id {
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
        // Grouping evaluates once without demanding dense vector storage.
        PAREN => types::metadata_operand(heap, interner, args, caller_env),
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
        NUMERIC | INTEGER_CTOR | LOGICAL_CTOR | RAW_CTOR => {
            vector_constructor(heap, interner, id, args, caller_env)
        }
        VECTOR_FN => vectors::vector_builtin(heap, interner, args, caller_env),
        IDENTITY_FN => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            Ok(operands[0])
        }
        NAMES => names_primitive(heap, interner, args, caller_env),
        NAMES_ASSIGN => names_assign_primitive(heap, interner, args, caller_env),
        DOLLAR => dollar_primitive(heap, interner, args, caller_env),
        LAPPLY => apply_family(heap, interner, args, caller_env),
        UNLIST => unlist_internal_primitive(heap, interner, args, caller_env),
        ISLISTFACTOR => islistfactor_primitive(heap, interner, args, caller_env),
        FILE_CHOOSE => {
            // GNU's headless cancellation exactly — the dialog cannot
            // complete without an interactive session, erroring the
            // user's cancellation surface verbatim.
            let _ = eval_args(heap, interner, args, caller_env, 1)?;
            Err(EvalError::Condition("file choice cancelled".to_string()).into())
        }
        DFLTSTOP => {
            // GNU's do_dfltStop exactly: the carried message signals with
            // the carried call — NULL settling the call-less rendering
            // exactly as errorcall_dflt arranges. The message rides the
            // errbuf byte-exactly, invalid UTF-8 included.
            let operands = eval_args(heap, interner, args, caller_env, 2)?;
            let bytes = match heap.object(operands[0]) {
                Some(RObject::String(vals)) if !vals.is_empty() => heap
                    .io
                    .native_encoding
                    .printf_prefix(interner.string_bytes(vals[0]), 8192)
                    .to_vec(),
                _ => Vec::new(),
            };
            heap.retain_error_message(&bytes)?;
            let carried = operands[1];
            let bare = carried == ValueId::NIL
                || matches!(heap.object(carried), Some(RObject::Nil) | None);
            heap.conditions.error_call = if bare { ValueId::NO_CALL } else { carried };
            if r_core::apply::has_condition_handlers(heap) {
                let condition = r_core::apply::make_condition_bytes(
                    heap,
                    interner,
                    &bytes,
                    if bare { ValueId::NIL } else { carried },
                    &["simpleError", "error", "condition"],
                    None,
                )?;
                r_core::apply::signal_condition(heap, interner, condition, caller_env)?;
                heap.conditions.error_signaled = true;
            }
            Err(match String::from_utf8(bytes) {
                Ok(text) => EvalError::Condition(text),
                Err(error) => EvalError::ByteCondition(error.into_bytes()),
            }
            .into())
        }
        SEQ_LEN => {
            let roots = heap.eval.eval_roots.frame();
            let operands = eval_args_rooted(heap, interner, args, caller_env, 1, &roots)?;
            let coerce_error = || -> RSignal {
                EvalError::Condition(
                    "argument must be coercible to non-negative integer".to_string(),
                )
                .into()
            };
            let length = match heap.object(operands[0]) {
                Some(RObject::Pairlist { .. }) => {
                    attributes::names_target_length(heap, operands[0])?
                }
                Some(RObject::Nil) | None if operands[0] != ValueId::EMPTY_ENV => 0,
                _ => vector_length(heap, operands[0]).unwrap_or(1),
            };
            if length != 1 {
                conditions::signal_warning_with_call(
                    heap,
                    interner,
                    "first element used of 'length.out' argument",
                    caller_env,
                    heap.eval.primitive_call,
                )?;
            }
            // do_seq_len calls asReal, so an ignored tail cannot produce
            // coercion warnings or change the result.
            let scalar = match heap.object(operands[0]) {
                _ if length == 0 => return Err(coerce_error()),
                Some(RObject::String(_) | RObject::Complex(_)) => {
                    let first = roots.protect(subset::extract_element_at(heap, operands[0], 0)?);
                    coercion::coerce_double(heap, interner, first, Some(caller_env))?
                }
                Some(RObject::Raw(_)) => {
                    let call = r_core::apply::condition_call(heap, interner);
                    r_core::eval::set_error_call(
                        heap,
                        interner,
                        if call == ValueId::NIL {
                            ValueId::NO_CALL
                        } else {
                            call
                        },
                    );
                    return Err(
                        EvalError::TypeError("unimplemented type 'raw' in 'asReal'\n").into(),
                    );
                }
                _ => operands[0],
            };
            let n = first_real(heap, scalar).map_err(|_| coerce_error())?;
            if !n.is_finite() || n < 0.0 || n > i32::MAX as f64 {
                return Err(coerce_error());
            }
            let last = n as i32;
            let sequence = r_core::altrep::CompactSeq::new(last.max(0) as usize, 1, 1)
                .expect("sequence fits in the integer range");
            heap.alloc_integer_sequence(sequence).map_err(RSignal::from)
        }
        SEQ => seq_primitive_attributed(heap, interner, args, caller_env),
        REP => rep_dispatch(heap, interner, args, caller_env),
        MEAN | VAR | SD | MEDIAN => stat_primitive(heap, interner, id, args, caller_env),
        IS_NA => {
            // GNU's DispatchOrEval internal-generic lattice exactly —
            // the class probe shares one promise cache with the primitive
            // fallback, so a side-effecting argument evaluates exactly once.
            let probe = dispatch_or_eval_probe(heap, interner, "is.na", args, caller_env)?;
            if let Some(dispatched) = probe.dispatched {
                return Ok(dispatched);
            }
            let operands = eval_args(heap, interner, probe.promised_args, caller_env, 1)?;
            let result = is_na_primitive(heap, interner, operands[0], caller_env)?;
            // GNU's attribute propagation exactly — names and dimensions
            // ride the logical result untouched, class never crossing.
            let mut result = result;
            for attr_name in ["dim", "dimnames", "names"] {
                if let Some(av) = get_attrib(heap, interner, operands[0], attr_name) {
                    result = copy_with_attrib(heap, interner, result, attr_name, av)
                        .map_err(RSignal::from)?;
                }
            }
            Ok(result)
        }
        SORT => sort_internal_primitive(heap, interner, args, caller_env),
        REV => ordering_primitive(heap, interner, id, args, caller_env),
        UNIQUE => unique_primitive(heap, interner, args, caller_env),
        WHICH => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            which_primitive(heap, interner, operands[0])
        }
        ANY | ALL => arithmetic::any_builtin(heap, interner, id, args, caller_env),
        IFELSE => ifelse_primitive(heap, interner, args, caller_env),
        STOP => conditions::stop_builtin(heap, interner, args, caller_env, false),
        IN => {
            let operands = eval_args(heap, interner, args, caller_env, 2)?;
            membership_primitive(heap, interner, operands[0], operands[1])
        }
        MATCH => match_primitive(heap, interner, args, caller_env),
        NEW_ENV => environment::new_env_builtin(heap, interner, args, caller_env),
        EXISTS => environment::lookup_variable(
            heap,
            interner,
            args,
            caller_env,
            environment::Lookup::Exists,
        ),
        LS => environment::ls_builtin(heap, interner, args, caller_env),
        DOLLAR_ASSIGN => dollar_assign_primitive(heap, interner, args, caller_env),
        CAT => cat_internal_primitive(heap, interner, args, caller_env),
        INVISIBLE => {
            // GNU's default exactly: the bare invisible() call hides NULL —
            // the argument is optional with NULL as its value.
            let first = raw_args(heap, args).first().copied();
            let operand = match first {
                Some(car) => {
                    let evaluated = eval(heap, interner, car, caller_env)?;
                    force_if_promise(heap, interner, evaluated)?
                }
                None => ValueId::NIL,
            };
            // Visibility metadata is a print-system concern outside the slice;
            // the value passes through exactly as GNU's return shape.
            Ok(operand)
        }
        TRYCATCH => trycatch_primitive(heap, interner, args, caller_env),
        TYPEOF => types::typeof_builtin(heap, interner, args, caller_env),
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
        SUPPRESS_WARNINGS => {
            conditions::suppress_warnings_builtin(heap, interner, args, caller_env)
        }
        AS_LOGICAL => {
            // do_asatomic is internally generic: DispatchOrEval probes
            // as.logical.<class> before the primitive coercion, sharing the
            // first promise so methodless coercions still evaluate exactly
            // once. User methods return verbatim; only the primitive
            // fallback strips attributes through ascommon/CLEAR_ATTRIB.
            let probe = dispatch_or_eval_probe(heap, interner, "as.logical", args, caller_env)?;
            if let Some(dispatched) = probe.dispatched {
                return Ok(dispatched);
            }
            let operands = eval_args(heap, interner, probe.promised_args, caller_env, 1)?;
            if let Some(dispatched) = s4::dispatch_primitive(
                heap,
                interner,
                AS_LOGICAL,
                operands[0],
                probe.promised_args,
                caller_env,
            )? {
                return Ok(dispatched);
            }
            if let Some(result) = coercion::same_atomic(heap, operands[0], "logical") {
                return result;
            }
            coerce_logical(heap, interner, operands[0])
        }
        ATTR => attr_primitive(heap, interner, args, caller_env),
        ATTR_ASSIGN => attr_assign_primitive(heap, interner, args, caller_env),
        ATTRIBUTES => attributes_primitive(heap, interner, args, caller_env),
        ATTRIBUTES_ASSIGN => attributes_assign_primitive(heap, interner, args, caller_env),
        IS_NULL => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let is = operands[0] == ValueId::NIL
                || matches!(heap.object(operands[0]), Some(RObject::Nil));
            Ok(heap.alloc(RObject::Logical(vec![if is { 1 } else { 0 }])))
        }
        LENGTH_ASSIGN => length_assign_primitive(heap, interner, args, caller_env),
        FILE_PATH => file_path_primitive(heap, interner, args, caller_env),
        DATA_FRAME => data_frame_primitive(heap, interner, args, caller_env),
        AGGREGATE => aggregate_primitive(heap, interner, args, caller_env),
        FACTOR => factor_primitive(heap, interner, args, caller_env),
        LEVELS => attrib_getter(heap, interner, args, caller_env, "levels"),
        LEVELS_ASSIGN => levels_assign_primitive(heap, interner, args, caller_env),
        UNCLASS => {
            let (count, first) = types::diagnostic_arguments(heap, interner, args, caller_env)?;
            let (1, Some(value)) = (count, first) else {
                return Err(EvalError::Condition(format!(
                    "{count} arguments passed to 'unclass' which requires 1"
                ))
                .into());
            };
            if get_attrib(heap, interner, value, "class").is_none() {
                return Ok(value);
            }
            match heap.object(value) {
                Some(RObject::Environment { .. }) => {
                    Err(EvalError::TypeError("cannot unclass an environment").into())
                }
                Some(RObject::External(_)) => {
                    Err(EvalError::TypeError("cannot unclass an external pointer").into())
                }
                _ => copy_with_attrib(heap, interner, value, "class", ValueId::NIL)
                    .map_err(RSignal::from),
            }
        }
        SPRINTF => sprintf_primitive(heap, interner, args, caller_env),
        SYS_SETENV => system::sys_setenv_builtin(heap, interner, args, caller_env),
        SYS_GETENV => system::sys_getenv_builtin(heap, interner, args, caller_env),
        SYS_UNSETENV => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let names = string_vec(heap, interner, operands[0]);
            let count = names.len();
            for name in names {
                heap.io.env_vars.insert(name, None);
            }
            // GNU's vector lattice exactly — one result per variable
            // exactly as the arrangement arranges.
            Ok(heap.alloc(RObject::Logical(vec![1; count.max(1)])))
        }
        UNLINK => system::unlink_builtin(heap, interner, args, caller_env),
        DIR_CREATE => system::dir_create_builtin(heap, interner, args, caller_env),
        LIST_DIRS => system::list_dirs_builtin(heap, interner, args, caller_env),
        BASENAME | DIRNAME => system::path_component(heap, interner, args, caller_env, id),
        INTERNAL => {
            // GNU's .Internal evaluates its single argument as a direct
            // internal call — in the new world the inner call evaluates
            // exactly as written, the internal table being the primitives.
            // Unknown inner function heads raise GNU's exact no-internal-
            // function error rather than the unbound-variable fallback.
            let raw = raw_args(heap, args);
            match raw.first() {
                Some(expr) => {
                    if let Some(RObject::Language { car, cdr, .. }) = heap.object(*expr) {
                        let inner_args = *cdr;
                        if let Some(RObject::Symbol { name, .. }) = heap.object(*car) {
                            let head = interner.symbol_name(*name).to_string();
                            match registry::direct_internal(&head) {
                                Some(DirectInternal::Quit) => {
                                    return system::quit_builtin(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::SetFileTime) => {
                                    return system::set_file_time(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::CommandArgs) => {
                                    eval_args(heap, interner, inner_args, caller_env, 0)?;
                                    heap.check_allocation(
                                        heap.io.command_args.len(),
                                        size_of::<r_core::intern::InternedStr>(),
                                    )?;
                                    let strings = heap
                                        .io
                                        .command_args
                                        .iter()
                                        .map(|arg| interner.intern_string(arg))
                                        .collect();
                                    return Ok(heap.alloc(RObject::String(strings)));
                                }
                                Some(DirectInternal::GetLoadedDlls) => {
                                    return crate::packages::lookup::loaded(heap, interner);
                                }
                                Some(DirectInternal::GetSymbolInfo) => {
                                    let ops = eval_args(heap, interner, inner_args, caller_env, 3)?;
                                    let name = string_operand(heap, interner, ops[0])
                                        .ok_or(EvalError::TypeError("invalid symbol name"))?;
                                    let registered = logical_scalar(heap, ops[2]);
                                    return crate::packages::lookup::symbol(
                                        heap, interner, &name, ops[1], registered,
                                    );
                                }
                                Some(DirectInternal::GetRegisteredRoutines) => {
                                    let ops = eval_args(heap, interner, inner_args, caller_env, 1)?;
                                    return crate::packages::lookup::routines(
                                        heap, interner, ops[0],
                                    );
                                }
                                Some(DirectInternal::Recall) => {
                                    return evaluation::recall_builtin(heap, interner, caller_env);
                                }
                                Some(DirectInternal::Bind) => {
                                    let op = if head == "cbind" { CBIND } else { RBIND };
                                    return dataframe::bind_internal(
                                        heap, interner, op, *expr, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::AsCharacterFactor) => {
                                    return coercion::as_character_factor_internal(
                                        heap, interner, *expr, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::ReadDcf) => {
                                    return read_dcf_primitive(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::GetNamespaceValue) => {
                                    let v = eval_args(heap, interner, inner_args, caller_env, 3)?;
                                    let package = string_operand(heap, interner, v[0])
                                        .or_else(|| {
                                            heap.packages.package_registry.iter().find_map(
                                                |(name, env)| (*env == v[0]).then(|| name.clone()),
                                            )
                                        })
                                        .ok_or(EvalError::TypeError("bad namespace name"))?;
                                    let name = string_operand(heap, interner, v[1])
                                        .ok_or(EvalError::TypeError("bad variable name"))?;
                                    let public = gnu_boolean_scalar(heap, interner, v[2])?;
                                    return packages::namespace_member(
                                        heap, interner, package, name, !public,
                                    );
                                }
                                Some(DirectInternal::SetS4Object) => {
                                    return s4::set_s4_object(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::Stop) => {
                                    return conditions::stop_builtin(
                                        heap, interner, inner_args, caller_env, true,
                                    );
                                }
                                Some(DirectInternal::SignalCondition) => {
                                    let values =
                                        eval_args(heap, interner, inner_args, caller_env, 3)?;
                                    r_core::apply::signal_condition(
                                        heap, interner, values[0], caller_env,
                                    )?;
                                    heap.eval.visible = true;
                                    return Ok(ValueId::NIL);
                                }
                                Some(DirectInternal::AddCondHands) => {
                                    return conditions::add_calling_handlers(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::RportGlobalHandlers) => {
                                    let list =
                                        eval_args(heap, interner, inner_args, caller_env, 1)?[0];
                                    return conditions::global_handlers(
                                        heap, interner, list, caller_env,
                                    );
                                }
                                Some(DirectInternal::ObjectInfo) => {
                                    return evaluation::identity_builtin(
                                        heap, interner, inner_args, caller_env, &head,
                                    );
                                }
                                Some(DirectInternal::SysCalls) => {
                                    return Ok(evaluation::sys_stack(heap, caller_env, false));
                                }
                                Some(DirectInternal::SysFrames) => {
                                    return Ok(evaluation::sys_stack(heap, caller_env, true));
                                }
                                Some(DirectInternal::SysParents) => {
                                    return Ok(evaluation::sys_parents(heap, caller_env));
                                }
                                Some(DirectInternal::SysSleep) => {
                                    return system::sys_sleep_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::SysGlob) => {
                                    return system::sys_glob_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::Readline) => {
                                    return system::readline_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::Isatty) => {
                                    return connections::isatty_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::IsIncomplete) => {
                                    return connections::is_incomplete_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::Truncate) => {
                                    return connections::truncate_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::ReadRenviron) => {
                                    return system::read_renviron_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::ImportIntoEnv) => {
                                    return environment::import_into_env_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::LaVersion) => {
                                    let s = interner.intern_string("3.12.0");
                                    return Ok(heap.alloc(RObject::String(vec![s])));
                                }
                                Some(DirectInternal::CompilerVersion) => {
                                    let s = interner.intern_string("rustc (pure Rust)");
                                    return Ok(heap.alloc(RObject::String(vec![s])));
                                }
                                Some(DirectInternal::SetTimeLimit) => {
                                    return system::set_time_limit_internal(
                                        heap, interner, inner_args, caller_env, 3,
                                    );
                                }
                                Some(DirectInternal::SetSessionTimeLimit) => {
                                    return system::set_time_limit_internal(
                                        heap, interner, inner_args, caller_env, 2,
                                    );
                                }
                                Some(DirectInternal::MemMaxNSize) => {
                                    return system::mem_max_size_internal(
                                        heap, interner, inner_args, caller_env, true,
                                    );
                                }
                                Some(DirectInternal::MemMaxVSize) => {
                                    return system::mem_max_size_internal(
                                        heap, interner, inner_args, caller_env, false,
                                    );
                                }
                                Some(DirectInternal::IcuGetCollate) => {
                                    let _ = eval_args(heap, interner, inner_args, caller_env, 1)?;
                                    let s = interner.intern_string("ICU not in use");
                                    return Ok(heap.alloc(RObject::String(vec![s])));
                                }
                                Some(DirectInternal::IcuSetCollate) => {
                                    heap.eval.visible = false;
                                    return Ok(ValueId::NIL);
                                }
                                Some(
                                    DirectInternal::BrowserText
                                    | DirectInternal::BrowserCondition
                                    | DirectInternal::BrowserSetDebug,
                                ) => {
                                    let _ = eval_args(heap, interner, inner_args, caller_env, 1)?;
                                    return Err(EvalError::Condition(
                                        "no browser context to query".to_string(),
                                    )
                                    .into());
                                }
                                Some(DirectInternal::DebugOnOff) => {
                                    return system::debug_on_off_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::CurlVersion) => {
                                    let s = interner.intern_string("");
                                    return Ok(heap.alloc(RObject::String(vec![s])));
                                }
                                Some(DirectInternal::Unz) => {
                                    return connections::unz_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::RportDetectCores) => {
                                    return system::detect_cores_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::RportNextRngStream) => {
                                    return system::next_rng_stream_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::GetBindingType) => {
                                    return evaluation::get_binding_type_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::DelayedBindingExpression) => {
                                    return evaluation::delayed_binding_expr_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::DelayedBindingEnvironment) => {
                                    return evaluation::delayed_binding_env_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::ForcedBindingExpression) => {
                                    return evaluation::forced_binding_expr_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::GetDotType) => {
                                    return evaluation::get_dot_type_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::DotDelayedExpression) => {
                                    return evaluation::dot_delayed_expr_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::DotDelayedEnvironment) => {
                                    return evaluation::dot_delayed_env_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::DotForcedExpression) => {
                                    return evaluation::dot_forced_expr_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::DotsExist) => {
                                    return evaluation::dots_exist_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::DotsLength) => {
                                    return evaluation::dots_length_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::DotsNames) => {
                                    return evaluation::dots_names_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::DotsElt) => {
                                    return evaluation::dots_elt_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::ObjSxp) => {
                                    let obj = heap.alloc(RObject::S4Object);
                                    return Ok(obj);
                                }
                                Some(DirectInternal::Open) => {
                                    return connections::open_connection_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::PushBack) => {
                                    return connections::push_back_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::ClearPushBack) => {
                                    return connections::clear_push_back_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::TextConnection) => {
                                    return connections::text_connection(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::TextConnectionValue) => {
                                    let con =
                                        eval_args(heap, interner, inner_args, caller_env, 1)?[0];
                                    return Ok(connections::text_connection_value(
                                        heap, interner, con, false,
                                    )?);
                                }
                                Some(DirectInternal::CopyDfAttr) => {
                                    return dataframe::copy_df_attr(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::ShortRowNames) => {
                                    let v = eval_args(heap, interner, inner_args, caller_env, 2)?;
                                    let rn = get_attrib(heap, interner, v[0], "row.names")
                                        .unwrap_or(ValueId::NIL);
                                    let kind = coercion::first_as_integer(heap, v[1]);
                                    if kind == 0 {
                                        return Ok(rn);
                                    }
                                    if kind != 1 && kind != 2 {
                                        return Err(EvalError::TypeError(
                                            "invalid 'type' argument",
                                        )
                                        .into());
                                    }
                                    let n = match heap.object(rn) {
                                        Some(RObject::Integer(v))
                                            if v.len() == 2 && v[0] == i32::MIN =>
                                        {
                                            v[1]
                                        }
                                        _ => vector_length(heap, rn).unwrap_or(0) as i32,
                                    };
                                    return Ok(heap.alloc(RObject::Integer(vec![if kind == 2 {
                                        n.saturating_abs()
                                    } else {
                                        n
                                    }])));
                                }
                                Some(DirectInternal::Prmatrix) => {
                                    return printing::prmatrix(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::RportMethodsDispatch) => {
                                    let value =
                                        eval_args(heap, interner, inner_args, caller_env, 1)?[0];
                                    let prior = !heap.eval.methods_dispatch_disabled;
                                    if value != ValueId::NIL {
                                        heap.eval.methods_dispatch_disabled =
                                            !gnu_boolean_scalar(heap, interner, value)?;
                                    }
                                    return Ok(heap.alloc(RObject::Logical(vec![i32::from(prior)])));
                                }
                                Some(DirectInternal::AsFunctionDefault) => {
                                    return evaluation::as_function_default(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::BitConversion) => {
                                    return bits::convert(
                                        heap, interner, &head, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::RportGlibcTime) => {
                                    return Ok(heap.alloc(RObject::Logical(vec![i32::from(
                                        cfg!(all(target_os = "linux", target_env = "gnu")),
                                    )])));
                                }
                                Some(DirectInternal::RportTimezoneName) => {
                                    let name = system::system_timezone_name(heap);
                                    let name =
                                        interner.intern_string(name.as_deref().unwrap_or("\0NA"));
                                    return Ok(heap.alloc(RObject::String(vec![name])));
                                }
                                Some(DirectInternal::RportCanUnloadNamespace) => {
                                    let ns =
                                        eval_args(heap, interner, inner_args, caller_env, 1)?[0];
                                    let supported =
                                        heap.packages.namespace_runtime.values().any(|runtime| {
                                            runtime.rebuild_on_unload
                                                && runtime.namespace_env == Some(ns)
                                        });
                                    return Ok(
                                        heap.alloc(RObject::Logical(vec![i32::from(supported)]))
                                    );
                                }
                                Some(DirectInternal::UnregisterNamespace) => {
                                    return packages::unregister_namespace(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::GetRegisteredNamespace) => {
                                    let value =
                                        eval_args(heap, interner, inner_args, caller_env, 1)?[0];
                                    let name = match heap.object(value) {
                                        Some(RObject::Symbol { name, .. }) => {
                                            interner.symbol_name(*name).to_owned()
                                        }
                                        _ => string_operand(heap, interner, value)
                                            .ok_or(EvalError::TypeError("bad namespace name"))?,
                                    };
                                    return Ok(heap
                                        .packages
                                        .package_registry
                                        .get(&name)
                                        .copied()
                                        .unwrap_or(ValueId::NIL));
                                }
                                Some(DirectInternal::Get0) => {
                                    return environment::lookup_variable(
                                        heap,
                                        interner,
                                        inner_args,
                                        caller_env,
                                        environment::Lookup::Get0,
                                    );
                                }
                                Some(DirectInternal::IsNamespaceEnv) => {
                                    let ns =
                                        eval_args(heap, interner, inner_args, caller_env, 1)?[0];
                                    let result = packages::is_namespace(heap, interner, ns)?;
                                    return Ok(
                                        heap.alloc(RObject::Logical(vec![i32::from(result)]))
                                    );
                                }
                                Some(DirectInternal::Topenv) => {
                                    return packages::topenv(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::RportNamespaceExportsEnv) => {
                                    return packages::namespace_exports_env(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::BodyCode) => {
                                    return bytecode::body_code_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::Disassemble) => {
                                    return bytecode::disassemble_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::CompilerLoad) => {
                                    return serialization::compiler_load(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::CompilerSave) => {
                                    return serialization::compiler_save(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::BcVersion) => {
                                    eval_args(heap, interner, inner_args, caller_env, 0)?;
                                    return Ok(heap.alloc(RObject::Integer(vec![
                                        r_core::gnuser::GNU_BC_VERSION,
                                    ])));
                                }
                                Some(DirectInternal::Compiler) => {
                                    let roots = heap.eval.eval_roots.frame();
                                    let count = match head.as_str() {
                                        "rportCompileExpression" => 4,
                                        "rportCompileFunction" => 2,
                                        _ => 1,
                                    };
                                    let ops = eval_args_rooted(
                                        heap, interner, inner_args, caller_env, count, &roots,
                                    )?;
                                    if head == "rportCompileExpression" {
                                        let optimize = first_as_integer(heap, ops[1]);
                                        return Ok(r_core::eval::jit::compile_with_srcref(
                                            heap,
                                            interner,
                                            ops[0],
                                            ops[2],
                                            ValueId::NIL,
                                            optimize,
                                            ops[3],
                                        )?
                                        .unwrap_or(ops[0]));
                                    }
                                    if head == "compilePKGS" {
                                        let enabled = first_as_logical(heap, ops[0])
                                            .unwrap_or(r_core::object::NA_INTEGER);
                                        let old =
                                            r_core::eval::jit::set_compile_packages(heap, enabled);
                                        return Ok(heap.alloc(RObject::Logical(vec![old])));
                                    }
                                    if head == "rportCompileFunction" {
                                        let optimize = first_as_integer(heap, ops[1]);
                                        return r_core::eval::jit::compile_function_with_options(
                                            heap, interner, ops[0], optimize,
                                        );
                                    }
                                    let level = match heap.object(ops[0]) {
                                        Some(RObject::Integer(v)) => {
                                            v.first().copied().unwrap_or(-1)
                                        }
                                        _ => {
                                            return Err(EvalError::TypeError(
                                                "integer JIT level expected",
                                            )
                                            .into());
                                        }
                                    };
                                    let old = r_core::eval::jit::set_level(heap, level);
                                    return Ok(heap.alloc(RObject::Integer(vec![old])));
                                }
                                Some(DirectInternal::AllNames) => {
                                    return allnames::internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::Strtrim) => {
                                    return strtrim::internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::RportEncodeStringFields) => {
                                    return printing::encode_string_fields(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::RportGrid) => {
                                    return r_graphics::grid_device(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::Lapack) => {
                                    return cholesky::internal(
                                        heap, interner, &head, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::LaDgecon) => {
                                    return la_dgecon_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::LaZgecon) => {
                                    return la_zgecon_internal(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::LaDtrcon) => {
                                    return la_dtrcon_internal(
                                        heap, interner, inner_args, caller_env, false,
                                    );
                                }
                                Some(DirectInternal::LaDtrcon3) => {
                                    return la_dtrcon_internal(
                                        heap, interner, inner_args, caller_env, true,
                                    );
                                }
                                Some(DirectInternal::LaZtrcon) => {
                                    return la_ztrcon_internal(
                                        heap, interner, inner_args, caller_env, false,
                                    );
                                }
                                Some(DirectInternal::LaZtrcon3) => {
                                    return la_ztrcon_internal(
                                        heap, interner, inner_args, caller_env, true,
                                    );
                                }
                                Some(DirectInternal::Isdebugged) => {
                                    let ops = eval_args(heap, interner, inner_args, caller_env, 1)?;
                                    let marked = heap.eval.debugged.contains(&ops[0]);
                                    return Ok(heap.alloc(RObject::Logical(vec![marked as i32])));
                                }
                                Some(DirectInternal::EnvProfile) => {
                                    let ops = eval_args(heap, interner, inner_args, caller_env, 1)?;
                                    let target = ops.first().copied().unwrap_or(ValueId::NIL);
                                    let profile = match heap.object(target) {
                                        Some(RObject::Environment {
                                            frame: r_core::object::EnvFrame::Hash(hash),
                                            ..
                                        }) => Some(hash.gnu_profile(interner)),
                                        Some(RObject::Environment { .. }) => None,
                                        _ => {
                                            return Err(EvalError::TypeError(
                                                "argument is not an environment",
                                            )
                                            .into());
                                        }
                                    };
                                    let Some((size, nchains, counts)) = profile else {
                                        return Ok(ValueId::NIL);
                                    };
                                    let roots = heap.eval.eval_roots.frame();
                                    let size_val =
                                        roots.protect(heap.alloc(RObject::Integer(vec![size])));
                                    let nchains_val =
                                        roots.protect(heap.alloc(RObject::Integer(vec![nchains])));
                                    let counts_val =
                                        roots.protect(heap.alloc(RObject::Integer(counts)));
                                    return named_list(
                                        heap,
                                        interner,
                                        vec![
                                            ("size", size_val),
                                            ("nchains", nchains_val),
                                            ("counts", counts_val),
                                        ],
                                    );
                                }
                                Some(DirectInternal::IsPrimitive) => {
                                    return call_primitive(
                                        heap,
                                        interner,
                                        IS_PRIMITIVE,
                                        inner_args,
                                        caller_env,
                                    );
                                }
                                Some(DirectInternal::IsVector) => {
                                    return call_primitive(
                                        heap, interner, IS_VECTOR, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::IsUnsorted) => {
                                    return call_primitive(
                                        heap,
                                        interner,
                                        IS_UNSORTED,
                                        inner_args,
                                        caller_env,
                                    );
                                }
                                Some(DirectInternal::IsLoaded) => {
                                    return call_primitive(
                                        heap, interner, IS_LOADED, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::DebugMode) => {
                                    let ops = eval_args(heap, interner, inner_args, caller_env, 1)?;
                                    if head == "undebug" {
                                        heap.eval.debugged.remove(&ops[0]);
                                    } else {
                                        heap.eval.debugged.insert(ops[0]);
                                    }
                                    heap.eval.visible = false;
                                    return Ok(ValueId::NIL);
                                }
                                Some(DirectInternal::SerializeInfoFromConn) => {
                                    return serialization::info_from_connection(
                                        heap, interner, inner_args, caller_env,
                                    );
                                }
                                Some(DirectInternal::DelayedAssign) => {
                                    // delayedAssign(name, expr, eval.env,
                                    // assign.env): the binding enters the
                                    // target frame as a promise — forcing
                                    // deferred exactly as GNU's lazy seed.
                                    let raw_inner = raw_args(heap, inner_args);
                                    if raw_inner.len() < 4 {
                                        return Err(
                                            EvalError::TypeError("delayedAssign arity").into()
                                        );
                                    }
                                    let name_v = eval(heap, interner, raw_inner[0], caller_env)?;
                                    let name_v = force_if_promise(heap, interner, name_v)?;
                                    let name =
                                        string_operand(heap, interner, name_v).unwrap_or_default();
                                    let expr_v = eval(heap, interner, raw_inner[1], caller_env)?;
                                    let eval_env_v =
                                        eval(heap, interner, raw_inner[2], caller_env)?;
                                    let eval_env_v = force_if_promise(heap, interner, eval_env_v)?;
                                    let assign_env_v =
                                        eval(heap, interner, raw_inner[3], caller_env)?;
                                    let assign_env_v =
                                        force_if_promise(heap, interner, assign_env_v)?;
                                    let promise = heap.alloc(RObject::Promise {
                                        expr: expr_v,
                                        env: eval_env_v,
                                        value: ValueId::UNBOUND,
                                    });
                                    let sym = interner.intern_symbol(&name);
                                    r_core::env::define(heap, assign_env_v, sym, promise).map_err(
                                        |_| {
                                            RSignal::Error(EvalError::UnsupportedForm(
                                                "delayedAssign define",
                                            ))
                                        },
                                    )?;
                                    heap.eval.visible = false;
                                    return Ok(ValueId::NIL);
                                }
                                Some(DirectInternal::FileShow) => {
                                    // file.show(files, header, title,
                                    // delete.file, pager): contents stream
                                    // with a trailing blank line, deletion
                                    // when the fourth argument holds exactly
                                    // as GNU, NULL invisibly; empty names
                                    // raise the invalid-specification error.
                                    let raw_inner = raw_args(heap, inner_args);
                                    let mut ops: Vec<ValueId> = Vec::new();
                                    for expr in &raw_inner {
                                        let v = eval(heap, interner, *expr, caller_env)?;
                                        ops.push(force_if_promise(heap, interner, v)?);
                                    }
                                    let files = string_vec(heap, interner, ops[0]);
                                    if files.is_empty() {
                                        return Err(EvalError::Condition(
                                            "invalid filename specification".to_string(),
                                        )
                                        .into());
                                    }
                                    let delete = ops.get(3).map(|v| matches!(heap.object(*v), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(0) == 1)).unwrap_or(false);
                                    for path in &files {
                                        if let Ok(bytes) = r_core::vfile::read_file(heap, path) {
                                            let content =
                                                String::from_utf8_lossy(&bytes).to_string();
                                            heap.emit(&content);
                                            if !content.ends_with('\n') {
                                                heap.emit("\n");
                                            }
                                            heap.emit("\n");
                                        }
                                        if delete {
                                            let _ = r_core::vfile::remove_file(heap, path);
                                        }
                                    }
                                    heap.eval.visible = false;
                                    return Ok(ValueId::NIL);
                                }
                                Some(DirectInternal::Sample) => {
                                    return sampling::sample(
                                        heap,
                                        interner,
                                        inner_args,
                                        caller_env,
                                        head == "sample2",
                                    );
                                }
                                Some(DirectInternal::Warning) => {
                                    // GNU's internal contract exactly:
                                    // warning(call., immediate., noBreaks.,
                                    // message...) — the logical flag triple
                                    // leads and never enters the message,
                                    // and the call returns the message
                                    // string rather than NULL.
                                    let raw_inner = raw_args(heap, inner_args);
                                    let mut message = String::new();
                                    for expr in raw_inner.iter().skip(3) {
                                        let evaluated = eval(heap, interner, *expr, caller_env)?;
                                        let v = force_if_promise(heap, interner, evaluated)?;
                                        for piece in string_vec(heap, interner, v) {
                                            if piece != "\0NA" {
                                                message.push_str(&piece);
                                            }
                                        }
                                    }
                                    signal_warning(heap, interner, &message, caller_env)?;
                                    heap.eval.visible = false;
                                    let text = interner.intern_string(&message);
                                    return Ok(heap.alloc(RObject::String(vec![text])));
                                }
                                Some(DirectInternal::DfltWarn) => {
                                    // The default warning handler — buffer
                                    // the message exactly as warning() does.
                                    let ops = eval_args(heap, interner, inner_args, caller_env, 1)?;
                                    let text =
                                        string_operand(heap, interner, ops[0]).unwrap_or_default();
                                    if !heap.conditions.warn_suppressed {
                                        heap.defer_warning((text, None));
                                    }
                                    heap.eval.visible = false;
                                    return Ok(ValueId::NIL);
                                }
                                None => {}
                            }
                            if primitive_id_for_name(&head).is_none()
                                && !matches!(
                                    head.as_str(),
                                    "builtins"
                                        | "eval"
                                        | "substitute"
                                        | "sys.calls"
                                        | "sys.frames"
                                        | "sys.function"
                                        | "sys.parent"
                                        | "browser"
                                        | "traceback"
                                        | "gc"
                                        | "printDeferredWarnings"
                                        | "delayedAssign"
                                        | "radixsort"
                                )
                            {
                                // The unknown-internal error attributes to
                                // the .Internal invocation itself exactly
                                // as the oracle's `in .Internal(head())`
                                // arranges — the primitive frame skip for
                                // internal transparency must not swallow it.
                                if heap.conditions.error_call == ValueId::NIL {
                                    heap.conditions.error_call = heap.eval.primitive_call;
                                }
                                return Err(EvalError::Condition(format!(
                                    "there is no .Internal function '{head}'"
                                ))
                                .into());
                            }
                        }
                    }
                    // GNU resolves the internal target through the table,
                    // never the environment — user shadowing cannot reach
                    // inside .Internal exactly as the funtab lookup arranges.
                    // The raw inner pairlist passes through unevaluated,
                    // exactly the contract every primitive already carries.
                    if let Some(RObject::Language { car, cdr, .. }) = heap.object(*expr) {
                        let inner_args = *cdr;
                        if let Some(RObject::Symbol { name, .. }) = heap.object(*car) {
                            let head = interner.symbol_name(*name).to_string();
                            if let Some(id) = primitive_id_for_name(&head) {
                                let inner_args = if head == "NextMethod" {
                                    // GNU do_nextmethod inspects the wrapper's literal `...`
                                    // cell and reads the dots pairlist from the wrapper frame;
                                    // ordinary .Internal forwarding must not splice it early.
                                    inner_args
                                } else {
                                    splice_internal_dots(heap, interner, inner_args, caller_env)
                                };
                                return call_primitive(heap, interner, id, inner_args, caller_env);
                            }
                        }
                    }
                    eval(heap, interner, *expr, caller_env)
                }
                None => Ok(ValueId::NIL),
            }
        }
        PRIMITIVE_FN => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let name = string_operand(heap, interner, operands[0])
                .ok_or(EvalError::TypeError(".Primitive requires a name"))?;
            let internal_only = gnu_internal_only_primitive(&name);
            match primitive_id_for_name(&name) {
                Some(id) if !internal_only => Ok(heap.alloc(RObject::Primitive(id))),
                _ => Err(EvalError::TypeError("no such primitive function").into()),
            }
        }
        WARNING => conditions::warning_builtin(heap, interner, args, caller_env),
        MESSAGE_FN => conditions::message_builtin(heap, interner, args, caller_env),
        MISSING_FN => evaluation::missing_builtin(heap, interner, args, caller_env),
        PARENT_ENV => environment::parent_env_builtin(heap, interner, args, caller_env),
        REG_FINALIZER => environment::reg_finalizer_builtin(heap, interner, args, caller_env),
        PARENT_ENV_SET => parent_env_set(heap, interner, args, caller_env),
        EMPTYENV => Ok(ValueId::EMPTY_ENV),
        AS_INTEGER => {
            // do_asatomic is internally generic exactly as as.logical and
            // as.double: the shared first promise probes as.integer.<class>
            // before the primitive coercion fallback.
            let probe = dispatch_or_eval_probe(heap, interner, "as.integer", args, caller_env)?;
            if let Some(dispatched) = probe.dispatched {
                return Ok(dispatched);
            }
            let operands = eval_args(heap, interner, probe.promised_args, caller_env, 1)?;
            if let Some(dispatched) = s4::dispatch_primitive(
                heap,
                interner,
                AS_INTEGER,
                operands[0],
                probe.promised_args,
                caller_env,
            )? {
                return Ok(dispatched);
            }
            if let Some(result) = coercion::same_atomic(heap, operands[0], "integer") {
                return result;
            }
            coerce_integer(heap, interner, operands[0], caller_env)
        }
        AS_NUMERIC => {
            // GNU's internal generic forwards the complete call lattice —
            // as.double.difftime's units argument is semantic, not a
            // coercion-primitive extra to discard. DispatchOrEval shares
            // the first forcing between the class probe and the primitive
            // fallback exactly as promiseArgs arranges: methodless calls
            // must not evaluate a side-effecting expression twice.
            let probe = dispatch_or_eval_probe(heap, interner, "as.double", args, caller_env)?;
            if let Some(dispatched) = probe.dispatched {
                return Ok(dispatched);
            }
            let operands = eval_args(heap, interner, probe.promised_args, caller_env, 1)?;
            if let Some(dispatched) = s4::dispatch_primitive(
                heap,
                interner,
                AS_NUMERIC,
                operands[0],
                probe.promised_args,
                caller_env,
            )? {
                return Ok(dispatched);
            }
            if let Some(dispatched) =
                coerce_s3_method(heap, interner, "as.double", operands[0], caller_env)
            {
                return Ok(dispatched);
            }
            if let Some(result) = coercion::same_atomic(heap, operands[0], "double") {
                return result;
            }
            coercion::coerce_double(heap, interner, operands[0], Some(caller_env))
        }
        STOPIFNOT => stopifnot_primitive(heap, interner, args, caller_env),
        SEQUENCE => sequence_primitive(heap, interner, args, caller_env),
        REP_INT => rep_int_primitive(heap, interner, args, caller_env),
        REP_LEN => rep_len_primitive(heap, interner, args, caller_env),
        SAMPLE => sample_primitive(heap, interner, args, caller_env, false),
        SAMPLE_INT => sample_primitive(heap, interner, args, caller_env, true),
        BUILTINS => builtins_primitive(heap, interner, args, caller_env),
        REGEXEC => regexec_primitive(heap, interner, args, caller_env),
        SUBSTR_ASSIGN => substr_assign_primitive(heap, interner, args, caller_env),
        BINCODE => bincode_primitive(heap, interner, args, caller_env),
        ROWSUM_MATRIX => rowsum_matrix_primitive(heap, interner, args, caller_env),
        ROWSUM_DF => rowsum_df_primitive(heap, interner, args, caller_env),
        PRINT_DEFAULT_INTERNAL => {
            print_default_internal_primitive(heap, interner, args, caller_env)
        }
        SUBSTR => strings::substr_builtin(heap, interner, args, caller_env),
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
        PrimitiveId::SEEK_CONNECTION => connections::seek(heap, interner, args, caller_env),
        PrimitiveId::IS_SEEKABLE => connections::is_seekable(heap, interner, args, caller_env),
        PrimitiveId::GET_ALL_CONNECTIONS => {
            connections::get_all_connections(heap, interner, args, caller_env)
        }
        PrimitiveId::GET_CONNECTION => {
            connections::get_connection(heap, interner, args, caller_env)
        }
        PrimitiveId::SUMMARY_CONNECTION => {
            connections::connection_summary(heap, interner, args, caller_env)
        }
        ISOPEN => isopen_primitive(heap, interner, args, caller_env),
        CLOSE_FN => close_primitive(heap, interner, args, caller_env),
        FLUSH_FN => connections::flush_primitive(heap, interner, args, caller_env),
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
        VALIDOBJECT => s4::validobject_builtin(heap, interner, args, caller_env),
        UNNAME => {
            // unname strips names and dimnames exactly as GNU — structural
            // metadata such as dim, class, and row.names stays untouched.
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let unnamed = strip_attrib(heap, interner, operands[0], "names")?;
            strip_attrib(heap, interner, unnamed, "dimnames")
        }
        WHICH_MIN | WHICH_MAX => {
            arithmetic::which_min_builtin(heap, interner, id, args, caller_env)
        }
        WITHVISIBLE => evaluation::withvisible_builtin(heap, interner, args, caller_env),
        SYSTEM => system::system_builtin(heap, interner, args, caller_env),
        WRITEBIN => writebin_primitive(heap, interner, args, caller_env),
        READBIN => readbin_primitive(heap, interner, args, caller_env),
        URL_FN => {
            // file:// URLs delegate to the file-connection machinery
            // exactly as GNU's local-file scheme handling; network schemes
            // remain outside the slice.
            let operands = eval_args(heap, interner, args, caller_env, 2)?;
            let spec = string_operand(heap, interner, operands[0]).unwrap_or_default();
            if let Some(path) = spec.strip_prefix("file://") {
                let mode =
                    string_operand(heap, interner, operands[1]).unwrap_or_else(|| "r".to_string());
                return open_file_connection(
                    heap,
                    interner,
                    path.to_string(),
                    mode,
                    "url",
                    caller_env,
                );
            }
            Err(EvalError::Condition("URL scheme unsupported".to_string()).into())
        }
        DIM_ASSIGN => dim_assign_primitive(heap, interner, args, caller_env),
        NROW_FN | NCOL_FN => matrix::nrow_or_length_builtin(heap, interner, id, args, caller_env),
        SYS_GETPID => {
            // The process id as a length-one integer exactly as GNU.
            Ok(heap.alloc(RObject::Integer(vec![system::process_id() as i32])))
        }
        OLSONNAMES => datetime::olsonnames_builtin(heap, interner),
        IQR_FN => arithmetic::iqr_builtin(heap, interner, args, caller_env),
        SYS_CHMOD => system::sys_chmod_builtin(heap, interner, args, caller_env),
        FILE_INFO => system::file_info_builtin(heap, interner, args, caller_env),
        SYS_GETLOCALE => system::sys_getlocale_builtin(heap, interner, args, caller_env),
        SYS_SETLOCALE => system::sys_setlocale_builtin(heap, interner, args, caller_env),
        NZCHAR => strings::nzchar_builtin(heap, interner, args, caller_env),
        AT_OP => s4::at_op_builtin(heap, interner, args, caller_env),
        AT_ASSIGN => s4::at_assign_builtin(heap, interner, args, caller_env),
        SYS_INFO => system::sys_info_builtin(heap, interner),
        SYS_TIME => {
            // Current epoch seconds classed POSIXct/POSIXt exactly as GNU.
            let secs = web_time::SystemTime::now()
                .duration_since(web_time::UNIX_EPOCH)
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0);
            let result = heap.alloc(RObject::Real(vec![secs]));
            let class_obj = heap.alloc(RObject::String(vec![
                interner.intern_string("POSIXct"),
                interner.intern_string("POSIXt"),
            ]));
            copy_with_attrib(heap, interner, result, "class", class_obj).map_err(RSignal::from)
        }
        SYS_DATE => {
            // Current civil date as epoch days classed Date exactly as GNU
            // — the local zone reading exactly as the TZ lattice arranges.
            let secs = web_time::SystemTime::now()
                .duration_since(web_time::UNIX_EPOCH)
                .map(|d| d.as_secs() as f64)
                .unwrap_or(0.0);
            let offset = crate::strptime::tz_offset_at(&crate::strptime::session_zone(heap), secs);
            let days = ((secs + offset) / 86400.0).floor();
            let result = heap.alloc(RObject::Real(vec![days]));
            let class_obj = heap.alloc(RObject::String(vec![interner.intern_string("Date")]));
            copy_with_attrib(heap, interner, result, "class", class_obj).map_err(RSignal::from)
        }
        SYS_WHICH => system::sys_which_builtin(heap, interner, args, caller_env),
        ROUND | SIGNIF => arithmetic::round_builtin(heap, interner, id, args, caller_env),
        ANYNA => arithmetic::anyna_builtin(heap, interner, args, caller_env),
        SYS_LOCALECONV => system::sys_localeconv_builtin(heap, interner),
        AGREP | AGREPL => regex::agrep_builtin(heap, interner, id, args, caller_env),
        APPLY => apply::apply_builtin(heap, interner, args, caller_env),
        AS_ENVIRONMENT => environment::as_environment_builtin(heap, interner, args, caller_env),
        AS_CALL => evaluation::as_call_builtin(heap, interner, args, caller_env),
        ENC2NATIVE | ENC2UTF8 => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            native_encoding::convert(heap, interner, operands[0], id == ENC2UTF8)
        }
        SEARCH_FN => {
            // The search path walks the enclosure chain dynamically —
            // user environment first, attached environments by their
            // name attribute, base last exactly as GNU.
            let genv = {
                let sym = interner.intern_symbol(".GlobalEnv");
                match r_core::env::lookup(heap, caller_env, sym) {
                    Some((_, binding)) => binding.value,
                    None => caller_env,
                }
            };
            let names = search_path_names(heap, interner, genv);
            let interned: Vec<_> = names.iter().map(|n| interner.intern_string(n)).collect();
            Ok(heap.alloc(RObject::String(interned)))
        }
        AS_FACTOR => {
            // Identity on factors exactly as GNU — anything else factors
            // with the default sorted level set.
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            if is_factor(heap, interner, operands[0]) {
                return Ok(operands[0]);
            }
            factor_primitive(heap, interner, args, caller_env)
        }
        AS_ORDERED => {
            // GNU's re-factorization rule: character input levels sort;
            // factor input keeps the original level ORDER but drops
            // levels absent from the data.
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let factored = if is_factor(heap, interner, operands[0]) {
                refactor_dropping_unused(heap, interner, operands[0])?
            } else {
                factor_primitive(heap, interner, args, caller_env)?
            };
            let ordered = interner.intern_string("ordered");
            let factor_s = interner.intern_string("factor");
            let class_obj = heap.alloc(RObject::String(vec![ordered, factor_s]));
            copy_with_attrib(heap, interner, factored, "class", class_obj).map_err(RSignal::from)
        }
        ADDNA => factor::addna_builtin(heap, interner, args, caller_env),
        APERM => matrix::aperm_builtin(heap, interner, args, caller_env),
        ADDMARGINS => legacy_stats_closure("addmargins", heap, interner, args, caller_env),
        ASPLIT => matrix::asplit_builtin(heap, interner, args, caller_env),
        ATTACH => environment::attach_builtin(heap, interner, args, caller_env),
        DETACH => environment::detach_builtin(heap, interner, args, caller_env),
        POS_TO_ENV => environment::pos_to_env_builtin(heap, interner, args, caller_env),
        DOT_CLASS2 => attributes::dot_class2_builtin(heap, interner, args, caller_env),
        GC_TIME => {
            let (_, first) = types::diagnostic_arguments(heap, interner, args, caller_env)?;
            check_primitive_arg_names(heap, interner, id, args)?;
            heap.arena.gc_timing = match first {
                None => true,
                Some(on) => types::timing_flag(heap, interner, on)?,
            };
            // The portable clock measures elapsed time only. Until the first
            // timed collection the cumulative totals are all exactly zero.
            let mut times = vec![0.0; 5];
            if heap.arena.gc_timed_collections != 0 {
                times.fill(f64::from_bits(r_core::object::NA_REAL_BITS));
                times[2] = heap.arena.gc_elapsed.as_secs_f64();
            }
            Ok(heap.alloc(RObject::Real(times)))
        }
        AVE => apply::ave_builtin(heap, interner, args, caller_env),
        BACKSOLVE => linalg::backsolve_builtin(heap, interner, args, caller_env),
        CALL_FN => evaluation::call_builtin(heap, interner, args, caller_env),
        CHAR_TO_RAW => strings::char_to_raw_builtin(heap, interner, args, caller_env),
        ICONV => iconv::iconv_builtin(heap, interner, args, caller_env),
        CHARMATCH => strings::charmatch_builtin(heap, interner, args, caller_env),
        CUMSUM | CUMPROD | CUMMIN | CUMMAX | CUMVAR => {
            arithmetic::cumsum_builtin(heap, interner, id, args, caller_env)
        }
        COMMENT_FN => {
            // NULL when absent exactly as GNU's attribute query.
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            match get_attrib(heap, interner, operands[0], "comment") {
                Some(c) => Ok(c),
                None => Ok(ValueId::NIL),
            }
        }
        COMMENT_ASSIGN => {
            // attr assignment shaped as a replacement function exactly as
            // the generic dispatch desugars it.
            let operands = eval_args(heap, interner, args, caller_env, 2)?;
            copy_with_attrib(heap, interner, operands[0], "comment", operands[1])
                .map_err(RSignal::from)
        }
        COMPLETE_CASES => dataframe::complete_cases_builtin(heap, interner, args, caller_env),
        COLSUMS | ROWSUMS | COLMEANS | ROWMEANS => {
            margins::colsums_builtin(heap, interner, id, args, caller_env)
        }
        DGAMMA | DGEOM | DNBINOM => dpq_primitive(heap, interner, id, args, caller_env),
        DOTS_LENGTH | DOTS_NAMES | DOTS_ELT => {
            evaluation::dots_length_builtin(heap, interner, id, args, caller_env)
        }
        DMULTINOM => legacy_stats_closure("dmultinom", heap, interner, args, caller_env),
        GL => vectors::gl_builtin(heap, interner, args, caller_env),
        HEAD_FN | TAIL_FN => vectors::head_builtin(heap, interner, id, args, caller_env),
        INTERACTION => factor::interaction_builtin(heap, interner, args, caller_env),
        GCINFO => {
            // Returns the PRIOR state exactly as GNU; NA leaves the state
            // untouched, logical values set it. The missing-argument
            // surface answers GNU's closure-style phrasing exactly.
            if args == ValueId::NIL || matches!(heap.object(args), Some(RObject::Nil) | None) {
                return Err(EvalError::TypeError(
                    "argument \"verbose\" is missing, with no default",
                )
                .into());
            }
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let prior = heap.arena.gcinfo_state;
            if let Some(RObject::Logical(vals)) = heap.object(operands[0]) {
                match vals.first().copied().unwrap_or(r_core::object::NA_INTEGER) {
                    r_core::object::NA_INTEGER => {}
                    v => heap.arena.gcinfo_state = v != 0,
                }
            }
            Ok(heap.alloc(RObject::Logical(vec![prior as i32])))
        }
        ENV_IS_LOCKED => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let locked = r_core::env::is_locked(heap, operands[0]);
            Ok(heap.alloc(RObject::Logical(vec![locked as i32])))
        }
        BINDING_IS_LOCKED | BINDING_IS_ACTIVE | PrimitiveId::ACTIVE_BINDING_FUNCTION => {
            environment::binding_query(heap, interner, id, args, caller_env)
        }
        LOCK_BINDING | UNLOCK_BINDING => {
            environment::lock_binding_builtin(heap, interner, id, args, caller_env)
        }
        LOCK_ENVIRONMENT => environment::lock_environment_builtin(heap, interner, args, caller_env),
        MAKE_ACTIVE_BINDING => {
            environment::make_active_binding_builtin(heap, interner, args, caller_env)
        }
        SYS_UMASK => system::sys_umask_builtin(heap, interner, args, caller_env),
        NORMALIZE_PATH => system::normalize_path_builtin(heap, interner, args, caller_env),
        OLDCLASS => {
            // GNU's oldClass reads the explicit attribute only — no
            // implicit class fallback exactly as documented.
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            match get_attrib(heap, interner, operands[0], "class") {
                Some(v) => Ok(v),
                None => Ok(ValueId::NIL),
            }
        }
        OLDCLASS_ASSIGN => attrib_replacement(heap, interner, args, caller_env, "\0oldClass"),
        IS_OBJECT => {
            // GNU: object-ness is exactly the presence of a class attribute.
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let present = get_attrib(heap, interner, operands[0], "class").is_some();
            Ok(heap.alloc(RObject::Logical(vec![present as i32])))
        }
        PAIRLIST_CTOR => evaluation::pairlist_ctor_builtin(heap, interner, args, caller_env),
        AS_PAIRLIST => evaluation::as_pairlist_builtin(heap, interner, args, caller_env),
        ON_EXIT => evaluation::on_exit_builtin(heap, interner, args, caller_env),
        PrimitiveId::REFCNT => {
            evaluation::identity_builtin(heap, interner, args, caller_env, "refcnt")
        }
        PrimitiveId::ADDRESS => {
            evaluation::identity_builtin(heap, interner, args, caller_env, "address")
        }
        PrimitiveId::NAMED => {
            evaluation::identity_builtin(heap, interner, args, caller_env, "named")
        }
        PrimitiveId::INSPECT => evaluation::inspect_builtin(heap, interner, args, caller_env),
        PrimitiveId::RETURN_VALUE => {
            evaluation::return_value_builtin(heap, interner, args, caller_env)
        }
        PrimitiveId::SYS_ON_EXIT => {
            evaluation::sys_on_exit_builtin(heap, interner, args, caller_env)
        }
        PrimitiveId::TRACEBACK_INTERNAL => {
            evaluation::traceback_internal_builtin(heap, interner, args, caller_env)
        }
        PrimitiveId::ADD_TASK_CALLBACK => {
            evaluation::add_task_callback_builtin(heap, interner, args, caller_env)
        }
        PrimitiveId::REMOVE_TASK_CALLBACK => {
            evaluation::remove_task_callback_builtin(heap, interner, args, caller_env)
        }
        PrimitiveId::GET_TASK_CALLBACK_NAMES => {
            evaluation::get_task_callback_names_builtin(heap, interner, args, caller_env)
        }
        IS_S4_TEST => {
            // GNU's isS4 reads only the object-level S4 bit (IS_S4_OBJECT).
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let is_s4 = s4::has_s4_marker(heap, interner, operands[0]);
            Ok(heap.alloc(RObject::Logical(vec![is_s4 as i32])))
        }
        NARGS => {
            // GNU's do_nargs exactly — walk the context stack for the
            // innermost closure activation whose frame IS the calling
            // environment: a nargs() promise forced inside another
            // closure's evaluation still answers the count of the frame
            // it lexically belongs to, NA outside any closure.
            let n = heap
                .eval
                .contexts
                .iter()
                .rev()
                .find(|c| c.frame == caller_env)
                .map(|c| c.nargs as i32)
                .unwrap_or(r_core::object::NA_INTEGER);
            Ok(heap.alloc(RObject::Integer(vec![n])))
        }
        SYS_NFRAME | SYS_PARENT | SYS_FRAME | SYS_CALL | SYS_FUNCTION => {
            evaluation::sys_context_builtin(heap, interner, id, args, caller_env)
        }
        MATCHCALL => matchcall_primitive(heap, interner, args, caller_env),
        AS_NAME => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            coercion::coerce_symbol(heap, interner, operands[0], caller_env)
        }
        PARENT_FRAME => evaluation::parent_frame_builtin(heap, interner, args, caller_env),
        IS_FUNCTION => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let yes = matches!(
                heap.object(operands[0]),
                Some(RObject::Closure { .. }) | Some(RObject::Primitive(_))
            );
            Ok(heap.alloc(RObject::Logical(vec![yes as i32])))
        }
        METHODS => dispatch::methods_builtin(heap, interner, args, caller_env),
        PAR => par_primitive(heap, interner, args, caller_env),
        LAYOUT => layout_primitive(heap, interner, args, caller_env),
        FORMAT_DF => dataframe::format_df_builtin(heap, interner, args, caller_env),
        FORMAT_INFO => printing::format_info_builtin(heap, interner, args, caller_env),
        LIST2ENV => {
            // GNU's do_list2env exactly — list2env(x, envir) positional:
            // the closure arranges the fresh environment when envir is
            // NULL, so the internal demands an environment exactly as
            // GNU's "'envir' argument must be an environment" and copies
            // the fully-named list elementwise into it.
            let operands = eval_args(heap, interner, args, caller_env, 2)?;
            if !matches!(heap.object(operands[1]), Some(RObject::Environment { .. })) {
                return Err(EvalError::Condition(
                    "'envir' argument must be an environment".to_string(),
                )
                .into());
            }
            bind_list_to_env(heap, interner, operands[0], operands[1])
        }
        LIB_PATHS => packages::lib_paths_builtin(heap, interner, args, caller_env),
        FIND_PACKAGE => {
            // Scan each library root for <root>/<pkg>/DESCRIPTION exactly
            // as GNU's directory probe — the hit is the package root.
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let pkg = string_operand(heap, interner, operands[0]).unwrap_or_default();
            if let Some(path) =
                packages::source_package_directory(heap, &pkg, &heap.packages.lib_paths)
            {
                return Ok(heap.alloc(RObject::String(vec![interner.intern_string(&path)])));
            }
            Err(EvalError::Condition(format!("there is no package called '{}'", pkg)).into())
        }
        SYSTEM_FILE => packages::system_file_builtin(heap, interner, args, caller_env),
        LIST_FILES => system::list_files_builtin(heap, interner, args, caller_env),
        MEMORY_PROFILE => options::memory_profile_builtin(heap, interner),
        IS_FINITE | IS_INFINITE | IS_NAN => {
            arithmetic::is_finite_builtin(heap, interner, id, args, caller_env)
        }
        IS_VECTOR => types::is_vector_builtin(heap, interner, args, caller_env),
        IS_LOADED => {
            // No dynloaded symbols exist in the pure-Rust runtime — FALSE
            // exactly as GNU for unknown libraries.
            Ok(heap.alloc(RObject::Logical(vec![0])))
        }
        L10N_INFO => {
            let native = heap.io.native_encoding;
            let codeset = native.codeset();
            let (mbcs, utf8, latin1) = match native {
                r_core::locale::NativeEncoding::Utf8 => (1, 1, 0),
                r_core::locale::NativeEncoding::Latin1 => (0, 0, 1),
                r_core::locale::NativeEncoding::Ascii => (0, 0, 0),
            };
            let entries: Vec<(&str, ValueId)> = vec![
                ("MBCS", heap.alloc(RObject::Logical(vec![mbcs]))),
                ("UTF-8", heap.alloc(RObject::Logical(vec![utf8]))),
                ("Latin-1", heap.alloc(RObject::Logical(vec![latin1]))),
                (
                    "codeset",
                    heap.alloc(RObject::String(vec![interner.intern_string(codeset)])),
                ),
            ];
            named_list(heap, interner, entries)
        }
        CSTACK_INFO => evaluation::cstack_info_builtin(heap, interner, args, caller_env),
        EXTSOFTVERSION => system::extsoftversion_builtin(heap, interner),
        GCTORTURE | GCTORTURE2 => {
            options::gctorture_builtin(heap, interner, args, caller_env, id == GCTORTURE2)
        }
        IS_DATA_FRAME => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let yes = class_vector(heap, interner, operands[0])
                .iter()
                .any(|c| c == "data.frame");
            Ok(heap.alloc(RObject::Logical(vec![yes as i32])))
        }
        FILE_APPEND => system::file_append_builtin(heap, interner, args, caller_env),
        FILE_LINK | FILE_SYMLINK => system::file_link_builtin(heap, interner, id, args, caller_env),
        SYS_READLINK => system::sys_readlink_builtin(heap, interner, args, caller_env),
        FILE_ACCESS => system::file_access_builtin(heap, interner, args, caller_env),
        ENVIRONMENT_ASSIGN => {
            environment::environment_assign_builtin(heap, interner, args, caller_env)
        }
        FORCEANDCALL => evaluation::forceandcall_builtin(heap, interner, args, caller_env),
        DECLARE | PRIMTRACE | PRIMUNTRACE => Ok(ValueId::NIL),
        STANDARDGENERIC => s4::standard_generic(heap, interner, args, caller_env),
        DWEIBULL => dpq_primitive(heap, interner, id, args, caller_env),
        DROP_FN => vectors::drop_builtin(heap, interner, args, caller_env),
        DROPLEVELS => {
            // Unused levels vanish and integer codes compact down exactly
            // as GNU — names and class survive untouched.
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            droplevels_impl(heap, interner, operands[0])
        }
        DUPLICATED | ANYDUPLICATED => {
            matching::duplicated_builtin(heap, interner, id, args, caller_env)
        }
        DIR_EXISTS => system::dir_exists_builtin(heap, interner, args, caller_env),
        FILE_CREATE => system::file_create_builtin(heap, interner, args, caller_env),
        DIFF => arithmetic::diff_builtin(heap, interner, args, caller_env),
        DIAG => matrix::diag_builtin(heap, interner, args, caller_env),
        DO_CALL => evaluation::do_call_builtin(heap, interner, args, caller_env),
        CUT => factor::cut_builtin(heap, interner, args, caller_env),
        DATE_FN => datetime::date_builtin(heap, interner),
        CAPABILITIES => system::capabilities_builtin(heap, interner, args, caller_env),
        BROWSER_FN => {
            // Headless browser(): validate formal argument names like GNU's
            // do_browser matchArgs, honor `expr = FALSE`, and enforce
            // `_R_CHECK_BROWSER_NONINTERACTIVE_` in non-interactive sessions.
            let matched = r_core::prim::match_raw_args(
                heap,
                interner,
                args,
                &["text", "condition", "expr", "skipCalls"],
            )?;
            let should_browse = if let Some(expr_arg) = matched[2] {
                let expr_val = eval(heap, interner, expr_arg, caller_env)?;
                let bools = arithmetic::logicals_of_value(heap, expr_val).map_err(RSignal::from)?;
                bools.first().copied() != Some(0)
            } else {
                true
            };
            if should_browse && !heap.io.interactive {
                let trap = heap
                    .io
                    .environment_value("_R_CHECK_BROWSER_NONINTERACTIVE_")
                    .is_some_and(|val| {
                        matches!(
                            val.as_str(),
                            "T" | "True" | "TRUE" | "true" | "1" | "yes" | "YES" | "Yes"
                        )
                    });
                if trap {
                    return Err(EvalError::Condition(
                        "non-interactive browser() -- left over from debugging?".to_owned(),
                    )
                    .into());
                }
            }
            heap.eval.visible = false;
            Ok(ValueId::NIL)
        }
        SUMMARY_FN => summary_primitive(heap, interner, args, caller_env),
        MATRIX_MULT | CROSSPROD | TCROSSPROD | MAXCOL => {
            matrix_ops_primitive(heap, interner, id, args, caller_env)
        }
        AS_LIST => coercion::as_list_builtin(heap, interner, args, caller_env),
        ENV2LIST => environment::env2list_builtin(heap, interner, args, caller_env),
        BODY_FN => evaluation::body_builtin(heap, interner, args, caller_env),
        STORAGE_MODE_ASSIGN => types::storage_mode_assign_builtin(heap, interner, args, caller_env),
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
        IS_ORDERED => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let is = class_contains(heap, interner, operands[0], "ordered");
            Ok(heap.alloc(RObject::Logical(vec![is as i32])))
        }
        IS_FACTOR => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let is = is_factor(heap, interner, operands[0]);
            Ok(heap.alloc(RObject::Logical(vec![is as i32])))
        }
        NA_OMIT | NA_EXCLUDE => na_action_primitive(heap, interner, id, args, caller_env),
        GETTEXT => {
            // Identity translation exactly — the .Internal arrangement
            // answering (domain, msg) exactly as GNU's primitive arranges,
            // the user-facing wrapper living in base.R.
            let operands = eval_args(heap, interner, args, caller_env, 2)?;
            match heap.object(operands[1]).cloned() {
                Some(RObject::String(vals)) => Ok(heap.alloc(RObject::String(vals))),
                _ => {
                    let text = string_operand(heap, interner, operands[1]).unwrap_or_default();
                    Ok(heap.alloc(RObject::String(vec![interner.intern_string(&text)])))
                }
            }
        }
        NGETTEXT => {
            let operands = eval_args(heap, interner, args, caller_env, 3)?;
            let n = match heap.object(operands[0]) {
                Some(RObject::Real(vals)) => vals.first().copied().unwrap_or(1.0) as i64,
                Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => {
                    vals.first().copied().unwrap_or(1) as i64
                }
                _ => 1,
            };
            let singular = string_operand(heap, interner, operands[1]).unwrap_or_default();
            let plural = string_operand(heap, interner, operands[2]).unwrap_or_default();
            let chosen = if n == 1 { singular } else { plural };
            Ok(heap.alloc(RObject::String(vec![interner.intern_string(&chosen)])))
        }
        BINDTEXTDOMAIN => system::bindtextdomain_builtin(heap, interner, args, caller_env),
        GETERRMESSAGE => {
            let text = interner
                .intern_bytes_marked(heap.error_message_bytes(), r_core::intern::EncMark::Unknown);
            Ok(heap.alloc(RObject::String(vec![text])))
        }
        SETERRMESSAGE => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let Some(RObject::String(text)) = heap.object(operands[0]) else {
                return Err(
                    EvalError::TypeError("error message must be a character string").into(),
                );
            };
            let [text] = text.as_slice() else {
                return Err(
                    EvalError::TypeError("error message must be a character string").into(),
                );
            };
            let bytes = interner.string_bytes(*text);
            r_core::apply::set_error_message_bytes(
                heap,
                if bytes == b"\0NA" { b"NA" } else { bytes },
            )?;
            Ok(ValueId::NIL)
        }
        INTERRUPTS_SUSPENDED => {
            // Non-interactive sessions never suspend interrupts — GNU's
            // oracle pins FALSE regardless of the setting argument.
            Ok(heap.alloc(RObject::Logical(vec![0])))
        }
        IS_TRUE => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let is = matches!(
                heap.object(operands[0]),
                Some(RObject::Logical(vals)) if vals.len() == 1 && vals[0] == 1
            );
            Ok(heap.alloc(RObject::Logical(vec![if is { 1 } else { 0 }])))
        }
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
        IS_PRIMITIVE => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            // rport implements many base closures as primitive ids for
            // evaluation efficiency. GNU's user-visible is.primitive
            // classification follows the oracle's baseenv table, not the
            // implementation object tag.
            let is = match heap.object(operands[0]) {
                Some(RObject::Primitive(id)) => id.is_gnu_primitive(),
                _ => false,
            };
            Ok(heap.alloc(RObject::Logical(vec![if is { 1 } else { 0 }])))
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
        RM => environment::rm_builtin(heap, interner, args, caller_env),
        AS_VECTOR => coercion::as_vector_builtin(heap, interner, args, caller_env),
        AS_CHARACTER => {
            let probe = dispatch::probe_primitive_methods(
                heap,
                interner,
                "as.character",
                args,
                caller_env,
                Some(AS_CHARACTER),
            )?;
            if let Some(dispatched) = probe.dispatched {
                return Ok(dispatched);
            }
            let operands = eval_args(heap, interner, probe.promised_args, caller_env, 1)?;
            if let Some(dispatched) =
                coerce_s3_method(heap, interner, "as.character", operands[0], caller_env)
            {
                return Ok(dispatched);
            }
            if let Some(result) = coercion::same_atomic(heap, operands[0], "character") {
                return result;
            }
            match heap.object(operands[0]) {
                Some(RObject::Closure { .. }) => Err(EvalError::TypeError(
                    "cannot coerce type 'closure' to vector of type 'character'",
                )
                .into()),
                Some(RObject::Environment { .. }) => Err(EvalError::TypeError(
                    "cannot coerce type 'environment' to vector of type 'character'",
                )
                .into()),
                _ => coerce_character(heap, interner, operands[0]),
            }
        }
        TSP => attrib_getter(heap, interner, args, caller_env, "tsp"),
        TSP_ASSIGN => attributes::tsp_assign_builtin(heap, interner, args, caller_env),
        SETNAMES => attributes::setnames_builtin(heap, interner, args, caller_env),
        IDENTICAL => types::identical_builtin(heap, interner, args, caller_env),
        GLOBALENV => Ok(heap.packages.global_env_id.unwrap_or(ValueId::GLOBAL_ENV)),
        BASEENV => Ok(heap.packages.base_env_id.unwrap_or(ValueId::BASE_ENV)),
        ENVIRONMENT_NAME => environment::environment_name_builtin(heap, interner, args, caller_env),
        ENVIRONMENT => environment::environment_builtin(heap, interner, args, caller_env),
        R_VERSION_FN => version_info(heap, interner),
        GET_RVERSION => {
            // GNU's numeric_version is a list of integer components —
            // typeof reports list exactly as the oracle pins.
            let component = heap.alloc(RObject::Integer(
                r_core::compatibility_target::COMPONENTS.to_vec(),
            ));
            Ok(heap.alloc(RObject::List(vec![component])))
        }
        ARRAY => array_primitive(heap, interner, args, caller_env),
        IS_UNSORTED => order::is_unsorted_builtin(heap, interner, args, caller_env),
        TOSTRING => {
            // Comma-space collapse of the character coercion — width
            // truncation sits outside the slice.
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let coerced = coerce_character(heap, interner, operands[0])?;
            let text = string_vec(heap, interner, coerced);
            let joined = text.join(", ");
            Ok(heap.alloc(RObject::String(vec![interner.intern_string(&joined)])))
        }
        CAPTURE_OUTPUT => connections::capture_output_builtin(heap, interner, args, caller_env),
        ROW_NAMES => dataframe::row_names_builtin(heap, interner, args, caller_env),
        ROW_NAMES_SET => dataframe::row_names_set_builtin(heap, interner, args, caller_env),
        VAPPLY => apply::vapply_builtin(heap, interner, args, caller_env),
        AS_POSIXCT => datetime::as_posixct_builtin(heap, interner, args, caller_env),
        PROC_TIME => system::proc_time_builtin(heap, interner),
        QUOTE => evaluation::quote_builtin(heap, interner, args),
        TILDE => evaluation::tilde_builtin(heap, interner, args, caller_env),
        IS_CALL => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let is = matches!(heap.object(operands[0]), Some(RObject::Language { .. }));
            Ok(heap.alloc(RObject::Logical(vec![is as i32])))
        }
        IS_ENVIRONMENT => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let is = operands[0] == ValueId::EMPTY_ENV
                || matches!(heap.object(operands[0]), Some(RObject::Environment { .. }));
            Ok(heap.alloc(RObject::Logical(vec![is as i32])))
        }
        SIN | COS | SINH | COSH | TANH_F | LOG10 | LOG2 | TAN | ASIN | ACOS | ATAN | GAMMAFN
        | LGAMMAFN | DIGAMMA | TRIGAMMA | FACTORIAL | LFACTORIAL => {
            trig_unary(heap, interner, id, args, caller_env)
        }
        ATAN2 | BETA | LBETA | CHOOSE | LCHOOSE | PSIGAMMA => {
            math2_primitive(heap, interner, id, args, caller_env)
        }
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
        C_PKG_DEP_SCAN => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let x = force_if_promise(heap, interner, operands[0])?;
            package_dependencies_scan_result(heap, interner, x)
        }
        DOT_CALL => {
            // GNU's native-routine dispatch minimally — the first operand
            // resolving to a primitive object or naming one directly, the
            // remaining arguments evaluating in the caller and passing as
            // the primitive's operand pairlist exactly as .Call arranges.
            let raw = raw_args(heap, args);
            if raw.is_empty() {
                return Err(EvalError::TypeError(".Call requires a routine").into());
            }
            let first = eval(heap, interner, raw[0], caller_env)?;
            let first = force_if_promise(heap, interner, first)?;
            if let Some(registration) = native_registration_of(heap, first) {
                let roots = heap.eval.eval_roots.frame();
                roots.protect(first);
                let mut values = Vec::with_capacity(raw.len() - 1);
                for expr in &raw[1..] {
                    let v = eval(heap, interner, *expr, caller_env)?;
                    let forced = force_if_promise(heap, interner, v)?;
                    roots.protect(forced);
                    values.push(forced);
                }
                if registration.package == "stats"
                    && let Some(result) = foreign::random::dispatch(
                        heap,
                        interner,
                        registration.symbol,
                        &values,
                        caller_env,
                    )
                {
                    return result;
                }
                return match (registration.package, registration.symbol) {
                    ("stats", symbol @ ("logit_link" | "logit_linkinv" | "logit_mu_eta")) => {
                        foreign::logit(heap, interner, symbol, &values)
                    }
                    ("stats", "binomial_dev_resids") => {
                        foreign::stats_sim::binomial_dev_resids(heap, interner, &values, caller_env)
                    }
                    ("stats", symbol @ ("Fisher_sim" | "chisq_sim")) => {
                        foreign::stats_sim::simulate(heap, interner, symbol, &values, caller_env)
                    }
                    ("stats", "intgrt_vec") => foreign::intgrt_vec(heap, interner, &values),
                    ("stats", "pp_sum") => foreign::pp_sum(heap, interner, &values),
                    ("stats", "Cdist") => foreign::cdist(heap, interner, &values, caller_env),
                    ("stats", "runmed") => foreign::runmed(heap, interner, &values),
                    ("stats", "ar2ma") => foreign::ar2ma(heap, interner, &values, caller_env),
                    ("stats", "Burg" | "acf") => {
                        for v in &mut values {
                            *v = r_core::prim::materialize_operand(heap, *v)?;
                            roots.protect(*v);
                        }
                        if registration.symbol == "acf" {
                            foreign::acf(heap, interner, &values)
                        } else {
                            foreign::burg(heap, &values)
                        }
                    }
                    ("grDevices", "hcl") => foreign::hcl(heap, interner, &values, caller_env),
                    ("grDevices", "col2rgb") => {
                        foreign::col2rgb(heap, interner, &values, caller_env)
                    }
                    ("grDevices", "palette" | "palette2") if values.len() == 1 => {
                        r_graphics::palette_native(
                            heap,
                            interner,
                            values[0],
                            registration.symbol == "palette2",
                        )
                    }
                    ("stats", "rWishart") if values.len() == 3 => {
                        r_stats::wishart::native(heap, interner, &values, caller_env)
                    }
                    ("stats", "cor" | "cov") => {
                        let (value, zero_sd) = r_stats::correlation::native(
                            heap,
                            interner,
                            &values,
                            registration.symbol == "cor",
                        )?;
                        if zero_sd {
                            let roots = heap.eval.eval_roots.frame();
                            roots.protect(value);
                            signal_warning(
                                heap,
                                interner,
                                "the standard deviation is zero",
                                caller_env,
                            )?;
                        }
                        Ok(value)
                    }
                    ("stats", name @ ("rsignrank" | "rwilcox")) => {
                        let (result, warned) = r_stats::rank_random(heap, interner, name, &values)?;
                        if warned {
                            signal_warning(heap, interner, "NAs produced", caller_env)?;
                        }
                        Ok(result)
                    }
                    ("methods", "R_M_setPrimitiveMethods") if values.len() == 5 => {
                        s4::set_primitive_methods(heap, interner, &values)
                    }
                    ("methods", "R_methodsPackageMetaName") if values.len() == 3 => {
                        let text = |v| match heap.object(v) {
                            Some(RObject::String(s)) if s.len() == 1 => {
                                Ok(interner.string_text(s[0]))
                            }
                            _ => Err(EvalError::TypeError(
                                "metadata name must be a single string",
                            )),
                        };
                        let prefix = text(values[0])?;
                        if prefix.is_empty() {
                            return Err(EvalError::TypeError("empty metadata prefix").into());
                        }
                        let name = text(values[1])?;
                        let pkg = text(values[2])?;
                        let key = if pkg.is_empty() {
                            format!(".__{prefix}__{name}")
                        } else {
                            format!(".__{prefix}__{name}:{pkg}")
                        };
                        Ok(heap.alloc(RObject::String(vec![interner.intern_string(&key)])))
                    }
                    ("methods", "do_substitute_direct") if values.len() == 2 => {
                        // GNU accepts a named list, pairlist, or frame and
                        // substitutes symbols directly against it. The tree
                        // walker already implements the named-list/frame
                        // lattice used by substituteDirect; other inputs are
                        // the native routine's invalid-list error.
                        if matches!(
                            heap.object(values[1]),
                            Some(RObject::List(_))
                                | Some(RObject::Pairlist { .. })
                                | Some(RObject::Environment { .. })
                        ) {
                            Ok(substitute_in_tree(heap, interner, values[0], values[1]))
                        } else {
                            Err(
                                EvalError::Condition("invalid list for substitution".to_string())
                                    .into(),
                            )
                        }
                    }
                    ("methods", "new_object") if values.len() == 1 => {
                        s4::new_from_definition(heap, interner, values[0])
                    }
                    ("methods", "R_methods_test_MAKE_CLASS" | "R_methods_test_NEW")
                        if values.len() == 1 =>
                    {
                        let definition = s4::call_get_class(heap, interner, values[0])?;
                        if registration.symbol == "R_methods_test_NEW" {
                            s4::new_from_definition(heap, interner, definition)
                        } else {
                            Ok(definition)
                        }
                    }
                    ("methods", "R_getClassFromCache") if values.len() == 2 => {
                        s4::get_cached_class(heap, interner, values[0], values[1])
                    }
                    ("methods", "R_nextMethodCall") if values.len() == 2 => {
                        s4::next_method_call(heap, interner, values[0], values[1])
                    }
                    ("methods", "R_externalptr_prototype_object") if values.is_empty() => Ok(heap
                        .alloc(RObject::External(std::rc::Rc::new(
                            r_core::object::ExternalPointer {
                                protected: ValueId::NIL,
                                tag: ValueId::NIL,
                            },
                        )))),
                    ("methods", "R_hasSlot") if values.len() == 2 => {
                        let slot = match heap.object(values[1]) {
                            Some(RObject::Symbol { name, .. }) => {
                                Some(interner.symbol_name(*name).to_owned())
                            }
                            Some(RObject::String(vals)) if vals.len() == 1 => {
                                Some(interner.string_text(vals[0]).to_owned())
                            }
                            _ => None,
                        }
                        .ok_or(EvalError::TypeError("invalid type or length for slot name"))?;
                        let has = if slot == ".Data"
                            && !matches!(heap.object(values[0]), Some(RObject::S4Object))
                        {
                            true
                        } else {
                            get_attrib(heap, interner, values[0], &slot).is_some()
                        };
                        Ok(heap.alloc(RObject::Logical(vec![i32::from(has)])))
                    }
                    ("methods", "R_set_slot") if values.len() == 3 => {
                        let slot = string_operand(heap, interner, values[1])
                            .or_else(|| match heap.object(values[1]) {
                                Some(RObject::Symbol { name, .. }) => {
                                    Some(interner.symbol_name(*name).to_owned())
                                }
                                _ => None,
                            })
                            .ok_or(EvalError::TypeError("invalid type or length for slot name"))?;
                        if slot == ".Data" {
                            s4::s4_slot_set(heap, interner, values[0], &slot, values[2])
                        } else {
                            s4::assign_slot_attribute(heap, interner, values[0], &slot, values[2])
                        }
                    }
                    ("methods", "R_identC") if values.len() == 2 => {
                        let equal = matches!((heap.object(values[0]), heap.object(values[1])),
                            (Some(RObject::String(a)), Some(RObject::String(b))) if a.len() == 1 && a == b);
                        Ok(heap.alloc(RObject::Logical(vec![i32::from(equal)])))
                    }
                    ("methods", "R_getGeneric") if values.len() == 4 => {
                        s4::get_generic(heap, interner, &values)
                    }
                    ("stats", "port_ivset") => port_native::ivset(heap, &values),
                    ("stats", "port_nlminb") => {
                        port_native::minimize(heap, interner, &values, caller_env)
                    }
                    ("stats", "bw_den") => {
                        stats_direct::bandwidth::den(heap, interner, &values, caller_env)
                    }
                    ("stats", "bw_den_binned") => stats_direct::bandwidth::binned(heap, &values),
                    ("stats", "bw_ucv") => stats_direct::bandwidth::Criterion::Ucv
                        .score(heap, interner, &values, caller_env),
                    ("stats", "bw_bcv") => stats_direct::bandwidth::Criterion::Bcv
                        .score(heap, interner, &values, caller_env),
                    ("stats", "bw_phi4") => stats_direct::bandwidth::Criterion::Phi4
                        .score(heap, interner, &values, caller_env),
                    ("stats", "bw_phi6") => stats_direct::bandwidth::Criterion::Phi6
                        .score(heap, interner, &values, caller_env),
                    ("stats", "lowess") => {
                        stats_direct::smooth::lowess(heap, interner, &values, caller_env)
                    }
                    ("stats", "ksmooth") => {
                        stats_direct::smooth::ksmooth(heap, interner, &values, caller_env)
                    }
                    ("stats", "rmultinom") => {
                        stats_direct::rmultinom(heap, interner, &values, caller_env)
                    }
                    ("stats", "r2dtable") => {
                        stats_direct::r2dtable(heap, interner, &values, caller_env)
                    }
                    ("stats", "ARMAtoMA") => {
                        stats_direct::arma_to_ma(heap, interner, &values, caller_env)
                    }
                    ("stats", "tukeyline") => {
                        stats_direct::tukeyline::fit(heap, interner, &values, caller_env)
                    }
                    ("stats", "DoubleCentre") => {
                        stats_direct::double_centre(heap, interner, &values)
                    }
                    ("stats", "isoreg") => stats_direct::isoreg(heap, interner, &values),
                    ("stats", "cutree") => {
                        stats_direct::cutree(heap, interner, &values, caller_env)
                    }
                    ("stats", "pacf1") => pacf1_native_adapter(heap, interner, &values),
                    ("stats", "fft") if values.len() == 2 => {
                        fft_native_adapter(heap, interner, &values)
                    }
                    ("stats", "mvfft") if values.len() == 2 => {
                        mvfft_native_adapter(heap, interner, &values)
                    }
                    ("stats", "nextn") if values.len() == 2 => {
                        nextn_native_adapter(heap, interner, &values)
                    }
                    ("splines", "spline_basis") if values.len() == 4 => {
                        spline_basis_native_adapter(heap, interner, &values)
                    }
                    ("splines", "spline_value") if values.len() == 5 => {
                        spline_value_native_adapter(heap, interner, &values)
                    }
                    ("stats", "SplineCoef") if values.len() == 3 => {
                        spline_coef_native_adapter(heap, interner, &values)
                    }
                    ("stats", "SplineEval") if values.len() == 2 => {
                        spline_eval_native_adapter(heap, interner, &values)
                    }
                    ("stats", "monoFC_m") if values.len() == 2 => {
                        mono_fc_native_adapter(heap, interner, &values)
                    }
                    ("stats", "ApproxTest") if values.len() == 5 => {
                        approx_test_native_adapter(heap, interner, &values)
                    }
                    ("stats", "Approx") if values.len() == 8 => {
                        approx_native_adapter(heap, interner, &values)
                    }
                    ("stats", "cfilter") if values.len() == 4 => {
                        cfilter_native_adapter(heap, interner, &values)
                    }
                    ("stats", "rfilter") if values.len() == 3 => {
                        rfilter_native_adapter(heap, interner, &values)
                    }
                    ("stats", "Fexact") => fexact::call(heap, interner, &values),
                    ("stats", "dpermdist2") => dpermdist2_native_adapter(heap, interner, &values),
                    ("stats", "dpermdist1") => dpermdist1_native_adapter(heap, interner, &values),
                    ("stats", "Cdqrls") => cdqrls_native_adapter(heap, interner, &values),
                    ("stats", "getQ0") => getq0_native_adapter(heap, interner, &values),
                    ("stats", "getQ0bis") => getq0bis_native_adapter(heap, interner, &values),
                    ("stats", "ARIMA_Like") => arima_like_native_adapter(heap, interner, &values),
                    ("stats", "KalmanLike") => kalman_like_native_adapter(heap, interner, &values),
                    ("stats", "KalmanFore") => kalman_fore_native_adapter(heap, interner, &values),
                    ("stats", "KalmanSmooth") => {
                        kalman_smooth_native_adapter(heap, interner, &values)
                    }
                    ("stats", "ARIMA_undoPars") => {
                        arima_undo_pars_native_adapter(heap, interner, &values)
                    }
                    ("stats", "ARIMA_transPars") => {
                        arima_trans_pars_native_adapter(heap, interner, &values)
                    }
                    ("stats", "ARIMA_Invtrans") => {
                        arima_invtrans_native_adapter(heap, interner, &values)
                    }
                    ("stats", "ARIMA_Gradtrans") => {
                        arima_gradtrans_native_adapter(heap, interner, &values)
                    }
                    ("stats", "ARIMA_CSS") => arima_css_native_adapter(heap, interner, &values),
                    ("stats", "TSconv") => tsconv_native_adapter(heap, interner, &values),
                    ("stats", "SWilk") => htest_native::swilk(heap, interner, &values, caller_env),
                    ("stats", "pKendall") => htest_native::p_kendall(heap, &values),
                    ("stats", "d2x2xk") => htest_native::d2x2xk(heap, &values),
                    ("stats", "pRho") => htest_native::p_rho(heap, &values),
                    ("stats", "pAnsari") => htest_native::p_ansari(heap, &values),
                    ("stats", "qAnsari") => htest_native::q_ansari(heap, &values),
                    ("stats", "pkolmogorov_two_exact") => {
                        htest_native::pkolmogorov_two_exact(heap, &values)
                    }
                    ("stats", "pkolmogorov_two_limit") => {
                        htest_native::pkolmogorov_two_limit(heap, &values)
                    }
                    ("stats", "psmirnov_exact") => htest_native::psmirnov_exact(heap, &values),
                    ("stats", "Smirnov_sim") => {
                        htest_native::smirnov_sim(heap, interner, &values, caller_env)
                    }
                    ("stats", "BinDist") => {
                        foreign::stats_bindist_native_adapter(heap, interner, &values)
                    }
                    ("tools", "package_dependencies_scan") if values.len() == 1 => {
                        package_dependencies_scan_result(heap, interner, values[0])
                    }
                    ("tools", "Rmd5") if values.len() == 1 => {
                        tools_hash_native_adapter(heap, interner, &values, false)
                    }
                    ("tools", "Rsha256") if values.len() == 1 => {
                        tools_hash_native_adapter(heap, interner, &values, true)
                    }
                    ("tools", "doTabExpand") if values.len() == 2 => {
                        tools_text::tab_expand(heap, interner, &values)
                    }
                    ("tools", "splitString") if values.len() == 2 => {
                        tools_split_string(heap, interner, values[0], values[1])
                    }
                    ("tools", "nonASCII") if values.len() == 1 => {
                        tools_nonascii_native_adapter(heap, interner, &values)
                    }
                    ("tools", "delim_match") if values.len() == 2 => {
                        tools_delim_match_native_adapter(heap, interner, &values)
                    }
                    ("tools", "deparseRd") if values.len() == 2 => {
                        rd::deparse_rd_call(heap, interner, values[0], values[1])
                    }
                    ("graphics", "C_contourDef") => Ok(heap.alloc(RObject::Logical(vec![1]))),
                    ("grDevices", "R_GAxisPars") => {
                        foreign::grdevices_gaxispars_native_adapter(heap, interner, &values)
                    }
                    ("grDevices", "R_CreateAtVector") => {
                        foreign::grdevices_create_at_vector_native_adapter(heap, interner, &values)
                    }
                    ("utils", "charClass") if values.len() == 2 => {
                        char_class::classify(heap, interner, values[0], values[1], caller_env)
                    }
                    ("utils", "objectSize") if values.len() == 1 => {
                        let bytes = heap
                            .object(values[0])
                            .map(r_core::heap::payload_estimate)
                            .unwrap_or(0)
                            .max(56) as f64;
                        let val = heap.alloc(RObject::Real(vec![bytes]));
                        let cls = heap
                            .alloc(RObject::String(vec![interner.intern_string("object_size")]));
                        Ok(r_core::prim::copy_with_attrib(
                            heap, interner, val, "class", cls,
                        )?)
                    }
                    ("utils", "octsize") if values.len() == 1 => {
                        let mut s = first_real(heap, values[0])?;
                        if !s.is_finite() || s < 0.0 {
                            return Err(EvalError::Condition(
                                "size must be finite and >= 0".to_string(),
                            )
                            .into());
                        }
                        let mut ra = [0u8; 11];
                        for i in 0..11 {
                            let s2 = (s / 8.0).floor();
                            let t = s - 8.0 * s2;
                            s = s2;
                            ra[10 - i] = (48.0 + t) as u8;
                        }
                        Ok(heap.alloc(RObject::Raw(ra.to_vec())))
                    }
                    _ if registration.package == "stats" => {
                        match dpq_entry_for(registration.symbol) {
                            Some(entry) => dpq_native_adapter(heap, interner, &values, entry),
                            None => Err(EvalError::Condition(format!(
                                "registered native routine {}::{} is not wired",
                                registration.package, registration.symbol
                            ))
                            .into()),
                        }
                    }
                    _ => Err(EvalError::Condition(format!(
                        "registered native routine {}::{} is not wired",
                        registration.package, registration.symbol
                    ))
                    .into()),
                };
            }
            let routine_id = match heap.object(first) {
                Some(RObject::Primitive(b)) => Some(*b),
                Some(RObject::String(vals)) if !vals.is_empty() => {
                    let nm = interner.string_text(vals[0]).to_string();
                    primitive_id_for_name(&nm)
                }
                Some(RObject::Symbol { name, .. }) => {
                    let nm = interner.symbol_name(*name).to_string();
                    primitive_id_for_name(&nm)
                }
                _ => None,
            };
            let id = routine_id.ok_or(EvalError::TypeError(".Call routine not registered"))?;
            let mut values: Vec<ValueId> = Vec::new();
            for expr in &raw[1..] {
                let v = eval(heap, interner, *expr, caller_env)?;
                values.push(force_if_promise(heap, interner, v)?);
            }
            let mut plist = ValueId::NIL;
            for v in values.into_iter().rev() {
                plist = heap.alloc(RObject::Pairlist {
                    car: v,
                    cdr: plist,
                    tag: ValueId::NIL,
                });
            }
            call_primitive_inner(heap, interner, id, plist, caller_env)
        }
        GETWD => {
            let _ = (args, caller_env);
            if heap.io.browser_files_enabled {
                let cwd = r_core::vfile::browser_getwd(heap);
                return Ok(heap.alloc(RObject::String(vec![interner.intern_string(&cwd)])));
            }
            let cwd = if let Some(policy) = &heap.io.path_policy {
                policy.working_directory().to_owned()
            } else {
                std::env::current_dir()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_else(|_| ".".to_string())
            };
            Ok(heap.alloc(RObject::String(vec![interner.intern_string(&cwd)])))
        }
        SETWD => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let target = string_operand(heap, interner, operands[0]).unwrap_or_default();
            if heap.io.browser_files_enabled {
                let cwd = r_core::vfile::browser_setwd(heap, &target)
                    .map_err(|_| EvalError::TypeError("cannot change working directory"))?;
                return Ok(heap.alloc(RObject::String(vec![interner.intern_string(&cwd)])));
            }
            if let Some(policy) = &mut heap.io.path_policy {
                let previous = policy
                    .set_working_directory(&target)
                    .map_err(|_| EvalError::TypeError("cannot change working directory"))?;
                return Ok(heap.alloc(RObject::String(vec![interner.intern_string(&previous)])));
            }
            system::require_host_process(heap)?;
            let previous = std::env::current_dir()
                .map_err(|_| EvalError::TypeError("cannot determine working directory"))?;
            std::env::set_current_dir(&target)
                .map_err(|_| EvalError::TypeError("cannot change working directory"))?;
            Ok(heap.alloc(RObject::String(vec![
                interner.intern_string(&previous.to_string_lossy()),
            ])))
        }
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
        COMPUTE_RESTARTS => {
            let mut objects: Vec<ValueId> = heap
                .conditions
                .restart_stack
                .iter()
                .rev()
                .map(|entry| entry.object)
                .collect();
            objects.push(conditions::abort_restart(heap, interner)?);
            Ok(heap.alloc(RObject::List(objects)))
        }
        IS_RESTART => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let inherits_restart = get_attrib(heap, interner, operands[0], "class")
                .map(|c| string_vec(heap, interner, c).iter().any(|s| s == "restart"))
                .unwrap_or(false);
            Ok(heap.alloc(RObject::Logical(vec![if inherits_restart { 1 } else { 0 }])))
        }
        RESTART_DESCRIPTION => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let Some(text) = restart_field_string(heap, interner, operands[0], "description")
            else {
                return Ok(ValueId::NIL);
            };
            Ok(heap.alloc(RObject::String(vec![interner.intern_string(&text)])))
        }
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
        SAVE_RDS => save_rds_primitive(heap, interner, args, caller_env),
        READ_RDS => read_rds_primitive(heap, interner, args, caller_env),
        TOUPPER | TOLOWER => case_transform_primitive(heap, interner, id, args, caller_env),
        CHARTR => chartr_primitive(heap, interner, args, caller_env),
        TRIMWS => trimws_primitive(heap, interner, args, caller_env),
        TABULATE => tabulate_primitive(heap, interner, args, caller_env),
        SYSTEM2 => system2_primitive(heap, interner, args, caller_env),
        LENGTHS => lengths_primitive(heap, interner, args, caller_env),
        SPLIT => split_primitive(heap, interner, args, caller_env),
        SWITCH => switch_primitive(heap, interner, args, caller_env),
        SUPPRESS_MESSAGES => {
            // Suppression is a depth counter on the heap — message() reads
            // it at emission time exactly as GNU's diversion check.
            // Suppression is a depth counter on the heap.
            heap.conditions.message_suppressed += 1;
            let operands = eval_args(heap, interner, args, caller_env, 1);
            heap.conditions.message_suppressed -= 1;
            operands.map(|v| v[0])
        }
        STRWRAP => strwrap_primitive(heap, interner, args, caller_env),
        XTFRM => xtfrm_primitive(heap, interner, args, caller_env),
        CACHE_CLASS => {
            // GNU's cache_class: store extendsForS3(classDef) for S3 UseMethod
            // and .class2 dispatch on S4 instances, returning the second arg.
            let operands = eval_args(heap, interner, args, caller_env, 2)?;
            if let Some(class_name) = string_operand(heap, interner, operands[0]) {
                if operands[1] == ValueId::NIL {
                    heap.eval.s4_s3_extends.remove(&class_name);
                } else {
                    let extends = string_vec(heap, interner, operands[1]);
                    if !extends.is_empty() {
                        heap.eval.s4_s3_extends.insert(class_name, extends);
                    }
                }
            }
            Ok(operands[1])
        }
        STARTSWITH | ENDSWITH => startsendswith_primitive(heap, interner, id, args, caller_env),
        SINGLE => single_primitive(heap, interner, args, caller_env),
        SINK => sink_primitive(heap, interner, args, caller_env),
        SINK_NUMBER => connections::sink_number(heap, interner, args, caller_env),
        SORT_LIST => sort_list_primitive(heap, interner, args, caller_env),
        SOURCE => source_primitive(heap, interner, args, caller_env, false),
        SYS_SOURCE => source_primitive(heap, interner, args, caller_env, true),
        SIGN => sign_primitive(heap, interner, args, caller_env),
        SEQ_ALONG => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            // GNU's do_seq_along DispatchOrEval lattice exactly: a classed
            // along.with argument first offers itself to length.<class> and
            // length.default; only the methodless fallthrough measures the
            // underlying object directly.
            let len = if let Some(dispatched) = try_method_dispatch_evaluated(
                heap, interner, "length", args, &operands, caller_env,
            )? {
                let (len, warning_msg): (i32, Option<&'static str>) = match heap.object(dispatched)
                {
                    Some(RObject::Raw(values)) => {
                        (values.first().copied().unwrap_or(0) as i32, None)
                    }
                    Some(RObject::Logical(values)) | Some(RObject::Integer(values)) => (
                        values
                            .first()
                            .copied()
                            .unwrap_or(r_core::object::NA_INTEGER),
                        None,
                    ),
                    Some(RObject::Real(values)) => match values.first().copied() {
                        None => (r_core::object::NA_INTEGER, None),
                        Some(x) if x.is_nan() => (r_core::object::NA_INTEGER, None),
                        Some(x)
                            if x.is_infinite() || x > i32::MAX as f64 || x <= i32::MIN as f64 =>
                        {
                            (
                                r_core::object::NA_INTEGER,
                                Some("NAs introduced by coercion to integer range"),
                            )
                        }
                        Some(x) => (x.trunc() as i32, None),
                    },
                    Some(RObject::Complex(values)) => match values.first().copied() {
                        None => (r_core::object::NA_INTEGER, None),
                        Some(z) if z.r.is_nan() || z.i.is_nan() => {
                            (r_core::object::NA_INTEGER, None)
                        }
                        Some(z)
                            if z.r.is_infinite()
                                || z.r > i32::MAX as f64
                                || z.r <= i32::MIN as f64 =>
                        {
                            (
                                r_core::object::NA_INTEGER,
                                Some("NAs introduced by coercion to integer range"),
                            )
                        }
                        Some(z) if z.i != 0.0 => (
                            z.r.trunc() as i32,
                            Some("imaginary parts discarded in coercion"),
                        ),
                        Some(z) => (z.r.trunc() as i32, None),
                    },
                    Some(RObject::String(values)) => match values.first().copied() {
                        None => (r_core::object::NA_INTEGER, None),
                        Some(id) if interner.string_bytes(id) == b"\0NA" => {
                            (r_core::object::NA_INTEGER, None)
                        }
                        Some(id) => match parse_gnu_double(interner.string_text(id)) {
                            None => (
                                r_core::object::NA_INTEGER,
                                Some("NAs introduced by coercion"),
                            ),
                            Some(x) if x.is_nan() => (
                                r_core::object::NA_INTEGER,
                                Some("NAs introduced by coercion"),
                            ),
                            Some(x)
                                if x.is_infinite()
                                    || x > i32::MAX as f64
                                    || x <= i32::MIN as f64 =>
                            {
                                (
                                    r_core::object::NA_INTEGER,
                                    Some("NAs introduced by coercion to integer range"),
                                )
                            }
                            Some(x) => (x.trunc() as i32, None),
                        },
                    },
                    _ => (r_core::object::NA_INTEGER, None),
                };
                if let Some(msg) = warning_msg {
                    signal_warning(heap, interner, msg, caller_env)?;
                }
                len
            } else {
                match heap.object(operands[0]) {
                    Some(RObject::Pairlist { .. }) => raw_args(heap, operands[0]).len() as i32,
                    Some(RObject::Language { cdr, .. }) => (1 + raw_args(heap, *cdr).len()) as i32,
                    Some(RObject::Environment { frame, .. }) => match frame {
                        r_core::object::EnvFrame::Empty => 0,
                        r_core::object::EnvFrame::Single(_) => 1,
                        r_core::object::EnvFrame::List(bindings) => {
                            bindings.as_slice().len() as i32
                        }
                        r_core::object::EnvFrame::Hash(map) => map.entries().count() as i32,
                    },
                    Some(
                        RObject::Symbol { .. }
                        | RObject::Closure { .. }
                        | RObject::Primitive(_)
                        | RObject::External(_)
                        | RObject::WeakRef { .. }
                        | RObject::S4Object,
                    ) => 1,
                    _ => vector_length(heap, operands[0]).unwrap_or(0) as i32,
                }
            };
            let sequence = if len == 0 {
                r_core::altrep::CompactSeq::new(0, 1, 1)
            } else if len != r_core::object::NA_INTEGER {
                r_core::altrep::CompactSeq::int_range(1, len)
            } else {
                None
            };
            let Some(sequence) = sequence else {
                return Err(EvalError::TypeError("result would be too long a vector").into());
            };
            heap.alloc_integer_sequence(sequence).map_err(RSignal::from)
        }
        SEQ_INT => seq_int_primitive(heap, interner, args, caller_env),
        SCAN => scan_primitive(heap, interner, args, caller_env),
        RANGE_FN => range_primitive(heap, interner, args, caller_env),
        PMIN | PMAX => pminmax_primitive(heap, interner, id, args, caller_env),
        PMATCH => pmatch_primitive(heap, interner, args, caller_env),
        PROP_TABLE => prop_table_primitive(heap, interner, args, caller_env),
        ROW_FN | COL_FN => rowcol_primitive(heap, interner, id, args, caller_env),
        RELEVEL => relevel_primitive(heap, interner, args, caller_env),
        SEARCHPATHS => {
            let genv = {
                let sym = interner.intern_symbol(".GlobalEnv");
                match r_core::env::lookup(heap, caller_env, sym) {
                    Some((_, binding)) => binding.value,
                    None => caller_env,
                }
            };
            let names = search_path_names(heap, interner, genv);
            let interned: Vec<_> = names.iter().map(|n| interner.intern_string(n)).collect();
            Ok(heap.alloc(RObject::String(interned)))
        }
        PATH_EXPAND => path_expand_primitive(heap, interner, args, caller_env),
        PCRE_CONFIG => pcre_config_primitive(heap, interner),
        RAWTOCHAR => rawtochar_primitive(heap, interner, args, caller_env),
        PTUKEY => ptukey_primitive(heap, interner, args, caller_env),
        COMPLEX_CTOR => complex_ctor(heap, interner, args, caller_env),
        AS_COMPLEX => {
            let probe = dispatch_or_eval_probe(heap, interner, "as.complex", args, caller_env)?;
            if let Some(dispatched) = probe.dispatched {
                return Ok(dispatched);
            }
            let operands = eval_args(heap, interner, probe.promised_args, caller_env, 1)?;
            if let Some(dispatched) = s4::dispatch_primitive(
                heap,
                interner,
                AS_COMPLEX,
                operands[0],
                probe.promised_args,
                caller_env,
            )? {
                return Ok(dispatched);
            }
            if let Some(result) = coercion::same_atomic(heap, operands[0], "complex") {
                return result;
            }
            coercion::coerce_complex(heap, interner, operands[0], caller_env)
        }
        RE_C | IM_C | MOD_C | ARG_C => {
            arithmetic::re_c_builtin(heap, interner, id, args, caller_env)
        }
        CONJ_C => arithmetic::conj_c_builtin(heap, interner, args, caller_env),
        IS_COMPLEX => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let yes = matches!(heap.object(operands[0]), Some(RObject::Complex(_)));
            Ok(heap.alloc(RObject::Logical(vec![yes as i32])))
        }
        IS_RAW => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let yes = matches!(heap.object(operands[0]), Some(RObject::Raw(_)));
            Ok(heap.alloc(RObject::Logical(vec![yes as i32])))
        }
        AS_RAW => coercion::as_raw_builtin(heap, interner, args, caller_env),
        MODE_FN | STORAGE_MODE => types::mode_builtin(heap, interner, id, args, caller_env),
        EXPRESSION_FN => evaluation::expression_builtin(heap, interner, args),
        PARSE_FN => parse_primitive(heap, interner, args, caller_env),
        CONDITION_CALL => {
            // conditionCall reads the call slot of the condition exactly
            // as GNU — the second element of the named-list shape the
            // runtime constructs, NULL when the error carried no call.
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            match heap.object(operands[0]) {
                Some(RObject::List(items)) if items.len() >= 2 => Ok(items[1]),
                _ => Ok(ValueId::NIL),
            }
        }
        EXTERNAL_GRAPHICS => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            if let Some(registration) = native_registration_of(heap, operands[0])
                && registration.package == "graphics"
                && matches!(registration.symbol, "C_convertX" | "C_convertY")
            {
                let (_, rest, _) = pairlist_parts(heap, args).expect("routine argument evaluated");
                return r_graphics::grconvert_external(
                    heap,
                    interner,
                    rest,
                    caller_env,
                    registration.symbol == "C_convertX",
                );
            }
            if let Some(registration) = native_registration_of(heap, operands[0])
                && registration.package == "graphics"
                && matches!(registration.symbol, "C_strWidth" | "C_strHeight")
            {
                let (_, rest, _) = pairlist_parts(heap, args).expect("routine argument evaluated");
                // The five leading arguments are positional in GNU's external
                // interface; `family` arrives through the trailing dots as a
                // tagged graphics parameter.  Preserve that tag instead of
                // truncating the external argument window.
                let roots = heap.eval.eval_roots.frame();
                roots.protect(rest);
                roots.protect(caller_env);
                let mut operands = Vec::new();
                let mut family = None;
                let mut cursor = rest;
                while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
                    if car == ValueId::MISSING {
                        break;
                    }
                    let evaluated = eval(heap, interner, car, caller_env)?;
                    let value = force_if_promise(heap, interner, evaluated)?;
                    roots.protect(value);
                    let tagged_family = matches!(heap.object(tag), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "family");
                    if tagged_family {
                        family = Some(value);
                    } else if operands.len() < 5 {
                        operands.push(value);
                    }
                    if cdr == ValueId::NIL {
                        break;
                    }
                    cursor = cdr;
                }
                if operands.len() != 5 {
                    return Err(RSignal::Error(EvalError::UnsupportedForm(
                        "wrong argument count",
                    )));
                }
                operands[0] =
                    roots.protect(coercion::graphics_annotation(heap, interner, operands[0])?);
                return r_graphics::text_extent_with_family(
                    heap,
                    interner,
                    &operands,
                    family,
                    registration.symbol == "C_strWidth",
                );
            }
            if let Some(registration) = native_registration_of(heap, operands[0])
                && registration.package == "graphics"
                && registration.symbol == "C_contour"
            {
                let (_, rest, _) = pairlist_parts(heap, args).expect("routine argument evaluated");
                return contour_external_graphics(heap, interner, rest, caller_env);
            }
            if let Some(registration) = native_registration_of(heap, operands[0])
                && registration.package == "graphics"
                && matches!(
                    registration.symbol,
                    "C_filledcontour" | "C_image" | "C_plotXY"
                )
            {
                let (_, rest, _) = pairlist_parts(heap, args).expect("routine argument evaluated");
                return surface::draw(heap, interner, rest, caller_env, registration.symbol);
            }
            if let Some(registration) = native_registration_of(heap, operands[0])
                && registration.package == "graphics"
                && registration.symbol == "C_persp"
            {
                let (_, rest, _) = pairlist_parts(heap, args).expect("routine argument evaluated");
                return surface::perspective::draw(heap, interner, rest, caller_env);
            }
            if let Some(registration) = native_registration_of(heap, operands[0]) {
                let (_, rest, _) = pairlist_parts(heap, args).expect("routine argument evaluated");
                let roots = heap.eval.eval_roots.frame();
                let values = r_core::prim::eval_args_up_to_rooted(
                    heap,
                    interner,
                    rest,
                    caller_env,
                    usize::MAX,
                    &roots,
                )?;
                if registration.package == "graphics" {
                    return layers::draw(
                        heap,
                        interner,
                        registration.symbol,
                        &values,
                        rest,
                        caller_env,
                    );
                }
                return Err(EvalError::Condition(format!(
                    "registered native routine {}::{} is not wired",
                    registration.package, registration.symbol
                ))
                .into());
            }
            let name = string_operand(heap, interner, operands[0])
                .unwrap_or_else(|| "unknown".to_string());
            Err(RSignal::Error(EvalError::Condition(format!(
                "'{name}' not in load table"
            ))))
        }
        IS_GENERIC => {
            // No S4 generic can exist in the runtime yet — setGeneric and
            // the methods metadata machinery are unimplemented — so the
            // honest answer for every object is FALSE exactly as GNU
            // answers for non-generics. When generic registration lands
            // this upgrades to inspect the methods metadata. GNU places
            // isGeneric in the methods namespace; the pure world's base
            // placement is invisible to search-path lookup but visible
            // to methods:: qualification — the documented placement gap.
            let _ = eval_args(heap, interner, args, caller_env, 1)?;
            Ok(heap.alloc(RObject::Logical(vec![0])))
        }
        PUSH_BACK_LENGTH => {
            connections::push_back_length_internal(heap, interner, args, caller_env)
        }
        LOCAL_FN => r_core::apply::local_form(heap, interner, args, caller_env),
        EVAL_FN => evaluation::eval_builtin(heap, interner, args, caller_env),
        EXEC => evaluation::exec_builtin(heap, interner, args, caller_env),
        TAILCALL => evaluation::tailcall_builtin(heap, interner, args, caller_env),
        LAZYLOADDBFETCH => evaluation::lazyloaddbfetch_builtin(heap, interner, args, caller_env),
        IS_METHODS_DISPATCH_ON => {
            // GNU's methods-dispatch switch answers the prior state and
            // updates only when onOff is non-NULL.
            let raw = raw_args(heap, args);
            let value = if let Some(expr) = raw.first().copied() {
                let evaluated = eval(heap, interner, expr, caller_env)?;
                force_if_promise(heap, interner, evaluated)?
            } else {
                ValueId::NIL
            };
            let prior = !heap.eval.methods_dispatch_disabled;
            if value != ValueId::NIL {
                heap.eval.methods_dispatch_disabled = !gnu_boolean_scalar(heap, interner, value)?;
            }
            Ok(heap.alloc(RObject::Logical(vec![i32::from(prior)])))
        }
        DEPARSE1 => {
            let result = printing::deparse1_builtin(heap, interner, args, caller_env)?;
            serialization::maybe_warn_deparse_incomplete(heap, interner, args, caller_env)?;
            Ok(result)
        }
        DPUT => serialization::dput_builtin(heap, interner, args, caller_env),
        DGET => serialization::dget_builtin(heap, interner, args, caller_env),
        SUBSTITUTE_FN => substitute_primitive(heap, interner, args, caller_env),
        IS_NUMERIC_FN | IS_INTEGER_FN | IS_DOUBLE_FN | IS_LOGICAL_FN | IS_CHARACTER_FN => {
            types::is_numeric_builtin(heap, interner, id, args, caller_env)
        }
        INHERITS => types::inherits_builtin(heap, interner, args, caller_env),
        GREGEXPR => gregexpr_primitive(heap, interner, args, caller_env),
        GSUB | SUB_FN => gsub_primitive(heap, interner, id, args, caller_env),
        ARGS => evaluation::args_builtin(heap, interner, args, caller_env),
        FORMALS => evaluation::formals_builtin(heap, interner, args, caller_env),
        OPTIONS_FN => options_primitive(heap, interner, args, caller_env),
        GET_OPTION => options::get_option_builtin(heap, interner, args, caller_env),
        CBIND | RBIND => bind_primitive(heap, interner, id, args, caller_env),
        XTABS => xtabs_primitive(heap, interner, args, caller_env),
        FORMAT => printing::format_builtin(heap, interner, args, caller_env),
        IS_ARRAY => {
            let probe = dispatch_or_eval_probe(heap, interner, "is.array", args, caller_env)?;
            if let Some(dispatched) = probe.dispatched {
                return Ok(dispatched);
            }
            let operands = eval_args(heap, interner, probe.promised_args, caller_env, 1)?;
            let is = get_attrib(heap, interner, operands[0], "dim").is_some();
            Ok(heap.alloc(RObject::Logical(vec![if is { 1 } else { 0 }])))
        }
        IS_LIST => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            let is = !heap.is_dots(operands[0])
                && matches!(
                    heap.object(operands[0]),
                    Some(RObject::List(_) | RObject::Pairlist { .. })
                );
            Ok(heap.alloc(RObject::Logical(vec![if is { 1 } else { 0 }])))
        }
        GREPL => grep_primitive(heap, interner, args, caller_env, true),
        GREP => grep_primitive(heap, interner, args, caller_env, false),
        GREPRAW => regex::grep_raw_primitive(heap, interner, args, caller_env),
        REGEXPR => regexpr_primitive(heap, interner, args, caller_env),
        TEMPDIR => {
            let temp = system::temporary_directory(heap)
                .map_err(|_| EvalError::TypeError("cannot create temporary directory"))?;
            let text = interner.intern_string(&temp);
            Ok(heap.alloc(RObject::String(vec![text])))
        }
        DIMNAMES => attrib_getter(heap, interner, args, caller_env, "dimnames"),
        DIMNAMES_ASSIGN => attrib_replacement(heap, interner, args, caller_env, "dimnames"),
        CLASS => class_getter(heap, interner, args, caller_env),
        CLASS_ASSIGN => attrib_replacement(heap, interner, args, caller_env, "class"),
        ROWNAMES => rowcolnames(heap, interner, args, caller_env, true),
        ROWNAMES_ASSIGN => rowcolnames_assign(heap, interner, args, caller_env, true),
        COLNAMES => rowcolnames(heap, interner, args, caller_env, false),
        COLNAMES_ASSIGN => rowcolnames_assign(heap, interner, args, caller_env, false),
        CHARACTER_CTOR => {
            let operands = eval_args(heap, interner, args, caller_env, 1).unwrap_or_default();
            let length = match operands.first().and_then(|v| heap.object(*v)) {
                Some(RObject::Real(v)) if !v.is_empty() => v[0] as usize,
                Some(RObject::Integer(v)) if !v.is_empty() => v[0] as usize,
                _ => 0,
            };
            heap.check_allocation(length, 8)?;
            let empty = interner.intern_string("");
            Ok(heap.alloc(RObject::String(vec![empty; length])))
        }
        CONDITION_MESSAGE => {
            conditions::condition_message_builtin(heap, interner, args, caller_env)
        }
        MATRIX => matrix_primitive(heap, interner, args, caller_env),
        DIM => {
            let probe = dispatch_or_eval_probe(heap, interner, "dim", args, caller_env)?;
            if let Some(dispatched) = probe.dispatched {
                return Ok(dispatched);
            }
            let operands = eval_args(heap, interner, probe.promised_args, caller_env, 1)?;
            if let Some(dispatched) = s4::dispatch_primitive(
                heap,
                interner,
                DIM,
                operands[0],
                probe.promised_args,
                caller_env,
            )? {
                return Ok(dispatched);
            }
            // data.frames synthesize dim from the column shape exactly as
            // GNU's implicit dims.
            if let Some((nr, nc)) = data_frame_shape(heap, interner, operands[0]) {
                return Ok(heap.alloc(RObject::Integer(vec![nr as i32, nc as i32])));
            }
            match get_attrib(heap, interner, operands[0], "dim") {
                Some(dim) => Ok(dim),
                None => Ok(ValueId::NIL),
            }
        }
        NROW | NCOL => matrix::nrow_builtin(heap, interner, id, args, caller_env),
        PASTE => paste_primitive(heap, interner, args, caller_env, " "),
        PASTE0 => paste_primitive(heap, interner, args, caller_env, ""),
        NCHAR => nchar_primitive(heap, interner, args, caller_env),
        PRINT => printing::print_builtin(heap, interner, args, caller_env),
        LIST => vectors::list_builtin(heap, interner, args, caller_env),
        SQRT | EXP | ABS | FLOOR | CEILING | TRUNC | EXPM1 | LOG1P | ACOSH | ASINH | ATANH
        | COSPI | SINPI | TANPI => math_unary(heap, interner, id, args, caller_env),
        LOG => arithmetic::log_builtin(heap, interner, id, args, caller_env),
        _ => Err(EvalError::UnsupportedForm("unregistered primitive").into()),
    }
}

// ---------------------------------------------------------------------------
// GNU stats FFT/filter registered native adapters
// ---------------------------------------------------------------------------

// Binary comparisons with GNU elementwise semantics: numeric coercion,
// recycling, logical results.

/// Load a namespace without attaching it. Registered namespaces return the
/// identical environment every time; dormant baked namespaces re-enter the
/// user-visible loaded registry with their predecoded identity intact; and
/// filesystem source packages load through the documented synthetic path.
/// .onLoad hooks remain deferred conversion work rather than being silently
/// invented here.
pub fn load_namespace_impl(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    pkg_name: &str,
) -> Result<ValueId, RSignal> {
    if let Some(namespace) = heap.packages.package_registry.get(pkg_name).copied() {
        return Ok(namespace);
    }
    if let Some(namespace) = heap
        .packages
        .namespace_runtime
        .get(pkg_name)
        .and_then(|runtime| runtime.namespace_env)
    {
        heap.register_loaded_namespace(pkg_name, namespace);
        packages::register_deferred_methods(heap, interner, pkg_name)?;
        return Ok(namespace);
    }
    if pkg_name == "grid" {
        let namespace = crate::packages::load_grid_namespace(heap, interner)?;
        packages::register_deferred_methods(heap, interner, pkg_name)?;
        return Ok(namespace);
    }
    if pkg_name == "parallel" {
        let namespace = crate::packages::load_parallel_namespace(heap, interner)?;
        packages::register_deferred_methods(heap, interner, pkg_name)?;
        return Ok(namespace);
    }
    load_source_package(heap, interner, pkg_name)
}

/// Wrapper around `seq_primitive` that attributes unattributed default-method
/// errors to `seq.default(...)` matching GNU's `UseMethod("seq")` dispatch.
fn seq_primitive_attributed(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let result = seq_primitive(heap, interner, args, caller_env);
    if matches!(result, Err(RSignal::Error(_)))
        && heap.conditions.error_call == ValueId::NIL
        && let Some(RObject::Language { car, .. }) = heap.object(heap.eval.primitive_call)
        && let Some(RObject::Symbol { name, .. }) = heap.object(*car)
        && interner.symbol_name(*name) == "seq"
    {
        let call = r_core::eval::rewrite_call_head(
            heap,
            interner,
            heap.eval.primitive_call,
            "seq.default",
        );
        r_core::eval::set_error_call(heap, interner, call);
    }
    result
}
