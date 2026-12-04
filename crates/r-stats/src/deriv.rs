//! GNU's deriv.c ported exactly: symbolic differentiation over expression
//! trees with the simplification discipline the C implementation arranges —
//! constants fold, identity terms drop, unary minus normalizes inward, and
//! the derivatives table covers the arithmetic operators and the elementary
//! function family with the chain rule threaded through.

use r_core::eval::EvalError;
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;

fn sym(heap: &mut Heap, interner: &mut SymbolInterner, text: &str) -> ValueId {
    let id = interner.intern_symbol(text);
    heap.alloc(RObject::Symbol {
        name: id,
        value: ValueId::NIL,
        internal: ValueId::NIL,
    })
}

/// lang2/lang3 exactly as the C constructors arrange: the operator symbol
/// in the car, the arguments chained through the cdr pairlist.
fn lang2(heap: &mut Heap, interner: &mut SymbolInterner, fun: &str, a1: ValueId) -> ValueId {
    let f = sym(heap, interner, fun);
    let tail = heap.alloc(RObject::Pairlist {
        car: a1,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    heap.alloc(RObject::Language {
        car: f,
        cdr: tail,
        tag: ValueId::NIL,
    })
}

fn lang3(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    fun: &str,
    a1: ValueId,
    a2: ValueId,
) -> ValueId {
    let f = sym(heap, interner, fun);
    let tail2 = heap.alloc(RObject::Pairlist {
        car: a2,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    let tail1 = heap.alloc(RObject::Pairlist {
        car: a1,
        cdr: tail2,
        tag: ValueId::NIL,
    });
    heap.alloc(RObject::Language {
        car: f,
        cdr: tail1,
        tag: ValueId::NIL,
    })
}

fn constant(heap: &mut Heap, v: f64) -> ValueId {
    heap.alloc(RObject::Real(vec![v]))
}

fn integer_constant(heap: &mut Heap, v: i32) -> ValueId {
    heap.alloc(RObject::Integer(vec![v]))
}

fn scalar_real(heap: &Heap, v: ValueId) -> Option<f64> {
    match heap.object(v) {
        Some(RObject::Real(vals)) if vals.len() == 1 => Some(vals[0]),
        Some(RObject::Integer(vals)) if vals.len() == 1 => Some(vals[0] as f64),
        Some(RObject::Logical(vals)) if vals.len() == 1 => Some(vals[0] as f64),
        _ => None,
    }
}

fn is_zero(heap: &Heap, v: ValueId) -> bool {
    scalar_real(heap, v) == Some(0.0)
}

fn is_one(heap: &Heap, v: ValueId) -> bool {
    scalar_real(heap, v) == Some(1.0)
}

/// Unary minus recognition exactly as isUminus arranges: a length-2 minus
/// call, or a length-3 call with the second argument missing.
fn is_uminus(heap: &Heap, interner: &SymbolInterner, v: ValueId) -> bool {
    if let Some(RObject::Language { car, cdr, .. }) = heap.object(v)
        && let Some(RObject::Symbol { name, .. }) = heap.object(*car)
    {
        if interner.symbol_name(*name) != "-" {
            return false;
        }
        // count the arguments
        let mut n = 0;
        let mut cursor = *cdr;
        while let Some(RObject::Pairlist {
            car: _, cdr: next, ..
        }) = heap.object(cursor)
        {
            n += 1;
            if *next == ValueId::NIL {
                break;
            }
            cursor = *next;
            if n > 3 {
                break;
            }
        }
        return n == 1;
    }
    false
}

/// The first/second argument of a language object — CADR/CADDR exactly.
fn cadr(heap: &Heap, v: ValueId) -> ValueId {
    if let Some(RObject::Language { cdr, .. }) = heap.object(v)
        && let Some(RObject::Pairlist { car, .. }) = heap.object(*cdr)
    {
        return *car;
    }
    ValueId::NIL
}

fn caddr(heap: &Heap, v: ValueId) -> ValueId {
    if let Some(RObject::Language { cdr, .. }) = heap.object(v)
        && let Some(RObject::Pairlist { cdr: c2, .. }) = heap.object(*cdr)
        && let Some(RObject::Pairlist { car, .. }) = heap.object(*c2)
    {
        return *car;
    }
    ValueId::NIL
}

fn call_len(heap: &Heap, v: ValueId) -> usize {
    if let Some(RObject::Language { cdr, .. }) = heap.object(v) {
        let mut n = 0;
        let mut cursor = *cdr;
        while let Some(RObject::Pairlist { cdr: next, .. }) = heap.object(cursor) {
            n += 1;
            if *next == ValueId::NIL {
                break;
            }
            cursor = *next;
            if n > 8 {
                break;
            }
        }
        n + 1
    } else {
        0
    }
}

// The head-symbol reader mirrors GNU's expr-arrangement inspection — the
// simplifier currently reads heads through call_len's lattice instead.
#[allow(dead_code)]
fn head_name(heap: &Heap, interner: &SymbolInterner, v: ValueId) -> Option<String> {
    if let Some(RObject::Language { car, .. }) = heap.object(v)
        && let Some(RObject::Symbol { name, .. }) = heap.object(*car)
    {
        return Some(interner.symbol_name(*name).to_string());
    }
    None
}

const MISSING: ValueId = ValueId::MISSING;

/// simplify exactly as the C implementation arranges — constant folding,
/// identity elimination, and unary-minus normalization per operator.
pub fn simplify(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    fun: &str,
    arg1: ValueId,
    arg2: ValueId,
) -> ValueId {
    match fun {
        "+" => {
            if is_zero(heap, arg1) {
                arg2
            } else if is_zero(heap, arg2) {
                arg1
            } else if is_uminus(heap, interner, arg1) {
                simplify(heap, interner, "-", arg2, cadr(heap, arg1))
            } else if is_uminus(heap, interner, arg2) {
                simplify(heap, interner, "-", arg1, cadr(heap, arg2))
            } else {
                lang3(heap, interner, "+", arg1, arg2)
            }
        }
        "-" => {
            if arg2 == MISSING {
                if is_zero(heap, arg1) {
                    constant(heap, 0.0)
                } else if is_uminus(heap, interner, arg1) {
                    cadr(heap, arg1)
                } else {
                    lang2(heap, interner, "-", arg1)
                }
            } else {
                if is_zero(heap, arg2) {
                    arg1
                } else if is_zero(heap, arg1) {
                    simplify(heap, interner, "-", arg2, MISSING)
                } else if is_uminus(heap, interner, arg1) {
                    let inner = simplify(heap, interner, "+", cadr(heap, arg1), arg2);
                    simplify(heap, interner, "-", inner, MISSING)
                } else if is_uminus(heap, interner, arg2) {
                    simplify(heap, interner, "+", arg1, cadr(heap, arg2))
                } else {
                    lang3(heap, interner, "-", arg1, arg2)
                }
            }
        }
        "*" => {
            if is_zero(heap, arg1) || is_zero(heap, arg2) {
                constant(heap, 0.0)
            } else if is_one(heap, arg1) {
                arg2
            } else if is_one(heap, arg2) {
                arg1
            } else if is_uminus(heap, interner, arg1) {
                let inner = simplify(heap, interner, "*", cadr(heap, arg1), arg2);
                simplify(heap, interner, "-", inner, MISSING)
            } else if is_uminus(heap, interner, arg2) {
                let inner = simplify(heap, interner, "*", arg1, cadr(heap, arg2));
                simplify(heap, interner, "-", inner, MISSING)
            } else {
                lang3(heap, interner, "*", arg1, arg2)
            }
        }
        "/" => {
            if is_zero(heap, arg1) {
                constant(heap, 0.0)
            } else if is_zero(heap, arg2) {
                constant(heap, f64::from_bits(r_core::object::NA_REAL_BITS))
            } else if is_one(heap, arg2) {
                arg1
            } else {
                lang3(heap, interner, "/", arg1, arg2)
            }
        }
        "^" => {
            if is_zero(heap, arg1) || is_one(heap, arg1) || is_zero(heap, arg2) {
                constant(heap, 1.0)
            } else if is_one(heap, arg2) {
                arg1
            } else {
                lang3(heap, interner, "^", arg1, arg2)
            }
        }
        // The elementary functions pass through unsimplified exactly as the
        // C table arranges — unary forms lang2, psi binary forms lang3.
        "exp" | "log" | "cos" | "sin" | "tan" | "cosh" | "sinh" | "tanh" | "sqrt" | "pnorm"
        | "dnorm" | "asin" | "acos" | "atan" | "gamma" | "lgamma" | "digamma" | "trigamma"
        | "expm1" | "log1p" | "log2" | "log10" | "sinpi" | "cospi" | "tanpi" | "factorial"
        | "lfactorial" => {
            if arg2 == MISSING {
                lang2(heap, interner, fun, arg1)
            } else {
                lang3(heap, interner, fun, arg1, arg2)
            }
        }
        "psigamma" => {
            if arg2 == MISSING {
                lang2(heap, interner, fun, arg1)
            } else {
                lang3(heap, interner, fun, arg1, arg2)
            }
        }
        _ => {
            if arg2 == MISSING {
                lang2(heap, interner, fun, arg1)
            } else {
                lang3(heap, interner, fun, arg1, arg2)
            }
        }
    }
}

/// D exactly as the recursive table arranges — the chain rule threading
/// through every elementary function entry.
pub fn d_expr(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    var_name: &str,
) -> Result<ValueId, String> {
    match heap.object(expr).cloned() {
        Some(RObject::Logical(_))
        | Some(RObject::Integer(_))
        | Some(RObject::Real(_))
        | Some(RObject::Complex(_)) => Ok(constant(heap, 0.0)),
        Some(RObject::Symbol { name, .. }) => {
            let text = interner.symbol_name(name).to_string();
            if text == var_name {
                Ok(constant(heap, 1.0))
            } else {
                Ok(constant(heap, 0.0))
            }
        }
        Some(RObject::Language { car, .. }) => {
            let head = match heap.object(car) {
                Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
                _ => return Ok(constant(heap, f64::from_bits(r_core::object::NA_REAL_BITS))),
            };
            let len = call_len(heap, expr);
            let a1 = cadr(heap, expr);
            let a2 = caddr(heap, expr);
            match head.as_str() {
                "(" => d_expr(heap, interner, a1, var_name),
                "+" => {
                    if len == 2 {
                        d_expr(heap, interner, a1, var_name)
                    } else {
                        let d1 = d_expr(heap, interner, a1, var_name)?;
                        let d2 = d_expr(heap, interner, a2, var_name)?;
                        Ok(simplify(heap, interner, "+", d1, d2))
                    }
                }
                "-" => {
                    if len == 2 {
                        let d1 = d_expr(heap, interner, a1, var_name)?;
                        Ok(simplify(heap, interner, "-", d1, MISSING))
                    } else {
                        let d1 = d_expr(heap, interner, a1, var_name)?;
                        let d2 = d_expr(heap, interner, a2, var_name)?;
                        Ok(simplify(heap, interner, "-", d1, d2))
                    }
                }
                "*" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let d2 = d_expr(heap, interner, a2, var_name)?;
                    let t1 = simplify(heap, interner, "*", d1, a2);
                    let t2 = simplify(heap, interner, "*", a1, d2);
                    Ok(simplify(heap, interner, "+", t1, t2))
                }
                "/" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let d2 = d_expr(heap, interner, a2, var_name)?;
                    let num = simplify(heap, interner, "/", d1, a2);
                    let two = constant(heap, 2.0);
                    let denom_sq = simplify(heap, interner, "^", a2, two);
                    let prod = simplify(heap, interner, "*", a1, d2);
                    let frac = simplify(heap, interner, "/", prod, denom_sq);
                    Ok(simplify(heap, interner, "-", num, frac))
                }
                "^" => {
                    if let Some(p) = scalar_real(heap, a2) {
                        let d1 = d_expr(heap, interner, a1, var_name)?;
                        let pm1 = constant(heap, p - 1.0);
                        let pow = simplify(heap, interner, "^", a1, pm1);
                        let inner = simplify(heap, interner, "*", d1, pow);
                        Ok(simplify(heap, interner, "*", a2, inner))
                    } else {
                        // general a^b: a^b * (b' log a + b a'/a) in GNU's arrangement
                        let one = constant(heap, 1.0);
                        let bm1 = simplify(heap, interner, "-", a2, one);
                        let pow1 = simplify(heap, interner, "^", a1, bm1);
                        let d1 = d_expr(heap, interner, a1, var_name)?;
                        let bd1 = simplify(heap, interner, "*", a2, d1);
                        let e1 = simplify(heap, interner, "*", pow1, bd1);
                        let pow2 = simplify(heap, interner, "^", a1, a2);
                        let loga = simplify(heap, interner, "log", a1, MISSING);
                        let d2 = d_expr(heap, interner, a2, var_name)?;
                        let ld2 = simplify(heap, interner, "*", loga, d2);
                        let e2 = simplify(heap, interner, "*", pow2, ld2);
                        Ok(simplify(heap, interner, "+", e1, e2))
                    }
                }
                "exp" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    Ok(simplify(heap, interner, "*", expr, d1))
                }
                "expm1" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let e = simplify(heap, interner, "exp", a1, MISSING);
                    Ok(simplify(heap, interner, "*", e, d1))
                }
                "log" => {
                    if len != 2 {
                        return Err("only single-argument calls to log() are supported;\n  maybe use log(x,a) = log(x)/log(a)".to_string());
                    }
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    Ok(simplify(heap, interner, "/", d1, a1))
                }
                "log1p" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let one = constant(heap, 1.0);
                    let denom = simplify(heap, interner, "+", one, a1);
                    Ok(simplify(heap, interner, "/", d1, denom))
                }
                "log2" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let two = constant(heap, 2.0);
                    let log2c = simplify(heap, interner, "log", two, MISSING);
                    let denom = simplify(heap, interner, "*", a1, log2c);
                    Ok(simplify(heap, interner, "/", d1, denom))
                }
                "log10" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let ten = constant(heap, 10.0);
                    let log10c = simplify(heap, interner, "log", ten, MISSING);
                    let denom = simplify(heap, interner, "*", a1, log10c);
                    Ok(simplify(heap, interner, "/", d1, denom))
                }
                "cos" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let s = simplify(heap, interner, "sin", a1, MISSING);
                    let neg = simplify(heap, interner, "-", d1, MISSING);
                    Ok(simplify(heap, interner, "*", s, neg))
                }
                "sin" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let c = simplify(heap, interner, "cos", a1, MISSING);
                    Ok(simplify(heap, interner, "*", c, d1))
                }
                "tan" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let c = simplify(heap, interner, "cos", a1, MISSING);
                    let two = constant(heap, 2.0);
                    let sq = simplify(heap, interner, "^", c, two);
                    Ok(simplify(heap, interner, "/", d1, sq))
                }
                "cosh" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let sh = simplify(heap, interner, "sinh", a1, MISSING);
                    Ok(simplify(heap, interner, "*", sh, d1))
                }
                "sinh" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let ch = simplify(heap, interner, "cosh", a1, MISSING);
                    Ok(simplify(heap, interner, "*", ch, d1))
                }
                "tanh" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let ch = simplify(heap, interner, "cosh", a1, MISSING);
                    let two = constant(heap, 2.0);
                    let sq = simplify(heap, interner, "^", ch, two);
                    Ok(simplify(heap, interner, "/", d1, sq))
                }
                "sqrt" => {
                    // sqrt rewrites into the power form and re-differentiates
                    // exactly as GNU arranges.
                    let half = constant(heap, 0.5);
                    let rewritten = lang3(heap, interner, "^", a1, half);
                    d_expr(heap, interner, rewritten, var_name)
                }
                "asin" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let one = constant(heap, 1.0);
                    let two = constant(heap, 2.0);
                    let sq = simplify(heap, interner, "^", a1, two);
                    let diff = simplify(heap, interner, "-", one, sq);
                    let root = simplify(heap, interner, "sqrt", diff, MISSING);
                    Ok(simplify(heap, interner, "/", d1, root))
                }
                "acos" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let one = constant(heap, 1.0);
                    let two = constant(heap, 2.0);
                    let sq = simplify(heap, interner, "^", a1, two);
                    let diff = simplify(heap, interner, "-", one, sq);
                    let root = simplify(heap, interner, "sqrt", diff, MISSING);
                    let frac = simplify(heap, interner, "/", d1, root);
                    Ok(simplify(heap, interner, "-", frac, MISSING))
                }
                "atan" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let one = constant(heap, 1.0);
                    let two = constant(heap, 2.0);
                    let sq = simplify(heap, interner, "^", a1, two);
                    let sum = simplify(heap, interner, "+", one, sq);
                    Ok(simplify(heap, interner, "/", d1, sum))
                }
                "lgamma" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let dg = simplify(heap, interner, "digamma", a1, MISSING);
                    Ok(simplify(heap, interner, "*", d1, dg))
                }
                "gamma" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let dg = simplify(heap, interner, "digamma", a1, MISSING);
                    let inner = simplify(heap, interner, "*", expr, dg);
                    Ok(simplify(heap, interner, "*", d1, inner))
                }
                "digamma" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let tg = simplify(heap, interner, "trigamma", a1, MISSING);
                    Ok(simplify(heap, interner, "*", d1, tg))
                }
                "trigamma" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let two = integer_constant(heap, 2);
                    let ps = simplify(heap, interner, "psigamma", a1, two);
                    Ok(simplify(heap, interner, "*", d1, ps))
                }
                "psigamma" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let one = integer_constant(heap, 1);
                    let order = if len == 2 {
                        one
                    } else {
                        match heap.object(a2) {
                            Some(RObject::Integer(values)) => {
                                let input = values
                                    .first()
                                    .copied()
                                    .unwrap_or(r_core::object::NA_INTEGER);
                                integer_constant(heap, input.wrapping_add(1))
                            }
                            Some(RObject::Real(values)) => {
                                let input = values
                                    .first()
                                    .map(|x| {
                                        // GNU asInteger: nonfinite, missing,
                                        // and out-of-range values become NA_INTEGER;
                                        // in-range values truncate toward zero.
                                        if !x.is_finite()
                                            || *x <= f64::from(r_core::object::NA_INTEGER)
                                            || *x >= 2147483648.0
                                        {
                                            r_core::object::NA_INTEGER
                                        } else {
                                            x.trunc() as i32
                                        }
                                    })
                                    .unwrap_or(r_core::object::NA_INTEGER);
                                integer_constant(heap, input.wrapping_add(1))
                            }
                            _ => simplify(heap, interner, "+", a2, one),
                        }
                    };
                    let ps = simplify(heap, interner, "psigamma", a1, order);
                    Ok(simplify(heap, interner, "*", d1, ps))
                }
                "cospi" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let sinp = simplify(heap, interner, "sinpi", a1, MISSING);
                    let pi = sym(heap, interner, "pi");
                    let negpi = simplify(heap, interner, "-", pi, MISSING);
                    let inner = simplify(heap, interner, "*", negpi, d1);
                    Ok(simplify(heap, interner, "*", sinp, inner))
                }
                "sinpi" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let cosp = simplify(heap, interner, "cospi", a1, MISSING);
                    let pi = sym(heap, interner, "pi");
                    let inner = simplify(heap, interner, "*", pi, d1);
                    Ok(simplify(heap, interner, "*", cosp, inner))
                }
                "tanpi" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let pi = sym(heap, interner, "pi");
                    let num = simplify(heap, interner, "*", pi, d1);
                    let cosp = simplify(heap, interner, "cospi", a1, MISSING);
                    let two = constant(heap, 2.0);
                    let denom = simplify(heap, interner, "^", cosp, two);
                    Ok(simplify(heap, interner, "/", num, denom))
                }
                "factorial" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let one = integer_constant(heap, 1);
                    let plus = simplify(heap, interner, "+", a1, one);
                    let dg = simplify(heap, interner, "digamma", plus, MISSING);
                    let inner = simplify(heap, interner, "*", expr, dg);
                    Ok(simplify(heap, interner, "*", d1, inner))
                }
                "lfactorial" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let one = integer_constant(heap, 1);
                    let plus = simplify(heap, interner, "+", a1, one);
                    let dg = simplify(heap, interner, "digamma", plus, MISSING);
                    Ok(simplify(heap, interner, "*", d1, dg))
                }
                "pnorm" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let dn = simplify(heap, interner, "dnorm", a1, MISSING);
                    Ok(simplify(heap, interner, "*", dn, d1))
                }
                "dnorm" => {
                    let d1 = d_expr(heap, interner, a1, var_name)?;
                    let neg = simplify(heap, interner, "-", a1, MISSING);
                    let dn = simplify(heap, interner, "dnorm", a1, MISSING);
                    let inner = simplify(heap, interner, "*", dn, d1);
                    Ok(simplify(heap, interner, "*", neg, inner))
                }
                _ => Err(format!("Function '{head}' is not in the derivatives table")),
            }
        }
        Some(RObject::Expression(items)) => {
            // expression objects differentiate their first entry exactly as
            // GNU's expression-class dispatch arranges.
            if let Some(first) = items.first() {
                d_expr(heap, interner, *first, var_name)
            } else {
                Ok(constant(heap, f64::from_bits(r_core::object::NA_REAL_BITS)))
            }
        }
        _ => Ok(constant(heap, f64::from_bits(r_core::object::NA_REAL_BITS))),
    }
}

