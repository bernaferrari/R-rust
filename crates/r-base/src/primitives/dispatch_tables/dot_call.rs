//! `.Call` native routine dispatch and tools hash/text/dependency helpers.

use super::super::conditions::signal_warning;
use super::super::evaluation::substitute_in_tree;
use super::super::fourier::{fft_native_adapter, mvfft_native_adapter};
use super::super::registry::primitive_id_for_name;
use super::super::splines_native::{spline_basis_native_adapter, spline_value_native_adapter};
use super::super::stats_native::{
    approx_native_adapter, approx_test_native_adapter, arima_css_native_adapter,
    arima_gradtrans_native_adapter, arima_invtrans_native_adapter, arima_like_native_adapter,
    arima_trans_pars_native_adapter, arima_undo_pars_native_adapter, cdqrls_native_adapter,
    cfilter_native_adapter, dpermdist1_native_adapter, dpermdist2_native_adapter, dpq_entry_for,
    dpq_native_adapter, getq0_native_adapter, getq0bis_native_adapter, kalman_fore_native_adapter,
    kalman_like_native_adapter, kalman_smooth_native_adapter, mono_fc_native_adapter,
    nextn_native_adapter, pacf1_native_adapter, rfilter_native_adapter, spline_coef_native_adapter,
    spline_eval_native_adapter, tsconv_native_adapter,
};
use super::super::subset::interner_na_string;
use super::super::tools_text::tools_delim_match_native_adapter;
use super::super::{
    call_primitive_inner, char_class, fexact, foreign, htest_native, port_native, rd, s4,
    stats_direct, tools_text,
};
use crate::packages::native_registration_of;
use r_core::attrib::get_attrib;
use r_core::eval::{EvalError, EvalResult, eval, force_if_promise};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{eval_args, first_real, raw_args, string_operand};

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
/// path arranges.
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

pub(super) fn package_dependencies_scan(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let x = force_if_promise(heap, interner, operands[0])?;
    package_dependencies_scan_result(heap, interner, x)
}

pub(super) fn call(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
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
            && let Some(result) =
                foreign::random::dispatch(heap, interner, registration.symbol, &values, caller_env)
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
            ("grDevices", "col2rgb") => foreign::col2rgb(heap, interner, &values, caller_env),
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
                    signal_warning(heap, interner, "the standard deviation is zero", caller_env)?;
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
                    Some(RObject::String(s)) if s.len() == 1 => Ok(interner.string_text(s[0])),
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
                // handling used by substituteDirect; other inputs are
                // the native routine's invalid-list error.
                if matches!(
                    heap.object(values[1]),
                    Some(RObject::List(_))
                        | Some(RObject::Pairlist { .. })
                        | Some(RObject::Environment { .. })
                ) {
                    Ok(substitute_in_tree(heap, interner, values[0], values[1]))
                } else {
                    Err(EvalError::Condition("invalid list for substitution".to_string()).into())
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
            ("methods", "R_externalptr_prototype_object") if values.is_empty() => Ok(heap.alloc(
                RObject::External(std::rc::Rc::new(r_core::object::ExternalPointer {
                    protected: ValueId::NIL,
                    tag: ValueId::NIL,
                })),
            )),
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
            ("stats", "port_nlminb") => port_native::minimize(heap, interner, &values, caller_env),
            ("stats", "bw_den") => {
                stats_direct::bandwidth::den(heap, interner, &values, caller_env)
            }
            ("stats", "bw_den_binned") => stats_direct::bandwidth::binned(heap, &values),
            ("stats", "bw_ucv") => {
                stats_direct::bandwidth::Criterion::Ucv.score(heap, interner, &values, caller_env)
            }
            ("stats", "bw_bcv") => {
                stats_direct::bandwidth::Criterion::Bcv.score(heap, interner, &values, caller_env)
            }
            ("stats", "bw_phi4") => {
                stats_direct::bandwidth::Criterion::Phi4.score(heap, interner, &values, caller_env)
            }
            ("stats", "bw_phi6") => {
                stats_direct::bandwidth::Criterion::Phi6.score(heap, interner, &values, caller_env)
            }
            ("stats", "lowess") => {
                stats_direct::smooth::lowess(heap, interner, &values, caller_env)
            }
            ("stats", "ksmooth") => {
                stats_direct::smooth::ksmooth(heap, interner, &values, caller_env)
            }
            ("stats", "rmultinom") => stats_direct::rmultinom(heap, interner, &values, caller_env),
            ("stats", "r2dtable") => stats_direct::r2dtable(heap, interner, &values, caller_env),
            ("stats", "ARMAtoMA") => stats_direct::arma_to_ma(heap, interner, &values, caller_env),
            ("stats", "tukeyline") => {
                stats_direct::tukeyline::fit(heap, interner, &values, caller_env)
            }
            ("stats", "DoubleCentre") => stats_direct::double_centre(heap, interner, &values),
            ("stats", "isoreg") => stats_direct::isoreg(heap, interner, &values),
            ("stats", "cutree") => stats_direct::cutree(heap, interner, &values, caller_env),
            ("stats", "pacf1") => pacf1_native_adapter(heap, interner, &values),
            ("stats", "fft") if values.len() == 2 => fft_native_adapter(heap, interner, &values),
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
            ("stats", "KalmanSmooth") => kalman_smooth_native_adapter(heap, interner, &values),
            ("stats", "ARIMA_undoPars") => arima_undo_pars_native_adapter(heap, interner, &values),
            ("stats", "ARIMA_transPars") => {
                arima_trans_pars_native_adapter(heap, interner, &values)
            }
            ("stats", "ARIMA_Invtrans") => arima_invtrans_native_adapter(heap, interner, &values),
            ("stats", "ARIMA_Gradtrans") => arima_gradtrans_native_adapter(heap, interner, &values),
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
            ("stats", "BinDist") => foreign::stats_bindist_native_adapter(heap, interner, &values),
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
                let cls = heap.alloc(RObject::String(vec![interner.intern_string("object_size")]));
                Ok(r_core::prim::copy_with_attrib(
                    heap, interner, val, "class", cls,
                )?)
            }
            ("utils", "octsize") if values.len() == 1 => {
                let mut s = first_real(heap, values[0])?;
                if !s.is_finite() || s < 0.0 {
                    return Err(
                        EvalError::Condition("size must be finite and >= 0".to_string()).into(),
                    );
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
            ("utils", "crc64") if values.len() == 1 => {
                let Some(RObject::String(strings)) = heap.object(values[0]) else {
                    return Err(EvalError::TypeError("input must be a string").into());
                };
                let Some(&first) = strings.first() else {
                    return Err(EvalError::TypeError("input must be a string").into());
                };
                let mut crc = 0xffff_ffff_ffff_ffffu64;
                for &byte in interner.string_bytes(first) {
                    crc ^= u64::from(byte);
                    for _ in 0..8 {
                        let mask = (crc & 1).wrapping_neg();
                        crc = (crc >> 1) ^ (0xc96c_5795_d787_0f42u64 & mask);
                    }
                }
                crc ^= 0xffff_ffff_ffff_ffffu64;
                let text = interner.intern_string(&format!("{crc:x}"));
                Ok(heap.alloc(RObject::String(vec![text])))
            }
            _ if registration.package == "stats" => match dpq_entry_for(registration.symbol) {
                Some(entry) => dpq_native_adapter(heap, interner, &values, entry),
                None => Err(EvalError::Condition(format!(
                    "registered native routine {}::{} is not wired",
                    registration.package, registration.symbol
                ))
                .into()),
            },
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
