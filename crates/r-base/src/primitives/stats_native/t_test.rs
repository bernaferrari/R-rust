//! Scalar inference after t.test.default has selected the observations,
//! handled pairing, and dispatched mean() and var().

use super::super::*;
use arithmetic::install_attribute_in_place;
use r_math::dist::t_dist::{pt_inner_with_warnings, qt_inner_with_warnings};

pub(in crate::primitives) fn one_sample_t(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let args = r_core::prim::eval_args_rooted(heap, interner, args, caller, 8, &roots)?;
    let &[n, mean, variance, mu, level, alternative, paired, data_name] = args.as_slice() else {
        return Ok(ValueId::NIL);
    };
    // Keep classed or named arithmetic, nonfinite values, degenerate
    // samples and all exceptional diagnostics in the R implementation.
    let scalar = |id| {
        let slot = heap.get(id)?;
        match &slot.body {
            RObject::Real(v)
                if v.len() == 1
                    && v[0].is_finite()
                    && slot.attrib == ValueId::NIL
                    && !slot.flags.s4() =>
            {
                Some(v[0])
            }
            _ => None,
        }
    };
    let (Some(avg), Some(var), Some(null), Some(conf)) =
        (scalar(mean), scalar(variance), scalar(mu), scalar(level))
    else {
        return Ok(ValueId::NIL);
    };
    let Some(RObject::Integer(len)) = heap.object(n) else {
        return Ok(ValueId::NIL);
    };
    let &[n] = len.as_slice() else {
        return Ok(ValueId::NIL);
    };
    if n < 2 || var <= 0.0 || !(0.0..=1.0).contains(&conf) {
        return Ok(ValueId::NIL);
    }
    let df = f64::from(n - 1);
    let se = (var / f64::from(n)).sqrt();
    if se == 0.0 || se < 10.0 * f64::EPSILON * avg.abs() {
        return Ok(ValueId::NIL);
    }
    let t = (avg - null) / se;
    let Some(RObject::String(alt)) = heap.object(alternative) else {
        return Ok(ValueId::NIL);
    };
    let mut warnings = r_math::error::WarningSink::new();
    let (p, lo, hi) = match alt.first().map(|&s| interner.string_text(s)) {
        Some("two.sided") => {
            let p = 2.0 * pt_inner_with_warnings(-t.abs(), df, true, false, &mut warnings);
            let q =
                qt_inner_with_warnings(1.0 - (1.0 - conf) / 2.0, df, true, false, &mut warnings);
            (p, t - q, t + q)
        }
        Some("less") => (
            pt_inner_with_warnings(t, df, true, false, &mut warnings),
            f64::NEG_INFINITY,
            t + qt_inner_with_warnings(conf, df, true, false, &mut warnings),
        ),
        Some("greater") => (
            pt_inner_with_warnings(t, df, false, false, &mut warnings),
            t - qt_inner_with_warnings(conf, df, true, false, &mut warnings),
            f64::INFINITY,
        ),
        _ => return Ok(ValueId::NIL),
    };
    if !warnings.drain().is_empty() || !t.is_finite() || p.is_nan() || lo.is_nan() || hi.is_nan() {
        return Ok(ValueId::NIL);
    }
    let (method, estimate_name, null_name) = if logical_scalar(heap, paired) {
        ("Paired t-test", "mean difference", "mean difference")
    } else {
        ("One Sample t-test", "mean of x", "mean")
    };
    let mut named = |value, name: &str| {
        let id = roots.protect(heap.alloc(RObject::Real(vec![value])));
        let label = roots.protect(heap.alloc(RObject::String(vec![interner.intern_string(name)])));
        install_attribute_in_place(heap, interner, id, "names", label);
        id
    };
    let statistic = named(t, "t");
    let parameter = named(df, "df");
    let estimate = named(avg, estimate_name);
    let null_value = named(null, null_name);
    let interval = roots.protect(heap.alloc(RObject::Real(vec![null + lo * se, null + hi * se])));
    install_attribute_in_place(heap, interner, interval, "conf.level", level);
    let stderr = roots.protect(heap.alloc(RObject::Real(vec![se])));
    let probability = roots.protect(heap.alloc(RObject::Real(vec![p])));
    let method = roots.protect(heap.alloc(RObject::String(vec![interner.intern_string(method)])));
    let result = roots.protect(named_list(
        heap,
        interner,
        vec![
            ("statistic", statistic),
            ("parameter", parameter),
            ("p.value", probability),
            ("conf.int", interval),
            ("estimate", estimate),
            ("null.value", null_value),
            ("stderr", stderr),
            ("alternative", alternative),
            ("method", method),
            ("data.name", data_name),
        ],
    )?);
    let class = roots.protect(heap.alloc(RObject::String(vec![interner.intern_string("htest")])));
    install_attribute_in_place(heap, interner, result, "class", class);
    Ok(result)
}
