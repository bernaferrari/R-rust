//! Arithmetic, logic, math, vectors, sequences, subsetting, sorting, matching, strings, regex, matrices, and data frames.

use super::super::apply::{apply_family, filter_primitive, mapply_primitive, negate_primitive};
use super::super::arithmetic::{
    self, arithmetic, comparison, complex_ctor, droplevels_impl, logic_elementwise, logic_not,
    logic_short_circuit, math_unary, math2_primitive, parse_gnu_double, pminmax_primitive,
    range_primitive, reduction, seq_int_primitive, sign_primitive, trig_unary,
};
use super::super::attributes::length_assign_primitive;
use super::super::conditions::signal_warning;
use super::super::dataframe::{
    aggregate_primitive, bind_primitive, data_frame_primitive, datamatrix_primitive,
    expand_grid_primitive, merge_primitive, transform_primitive, within_primitive,
};
use super::super::dispatch::try_method_dispatch_evaluated;
use super::super::environment::{dollar_assign_primitive, dollar_primitive};
use super::super::factor::{factor_primitive, ordered_primitive, relevel_primitive};
use super::super::linalg::solve_primitive;
use super::super::matching::{
    SetOp, match_primitive, matcharg_primitive, membership_primitive, pmatch_primitive,
    setop_primitive, table_primitive, unique_primitive,
};
use super::super::matrix::{
    array_primitive, matrix_ops_primitive, matrix_primitive, prop_table_primitive,
    rowcol_primitive, tabulate_primitive, xtabs_primitive,
};
use super::super::order::{
    find_interval_primitive, ifelse_primitive, na_action_primitive, order_internal_primitive,
    ordering_primitive, psort_internal_primitive, qsort_internal_primitive,
    radixsort_internal_primitive, rank_internal_primitive, sort_internal_primitive,
    sort_list_primitive, sorted_fpass_primitive, which_primitive, wrap_meta_primitive,
    xtfrm_primitive,
};
use super::super::regex::{
    gregexpr_primitive, grep_primitive, gsub_primitive, pcre_config_primitive, regexec_primitive,
    regexpr_primitive,
};
use super::super::registry::builtins_primitive;
use super::super::strings::{
    abbreviate_primitive, case_transform_primitive, charexpand_primitive, chartr_primitive,
    make_names_primitive, make_unique_primitive, nchar_primitive, paste_primitive,
    rawtochar_primitive, startsendswith_primitive, strsplit_primitive, strwrap_primitive,
    substr_assign_primitive, trimws_primitive,
};
use super::super::subassign::{subset_assign_primitive, subset2_assign_primitive};
use super::super::subset::{extract_primitive, extract_primitive_with_dispatch, subset_primitive};
use super::super::vectors::{
    colon_primitive, concat_primitive, islistfactor_primitive, length_primitive, lengths_primitive,
    rep_dispatch, rep_int_primitive, rep_len_primitive, sequence_primitive, single_primitive,
    split_primitive, unlist_internal_primitive, vector_constructor,
};
use super::super::{
    apply, attributes, coercion, conditions, dataframe, factor, iconv, linalg, margins, matching,
    matrix, order, regex, seq_primitive_attributed, strings, subset, system,
    transpose_with_dimnames, vectors,
};
use r_core::eval::{EvalError, EvalResult, RSignal};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{eval_args, eval_args_rooted, first_real, raw_args, vector_length};
use r_core::primitive_ids::{
    ABBREVIATE, ABS, ACOS, ACOSH, ADD, ADDNA, AGGREGATE, AGREP, AGREPL, ALL, AND, ANY,
    ANYDUPLICATED, ANYNA, APERM, APPLY, ARG_C, ARRAY, ASIN, ASINH, ASPLIT, ATAN, ATAN2, ATANH, AVE,
    BACKSOLVE, BETA, BUILTINS, CBIND, CEILING, CHAR_TO_RAW, CHARACTER_CTOR, CHAREXPAND, CHARMATCH,
    CHARTR, CHOOSE, COL_FN, COLMEANS, COLON, COLSUMS, COMPLETE_CASES, COMPLEX_CTOR, CONCAT, CONJ_C,
    COS, COSH, COSPI, CROSSPROD, CUMMAX, CUMMIN, CUMPROD, CUMSUM, CUMVAR, CUT, DATA_FRAME,
    DATAMATRIX, DIAG, DIFF, DIGAMMA, DIV, DOLLAR, DOLLAR_ASSIGN, DOT_SUBSET, DOT_SUBSET2, DROP_FN,
    DROPLEVELS, DUPLICATED, ENDSWITH, EQ, EXP, EXPAND_GRID, EXPM1, EXTRACT, FACTOR, FACTORIAL,
    FILTER_FN, FINDINTERVAL, FLOOR, GAMMAFN, GE, GL, GREGEXPR, GREP, GREPL, GREPRAW, GSUB, GT,
    HEAD_FN, ICONV, IDIV, IFELSE, IM_C, IN, INTEGER_CTOR, INTERACTION, INTERSECT, IS_UNSORTED,
    ISLISTFACTOR, LAPPLY, LBETA, LCHOOSE, LE, LENGTH, LENGTH_ASSIGN, LENGTHS, LFACTORIAL, LGAMMAFN,
    LIST, LOG, LOG1P, LOG2, LOG10, LOGICAL_CTOR, LT, MAKE_NAMES, MAKE_UNIQUE, MAPPLY, MATCH,
    MATCHARG, MATRIX, MATRIX_MULT, MAX, MAXCOL, MERGE_DF, MIN, MOD, MOD_C, MUL, NA_EXCLUDE,
    NA_OMIT, NCHAR, NCOL, NCOL_FN, NE, NEGATE, NOT, NROW, NROW_FN, NUMERIC, NZCHAR, OR, ORDER_FN,
    ORDERED_FN, PASTE, PASTE0, PCRE_CONFIG, PMATCH, PMAX, PMIN, POW, PROD, PROP_TABLE, PSIGAMMA,
    PSORT, PrimitiveId, QSORT, RADIXSORT, RANGE_FN, RANK_FN, RAW_CTOR, RAWTOCHAR, RBIND, RE_C,
    REGEXEC, REGEXPR, RELEVEL, REP, REP_INT, REP_LEN, REV, ROUND, ROW_FN, ROWMEANS, ROWSUMS, SEQ,
    SEQ_ALONG, SEQ_INT, SEQ_LEN, SEQUENCE, SETDIFF, SETEQUAL, SHORT_AND, SHORT_OR, SIGN, SIGNIF,
    SIN, SINGLE, SINH, SINPI, SOLVE_FN, SORT, SORT_LIST, SORTED_FPASS, SPLIT, SQRT, STARTSWITH,
    STRSPLIT, STRWRAP, SUB, SUB_FN, SUBSET, SUBSET_ASSIGN, SUBSET2_ASSIGN, SUBSTR, SUBSTR_ASSIGN,
    SUM, TABLE, TABULATE, TAIL_FN, TAN, TANH_F, TANPI, TCROSSPROD, TOLOWER, TOUPPER, TRANSFORM,
    TRANSPOSE, TRIGAMMA, TRIMWS, TRUNC, UNION, UNIQUE, UNLINK, UNLIST, VAPPLY, VECTOR_FN, WHICH,
    WHICH_MAX, WHICH_MIN, WITHIN, WRAP_META, XTABS, XTFRM,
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
        ADD | SUB | MUL | DIV | POW | MOD | IDIV => {
            arithmetic(heap, interner, id, args, caller_env)
        }
        LT | GT | LE | GE | EQ | NE => comparison(heap, interner, id, args, caller_env),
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
        SOLVE_FN => solve_primitive(heap, interner, args, caller_env),
        NUMERIC | INTEGER_CTOR | LOGICAL_CTOR | RAW_CTOR => {
            vector_constructor(heap, interner, id, args, caller_env)
        }
        VECTOR_FN => vectors::vector_builtin(heap, interner, args, caller_env),
        DOLLAR => dollar_primitive(heap, interner, args, caller_env),
        LAPPLY => apply_family(heap, interner, args, caller_env),
        UNLIST => unlist_internal_primitive(heap, interner, args, caller_env),
        ISLISTFACTOR => islistfactor_primitive(heap, interner, args, caller_env),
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
        SORT => sort_internal_primitive(heap, interner, args, caller_env),
        REV => ordering_primitive(heap, interner, id, args, caller_env),
        UNIQUE => unique_primitive(heap, interner, args, caller_env),
        WHICH => {
            let operands = eval_args(heap, interner, args, caller_env, 1)?;
            which_primitive(heap, interner, operands[0])
        }
        ANY | ALL => arithmetic::any_builtin(heap, interner, id, args, caller_env),
        IFELSE => ifelse_primitive(heap, interner, args, caller_env),
        IN => {
            let operands = eval_args(heap, interner, args, caller_env, 2)?;
            membership_primitive(heap, interner, operands[0], operands[1])
        }
        MATCH => match_primitive(heap, interner, args, caller_env),
        DOLLAR_ASSIGN => dollar_assign_primitive(heap, interner, args, caller_env),
        LENGTH_ASSIGN => length_assign_primitive(heap, interner, args, caller_env),
        DATA_FRAME => data_frame_primitive(heap, interner, args, caller_env),
        AGGREGATE => aggregate_primitive(heap, interner, args, caller_env),
        FACTOR => factor_primitive(heap, interner, args, caller_env),
        UNLINK => system::unlink_builtin(heap, interner, args, caller_env),
        SEQUENCE => sequence_primitive(heap, interner, args, caller_env),
        REP_INT => rep_int_primitive(heap, interner, args, caller_env),
        REP_LEN => rep_len_primitive(heap, interner, args, caller_env),
        BUILTINS => builtins_primitive(heap, interner, args, caller_env),
        REGEXEC => regexec_primitive(heap, interner, args, caller_env),
        SUBSTR_ASSIGN => substr_assign_primitive(heap, interner, args, caller_env),
        SUBSTR => strings::substr_builtin(heap, interner, args, caller_env),
        UNION => setop_primitive(heap, interner, args, caller_env, SetOp::Union),
        INTERSECT => setop_primitive(heap, interner, args, caller_env, SetOp::Intersect),
        SETDIFF => setop_primitive(heap, interner, args, caller_env, SetOp::Diff),
        SETEQUAL => setop_primitive(heap, interner, args, caller_env, SetOp::Equal),
        TABLE => table_primitive(heap, interner, args, caller_env),
        WHICH_MIN | WHICH_MAX => {
            arithmetic::which_min_builtin(heap, interner, id, args, caller_env)
        }
        NROW_FN | NCOL_FN => matrix::nrow_or_length_builtin(heap, interner, id, args, caller_env),
        NZCHAR => strings::nzchar_builtin(heap, interner, args, caller_env),
        ROUND | SIGNIF => arithmetic::round_builtin(heap, interner, id, args, caller_env),
        ANYNA => arithmetic::anyna_builtin(heap, interner, args, caller_env),
        AGREP | AGREPL => regex::agrep_builtin(heap, interner, id, args, caller_env),
        APPLY => apply::apply_builtin(heap, interner, args, caller_env),
        ADDNA => factor::addna_builtin(heap, interner, args, caller_env),
        APERM => matrix::aperm_builtin(heap, interner, args, caller_env),
        ASPLIT => matrix::asplit_builtin(heap, interner, args, caller_env),
        AVE => apply::ave_builtin(heap, interner, args, caller_env),
        BACKSOLVE => linalg::backsolve_builtin(heap, interner, args, caller_env),
        CHAR_TO_RAW => strings::char_to_raw_builtin(heap, interner, args, caller_env),
        ICONV => iconv::iconv_builtin(heap, interner, args, caller_env),
        CHARMATCH => strings::charmatch_builtin(heap, interner, args, caller_env),
        CUMSUM | CUMPROD | CUMMIN | CUMMAX | CUMVAR => {
            arithmetic::cumsum_builtin(heap, interner, id, args, caller_env)
        }
        COMPLETE_CASES => dataframe::complete_cases_builtin(heap, interner, args, caller_env),
        COLSUMS | ROWSUMS | COLMEANS | ROWMEANS => {
            margins::colsums_builtin(heap, interner, id, args, caller_env)
        }
        GL => vectors::gl_builtin(heap, interner, args, caller_env),
        HEAD_FN | TAIL_FN => vectors::head_builtin(heap, interner, id, args, caller_env),
        INTERACTION => factor::interaction_builtin(heap, interner, args, caller_env),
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
        DIFF => arithmetic::diff_builtin(heap, interner, args, caller_env),
        DIAG => matrix::diag_builtin(heap, interner, args, caller_env),
        CUT => factor::cut_builtin(heap, interner, args, caller_env),
        MATRIX_MULT | CROSSPROD | TCROSSPROD | MAXCOL => {
            matrix_ops_primitive(heap, interner, id, args, caller_env)
        }
        ORDER_FN => order_internal_primitive(heap, interner, args, caller_env),
        SORTED_FPASS => sorted_fpass_primitive(heap, interner, args, caller_env),
        QSORT => qsort_internal_primitive(heap, interner, args, caller_env),
        PSORT => psort_internal_primitive(heap, interner, args, caller_env),
        RADIXSORT => radixsort_internal_primitive(heap, interner, args, caller_env),
        WRAP_META => wrap_meta_primitive(heap, interner, args, caller_env),
        RANK_FN => rank_internal_primitive(heap, interner, args, caller_env),
        ORDERED_FN => ordered_primitive(heap, interner, args, caller_env),
        NA_OMIT | NA_EXCLUDE => na_action_primitive(heap, interner, id, args, caller_env),
        ARRAY => array_primitive(heap, interner, args, caller_env),
        IS_UNSORTED => order::is_unsorted_builtin(heap, interner, args, caller_env),
        VAPPLY => apply::vapply_builtin(heap, interner, args, caller_env),
        SIN | COS | SINH | COSH | TANH_F | LOG10 | LOG2 | TAN | ASIN | ACOS | ATAN | GAMMAFN
        | LGAMMAFN | DIGAMMA | TRIGAMMA | FACTORIAL | LFACTORIAL => {
            trig_unary(heap, interner, id, args, caller_env)
        }
        ATAN2 | BETA | LBETA | CHOOSE | LCHOOSE | PSIGAMMA => {
            math2_primitive(heap, interner, id, args, caller_env)
        }
        STRSPLIT => strsplit_primitive(heap, interner, args, caller_env),
        TRANSPOSE => transpose_with_dimnames(heap, interner, args, caller_env),
        FILTER_FN => filter_primitive(heap, interner, args, caller_env),
        MAPPLY => mapply_primitive(heap, interner, args, caller_env),
        NEGATE => negate_primitive(heap, interner, args, caller_env),
        EXPAND_GRID => expand_grid_primitive(heap, interner, args, caller_env),
        FINDINTERVAL => find_interval_primitive(heap, interner, args, caller_env),
        MAKE_NAMES => make_names_primitive(heap, interner, args, caller_env),
        MAKE_UNIQUE => make_unique_primitive(heap, interner, args, caller_env),
        TRANSFORM => transform_primitive(heap, interner, args, caller_env),
        WITHIN => within_primitive(heap, interner, args, caller_env),
        MERGE_DF => merge_primitive(heap, interner, args, caller_env),
        ABBREVIATE => abbreviate_primitive(heap, interner, args, caller_env),
        MATCHARG => matcharg_primitive(heap, interner, args, caller_env),
        CHAREXPAND => charexpand_primitive(heap, interner, args, caller_env),
        DATAMATRIX => datamatrix_primitive(heap, interner, args, caller_env),
        TOUPPER | TOLOWER => case_transform_primitive(heap, interner, id, args, caller_env),
        CHARTR => chartr_primitive(heap, interner, args, caller_env),
        TRIMWS => trimws_primitive(heap, interner, args, caller_env),
        TABULATE => tabulate_primitive(heap, interner, args, caller_env),
        LENGTHS => lengths_primitive(heap, interner, args, caller_env),
        SPLIT => split_primitive(heap, interner, args, caller_env),
        STRWRAP => strwrap_primitive(heap, interner, args, caller_env),
        XTFRM => xtfrm_primitive(heap, interner, args, caller_env),
        STARTSWITH | ENDSWITH => startsendswith_primitive(heap, interner, id, args, caller_env),
        SINGLE => single_primitive(heap, interner, args, caller_env),
        SORT_LIST => sort_list_primitive(heap, interner, args, caller_env),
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
        RANGE_FN => range_primitive(heap, interner, args, caller_env),
        PMIN | PMAX => pminmax_primitive(heap, interner, id, args, caller_env),
        PMATCH => pmatch_primitive(heap, interner, args, caller_env),
        PROP_TABLE => prop_table_primitive(heap, interner, args, caller_env),
        ROW_FN | COL_FN => rowcol_primitive(heap, interner, id, args, caller_env),
        RELEVEL => relevel_primitive(heap, interner, args, caller_env),
        PCRE_CONFIG => pcre_config_primitive(heap, interner),
        RAWTOCHAR => rawtochar_primitive(heap, interner, args, caller_env),
        COMPLEX_CTOR => complex_ctor(heap, interner, args, caller_env),
        RE_C | IM_C | MOD_C | ARG_C => {
            arithmetic::re_c_builtin(heap, interner, id, args, caller_env)
        }
        CONJ_C => arithmetic::conj_c_builtin(heap, interner, args, caller_env),
        GREGEXPR => gregexpr_primitive(heap, interner, args, caller_env),
        GSUB | SUB_FN => gsub_primitive(heap, interner, id, args, caller_env),
        CBIND | RBIND => bind_primitive(heap, interner, id, args, caller_env),
        XTABS => xtabs_primitive(heap, interner, args, caller_env),
        GREPL => grep_primitive(heap, interner, args, caller_env, true),
        GREP => grep_primitive(heap, interner, args, caller_env, false),
        GREPRAW => regex::grep_raw_primitive(heap, interner, args, caller_env),
        REGEXPR => regexpr_primitive(heap, interner, args, caller_env),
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
        MATRIX => matrix_primitive(heap, interner, args, caller_env),
        NROW | NCOL => matrix::nrow_builtin(heap, interner, id, args, caller_env),
        PASTE => paste_primitive(heap, interner, args, caller_env, " "),
        PASTE0 => paste_primitive(heap, interner, args, caller_env, ""),
        NCHAR => nchar_primitive(heap, interner, args, caller_env),
        LIST => vectors::list_builtin(heap, interner, args, caller_env),
        SQRT | EXP | ABS | FLOOR | CEILING | TRUNC | EXPM1 | LOG1P | ACOSH | ASINH | ATANH
        | COSPI | SINPI | TANPI => math_unary(heap, interner, id, args, caller_env),
        LOG => arithmetic::log_builtin(heap, interner, id, args, caller_env),
        _ => {
            *handled = false;
            Ok(ValueId::NIL)
        }
    }
}
