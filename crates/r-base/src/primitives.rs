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
mod latex;
mod model;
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
mod dispatch_tables;
pub use dispatch::{
    bind_ops_generic, boxplot_generic, class_vector, dispatch_or_eval_probe, first_frame_value,
    implicit_class_vector, lines_generic, nextmethod_primitive, ops_generic_name, plot_generic,
    points_generic, s3_apply, try_method_dispatch, try_method_dispatch_evaluated,
    usemethod_primitive,
};
use dispatch::{eval_ops_method_call, lookup_method_function_in_chain, s3_apply_args};

mod environment;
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

mod fourier;
mod htest_native;
mod port_native;
mod stats_direct;
pub use fourier::{fft_c_primitive, fft_primitive};
mod stats_native;
pub use stats_native::{
    arima_like_primitive, bincode_primitive, getq0_primitive, kalman_fore_primitive,
    kalman_like_primitive, kalman_smooth_primitive, legacy_stats_closure, pansari_primitive,
    polyroot_primitive, rowsum_df_primitive, rowsum_matrix_primitive, stl_fit_primitive,
};
use stats_native::{
    named_list_element, scalar_numeric_value, strict_integer_vector, strict_real_vector,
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
use subset::{parse_diag_dim, prepare_first_operand};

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
pub use r_core::prim::*;
pub use r_graphics::*;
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
    ABBREVIATE, ABLINE_FN, ABS, ACOS, ACOSH, ADD, ADDNA, AGGREGATE, AGREP, AGREPL, ALIST, ALL, AND,
    ANY, ANYDUPLICATED, ANYNA, APERM, APPLY, ARG_C, ARGS, ARIMA_LIKE, ARIMA0_EVAL, ARRAY,
    ARROWS_FN, AS_CALL, AS_CHARACTER, AS_COMPLEX, AS_DATA_FRAME, AS_ENVIRONMENT, AS_FACTOR,
    AS_INTEGER, AS_LIST, AS_LOGICAL, AS_MATRIX, AS_NAME, AS_NUMERIC, AS_ORDERED, AS_PAIRLIST,
    AS_POSIXCT, AS_POSIXLT, AS_RAW, AS_VECTOR, ASIN, ASINH, ASNAMESPACE, ASPLIT, ASSIGN, ASSIGN_FN,
    AT_ASSIGN, AT_OP, ATAN, ATAN2, ATANH, ATTACH, ATTR, ATTR_ASSIGN, ATTRIBUTES, ATTRIBUTES_ASSIGN,
    AVE, AXIS_FN, BACKSOLVE, BARPLOT, BASEENV, BASENAME, BESSEL_I, BESSEL_J, BESSEL_K, BESSEL_Y,
    BETA, BINDING_IS_ACTIVE, BINDING_IS_LOCKED, BINDTEXTDOMAIN, BODY_FN, BOX_FN, BOXPLOT,
    BOXPLOT_STATS, BRACE, BREAK, BROWSER_FN, BUILTINS, BZFILE, C_PKG_DEP_SCAN, CACHE_CLASS,
    CALL_FN, CAPABILITIES, CAPTURE_OUTPUT, CAT, CBIND, CEILING, CHAR_TO_RAW, CHARACTER_CTOR,
    CHAREXPAND, CHARMATCH, CHARTR, CHOOSE, CLASS, CLASS_ASSIGN, CLOSE_FN, CM_COLORS, COL_FN,
    COLMEANS, COLNAMES, COLNAMES_ASSIGN, COLON, COLORS_FN, COLOURS_FN, COLSUMS, COMMENT_ASSIGN,
    COMMENT_FN, COMPLETE_CASES, COMPLEX_CTOR, COMPUTE_RESTARTS, CONCAT, CONJ_C, COR_FN, COS, COSH,
    COSPI, CROSSPROD, CSTACK_INFO, CUMMAX, CUMMIN, CUMPROD, CUMSUM, CUMVAR, CURVE_FN, CUT, DATA_FN,
    DATA_FRAME, DATAMATRIX, DATE_FN, DBETA, DBINOM, DCAUCHY, DCHISQ, DECLARE, DENSITY_FN, DEPARSE1,
    DETACH, DEV_CUR, DEV_LIST, DEV_NEXT, DEV_OFF, DEV_PREV, DEV_SET, DEXP, DF, DGAMMA, DGEOM, DGET,
    DIAG, DIFF, DIGAMMA, DIM, DIM_ASSIGN, DIMNAMES, DIMNAMES_ASSIGN, DIR_CREATE, DIR_EXISTS,
    DIRNAME, DIV, DNBINOM, DNORM, DO_CALL, DOLLAR, DOLLAR_ASSIGN, DOT_C, DOT_CALL, DOT_CLASS2,
    DOT_EXTERNAL, DOT_EXTERNAL2, DOT_FORTRAN, DOT_SUBSET, DOT_SUBSET2, DOTCHART, DOTS_ELT,
    DOTS_LENGTH, DOTS_NAMES, DPOIS, DPUT, DROP_FN, DROPLEVELS, DT, DUNIF, DUPLICATED, DWEIBULL,
    EIGEN_GENERAL, EMPTYENV, ENC2NATIVE, ENC2UTF8, ENCODING_ASSIGN, ENCODING_FN, ENDSWITH,
    ENV_IS_LOCKED, ENV2LIST, ENVIRONMENT, ENVIRONMENT_ASSIGN, ENVIRONMENT_NAME, EQ, EVAL_FN, EXEC,
    EXISTS, EXP, EXPAND_GRID, EXPM1, EXPRESSION_FN, EXTERNAL_GRAPHICS, EXTRACT, EXTSOFTVERSION,
    FACTOR, FACTORIAL, FFT, FFT_C, FILE_ACCESS, FILE_APPEND, FILE_COPY, FILE_CREATE, FILE_EXISTS,
    FILE_FN, FILE_INFO, FILE_LINK, FILE_PATH, FILE_REMOVE, FILE_RENAME, FILE_SYMLINK, FILTER_FN,
    FIND_FN, FIND_PACKAGE, FIND_RESTART, FINDINTERVAL, FIVENUM, FLOOR, FLUSH_FN, FOR, FORCEANDCALL,
    FORMALS, FORMAT, FORMAT_DF, FORMAT_INFO, FORMATC, FUNCTION, GAMMAFN, GC_FN, GC_TIME, GCINFO,
    GCTORTURE, GCTORTURE2, GE, GET, GET_OPTION, GET_RVERSION, GETERRMESSAGE, GETQ0, GETTEXT, GETWD,
    GL, GLOBALENV, GRAY_FN, GREGEXPR, GREP, GREPL, GREPRAW, GREY_FN, GRID_FN, GSUB, GT, GZCON,
    GZFILE, HEAD_FN, HEAT_COLORS, HIST, HSV_FN, ICONV, IDENTICAL, IDENTITY_FN, IDIV, IF, IFELSE,
    IM_C, IN, INHERITS, INTEGER_CTOR, INTERACTION, INTERACTIVE, INTERNAL, INTERRUPTS_SUSPENDED,
    INTERSECT, INTTOUTF8, INVISIBLE, INVOKE_RESTART, IQR_FN, IS_ARRAY, IS_ATOMIC, IS_CALL,
    IS_CHARACTER_FN, IS_COMPLEX, IS_DATA_FRAME, IS_DOUBLE_FN, IS_ENVIRONMENT, IS_EXPRESSION,
    IS_FACTOR, IS_FINITE, IS_FUNCTION, IS_GENERIC, IS_INFINITE, IS_INTEGER_FN, IS_LANGUAGE,
    IS_LIST, IS_LOADED, IS_LOGICAL_FN, IS_MATRIX, IS_METHODS_DISPATCH_ON, IS_NA, IS_NAN, IS_NULL,
    IS_NUMERIC_FN, IS_OBJECT, IS_ORDERED, IS_PAIRLIST, IS_PRIMITIVE, IS_RAW, IS_RECURSIVE,
    IS_RESTART, IS_S4, IS_S4_TEST, IS_SINGLE, IS_SYMBOL, IS_TRUE, IS_UNSORTED, IS_VECTOR, ISOPEN,
    KALMAN_FORE, KALMAN_LIKE, KALMAN_SMOOTH, L10N_INFO, LAPPLY, LAYOUT, LAZYLOADDBFETCH, LBETA,
    LBFGSB_FIT, LCHOOSE, LE, LENGTH, LENGTH_ASSIGN, LENGTHS, LEVELS, LEVELS_ASSIGN, LFACTORIAL,
    LGAMMAFN, LIB_PATHS, LIBRARY, LINES_FN, LIST, LIST_DIRS, LIST_FILES, LIST2ENV, LOAD, LOCAL_FN,
    LOCK_BINDING, LOCK_ENVIRONMENT, LOESS_FN, LOG, LOG1P, LOG2, LOG10, LOGICAL_CTOR, LOGLIN_FIT,
    LS, LT, MAD, MAKE_ACTIVE_BINDING, MAKE_NAMES, MAKE_UNIQUE, MAPPLY, MATCH, MATCHARG, MATCHCALL,
    MATPLOT, MATRIX, MATRIX_MULT, MAX, MAXCOL, MEAN, MEDIAN, MEM_COMPRESS, MEM_DECOMPRESS,
    MEMORY_PROFILE, MERGE_DF, MESSAGE_FN, METHODS, MIN, MISSING_FN, MOD, MOD_C, MODE_FN, MTEXT,
    MUL, NA_EXCLUDE, NA_OMIT, NAMES, NAMES_ASSIGN, NARGS, NCHAR, NCOL, NCOL_FN, NE, NEW_ENV,
    NEW_S4, NEXT, NEXTMETHOD, NGETTEXT, NLM_FIT, NORMALIZE_PATH, NOT, NROW, NROW_FN, NS_GET,
    NS_GET3, NUMERIC, NZCHAR, OLDCLASS, OLDCLASS_ASSIGN, OLSONNAMES, ON_EXIT, OPTIONS_FN, OR,
    ORDER_FN, ORDERED_FN, PAIRLIST_CTOR, PALETTE_FN, PANSARI, PAR, PAREN, PARENT_ENV,
    PARENT_ENV_SET, PARENT_FRAME, PARSE_FN, PASTE, PASTE0, PATH_EXPAND, PBETA, PBINOM, PCAUCHY,
    PCHISQ, PCRE_CONFIG, PDF_FN, PEXP, PF, PGAMMA, PGEOM, PIE_FN, PIPE_FN, PLOT_FN, PLOT_NEW,
    PLOT_WINDOW, PMATCH, PMAX, PMIN, PNBINOM, PNG_FN, PNORM, POINTS_FN, POLYGON_FN, POLYROOT,
    POS_TO_ENV, POSTSCRIPT_FN, POW, PPOIS, PREDICT_FN, PRETTY_FN, PRETTYNUM, PRIMITIVE_FN,
    PRIMTRACE, PRIMUNTRACE, PRINT, PRINT_DEFERRED_WARNINGS, PROC_TIME, PROD, PROP_TABLE, PSIGAMMA,
    PSORT, PT, PTUKEY, PUNIF, PUSH_BACK_LENGTH, PWEIBULL, QBETA, QBINOM, QCAUCHY, QCHISQ, QEXP, QF,
    QGAMMA, QGEOM, QNBINOM, QNORM, QPOIS, QR_APPLY, QR_FACTOR, QSORT, QT, QUANTILE, QUNIF, QUOTE,
    QWEIBULL, R_VERSION_FN, R2DTABLE, RADIXSORT, RAINBOW, RANGE_FN, RANK_FN, RASTER_IMAGE,
    RAW_CTOR, RAWCONNECTION, RAWCONNECTION_VALUE, RAWTOCHAR, RBETA, RBIND, RBINOM, RCAUCHY, RCHISQ,
    RE_C, READ_RDS, READBIN, READCHAR, READLINES, RECT_FN, REG_FINALIZER, REGEXEC, REGEXPR,
    RELEVEL, REP, REP_INT, REP_LEN, REPEAT, REQUIRE, RESTART_DESCRIPTION, RETRACEMEM, RETURN, REV,
    REXP, RF_DIST, RGAMMA, RGB_FN, RGB2HSV, RGEOM, RHYPER, RLNORM, RLOGIS, RM, RNBINOM, RNGKIND,
    RNORM, ROUND, ROW_FN, ROW_NAMES, ROW_NAMES_SET, ROWMEANS, ROWNAMES, ROWNAMES_ASSIGN, ROWSUMS,
    RPOIS, RPORT_ATTACHNAMESPACE, RPORT_ISNAMESPACELOADED, RPORT_LOADEDNAMESPACES,
    RPORT_LOADNAMESPACE, RPORT_PACKAGE_VERSION, RSMIRNOV, RT, RUG_FN, RUNIF, RWEIBULL, SAMPLE,
    SAMPLE_INT, SAVE, SAVE_RDS, SCAN, SD, SEARCH_FN, SEARCHPATHS, SEGMENTS_FN, SEQ, SEQ_ALONG,
    SEQ_INT, SEQ_LEN, SEQUENCE, SERIALIZE, SET_SEED, SETCLASS, SETDIFF, SETEQUAL, SETERRMESSAGE,
    SETNAMES, SETWD, SHORT_AND, SHORT_OR, SIGN, SIGNIF, SIN, SINGLE, SINH, SINK, SINK_NUMBER,
    SINPI, SLOT, SLOTNAMES, SOLVE_FN, SORT, SORT_LIST, SORTED_FPASS, SOURCE, SPLINE_EVAL,
    SPLINE_FIT, SPLIT, SPRINTF, SQRT, STANDARDGENERIC, STARTSWITH, STDERR_CONN, STDIN_CONN,
    STDOUT_CONN, STEM, STL_FIT, STOP, STOPIFNOT, STORAGE_MODE, STORAGE_MODE_ASSIGN, STRIPCHART,
    STRPTIME, STRSPLIT, STRWRAP, SUB, SUB_FN, SUBSET, SUBSET_ASSIGN, SUBSET2_ASSIGN, SUBSTITUTE_FN,
    SUBSTR, SUM, SUMMARY_FN, SUPERASSIGN, SUPPRESS_MESSAGES, SUPPRESS_WARNINGS, SVD_FACTOR, SVG_FN,
    SWITCH, SYS_CALL, SYS_CHMOD, SYS_DATE, SYS_FRAME, SYS_FUNCTION, SYS_GETENV, SYS_GETLOCALE,
    SYS_GETPID, SYS_INFO, SYS_LOCALECONV, SYS_NFRAME, SYS_PARENT, SYS_READLINK, SYS_SETENV,
    SYS_SETLOCALE, SYS_SOURCE, SYS_TIME, SYS_UMASK, SYS_UNSETENV, SYS_WHICH, SYSTEM, SYSTEM_FILE,
    SYSTEM_TIME, SYSTEM2, TABLE, TABULATE, TAIL_FN, TAILCALL, TAN, TANH_F, TANPI, TCROSSPROD,
    TEMPDIR, TEMPFILE, TERRAIN_COLORS, TEXT_FN, TILDE, TITLE_FN, TOLOWER, TOPO_COLORS, TOSTRING,
    TOUPPER, TRACEMEM, TRANSFORM, TRANSPOSE, TRIGAMMA, TRIMWS, TRUNC, TRY_INVOKE_RESTART, TRYCATCH,
    TSP, TSP_ASSIGN, TYPEOF, UNCFILL_POSIXLT, UNCLASS, UNION, UNIQUE, UNLINK, UNLIST,
    UNLOCK_BINDING, UNNAME, UNSERIALIZE, UNTRACEMEM, URL_FN, USEMETHOD, UTF8TOINT, VALIDENC,
    VALIDOBJECT, VALIDUTF8, VAPPLY, VAR, VAR_COV, VECTOR_FN, WARNING, WEIGHTED_MEAN, WHICH,
    WHICH_MAX, WHICH_MIN, WHILE, WITH_CALLING_HANDLERS, WITH_RESTARTS, WITHIN, WITHVISIBLE,
    WRAP_META, WRITEBIN, WRITECHAR, WRITELINES, XTABS, XTFRM, XZFILE,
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
/// forwarding cell. This is the same rule the evaluator applies on the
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
    let mut slow = args;
    let mut advance_slow = false;
    let mut found = false;
    while let Some(RObject::Pairlist { car, cdr, tag }) = heap.object(cursor) {
        if matches!(heap.object(*car), Some(RObject::Symbol { name, .. }) if *name == dots_sym) {
            found = true;
        }
        source.push((*car, *tag));
        if *cdr == ValueId::NIL {
            break;
        }
        cursor = *cdr;
        if advance_slow {
            slow = match heap.object(slow) {
                Some(RObject::Pairlist { cdr, .. }) => *cdr,
                _ => break,
            };
        }
        advance_slow = !advance_slow;
        if cursor == slow {
            break;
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
    if let Some(result) =
        dispatch_tables::call_delegated_primitive(heap, interner, id, args, caller_env)
    {
        return result;
    }
    call_primitive_cold(heap, interner, id, args, caller_env)
}

fn call_primitive_cold(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    dispatch_tables::call_primitive_cold(heap, interner, id, args, caller_env)
}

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
        let hook_path = packages::package_hook_path(heap, interner, Some(namespace), pkg_name);
        packages::run_user_hooks(heap, interner, pkg_name, &hook_path, "onLoad", false)?;
        return Ok(namespace);
    }
    if pkg_name == "grid" {
        let namespace = crate::packages::load_grid_namespace(heap, interner)?;
        packages::register_deferred_methods(heap, interner, pkg_name)?;
        let hook_path = packages::package_hook_path(heap, interner, Some(namespace), pkg_name);
        packages::run_user_hooks(heap, interner, pkg_name, &hook_path, "onLoad", false)?;
        return Ok(namespace);
    }
    if pkg_name == "parallel" {
        let namespace = crate::packages::load_parallel_namespace(heap, interner)?;
        packages::register_deferred_methods(heap, interner, pkg_name)?;
        let hook_path = packages::package_hook_path(heap, interner, Some(namespace), pkg_name);
        packages::run_user_hooks(heap, interner, pkg_name, &hook_path, "onLoad", false)?;
        return Ok(namespace);
    }
    let namespace = load_source_package(heap, interner, pkg_name)?;
    let hook_path = packages::package_hook_path(heap, interner, Some(namespace), pkg_name);
    packages::run_user_hooks(heap, interner, pkg_name, &hook_path, "onLoad", false)?;
    Ok(namespace)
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