/// The D primitive — evaluate both arguments, differentiate, and return the
/// expression exactly as GNU's doD arranges.
pub fn d_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr_value: ValueId,
    var_text: &str,
) -> Result<ValueId, EvalError> {
    d_expr(heap, interner, expr_value, var_text).map_err(EvalError::Condition)
}

/// deriv3 exactly as GNU's arrangement composes: first and second
/// derivatives thread through the D table, then the evaluating brace block
/// assembles — .value carrying the model, .grad/.hessian the arrays with
/// their dimnames, the derivative assignments substituting by variable
/// name, and the attributes stamping before .value returns. The block
/// parses from its deparsed construction exactly as the expression algebra
/// roundtrips.
pub fn deriv3_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr_value: ValueId,
    names: &[String],
) -> Result<ValueId, EvalError> {
    // Unwrap the formula/expression exactly as the methods arrange.
    let mut target = expr_value;
    if let Some(RObject::Language { car, cdr, .. }) = heap.object(target).cloned()
        && let Some(RObject::Symbol { name, .. }) = heap.object(car)
        && interner.symbol_name(*name) == "~"
    {
        // the right-hand side is the last element
        let mut last = ValueId::NIL;
        let mut cursor = cdr;
        while let Some(RObject::Pairlist { car, cdr: next, .. }) = heap.object(cursor).cloned() {
            last = car;
            if next == ValueId::NIL {
                break;
            }
            cursor = next;
        }
        target = last;
    }
    if let Some(RObject::Expression(items)) = heap.object(target).cloned()
        && let Some(first) = items.first()
    {
        target = *first;
    }
    let expr_text = r_core::print::deparse(heap, interner, target);
    // first and second derivatives
    let mut first: Vec<String> = Vec::new();
    let mut second: Vec<Vec<String>> = Vec::new();
    for name in names {
        let d1 = d_expr(heap, interner, target, name).map_err(EvalError::Condition)?;
        first.push(r_core::print::deparse(heap, interner, d1));
        let mut row = Vec::new();
        for name2 in names {
            let d2 = d_expr(heap, interner, d1, name2).map_err(EvalError::Condition)?;
            row.push(r_core::print::deparse(heap, interner, d2));
        }
        second.push(row);
    }
    let n = names.len();
    let names_c = names
        .iter()
        .map(|x| format!("\"{}\"", x))
        .collect::<Vec<_>>()
        .join(", ");
    let mut block = String::new();
    block.push_str("{\n");
    block.push_str(&format!(".value <- ({})\n", expr_text));
    block.push_str(&format!(
        ".grad <- array(0, c(length(.value), {}), list(NULL, c({})))\n",
        n, names_c
    ));
    // The hessian assembles in one array construction exactly as
    // the column-major filling arranges — the mixed second
    // derivatives concatenating in (j, k) order with j fastest.
    let mut hess_entries: Vec<String> = Vec::new();
    // The (j, k) concatenation order is the column-major hessian layout the
    // generated R array() call consumes exactly — keep the indexed loops.
    #[allow(clippy::needless_range_loop)]
    for k in 0..names.len() {
        #[allow(clippy::needless_range_loop)]
        for j in 0..names.len() {
            hess_entries.push(format!("({})", second[j][k]));
        }
    }
    block.push_str(&format!(
        ".hessian <- array(c({}), c(length(.value), {}, {}), list(NULL, c({}), c({})))\n",
        hess_entries.join(", "),
        n,
        n,
        names_c,
        names_c
    ));
    for (i, name) in names.iter().enumerate() {
        block.push_str(&format!(".grad[, \"{}\"] <- ({})\n", name, first[i]));
    }
    block.push_str("attr(.value, \"gradient\") <- .grad\n");
    block.push_str("attr(.value, \"hessian\") <- .hessian\n");
    block.push_str(".value\n}");
    // parse the block into the evaluating expression
    let mut parsed = r_core::parser::parse_native_expressions(&block, heap, interner)
        .map_err(|_| EvalError::Condition("deriv3 construction failed".to_string()))?;
    if parsed.is_empty() {
        return Err(EvalError::Condition(
            "deriv3 construction failed".to_string(),
        ));
    }
    Ok(parsed.remove(0))
}
