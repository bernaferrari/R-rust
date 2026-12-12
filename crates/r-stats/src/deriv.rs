//! GNU's deriv.c ported exactly: symbolic differentiation over expression
//! trees with the simplification discipline the C implementation arranges —
//! constants fold, identity terms drop, unary minus normalizes inward, and
//! the derivatives table covers the arithmetic operators and the elementary
//! function family with the chain rule threaded through.

use r_core::eval::EvalError;
use r_core::heap::{Heap, WorkspaceCharge};
use r_core::id::ValueId;
use r_core::intern::{InternedStr, SymId, SymbolInterner};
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

// GNU asReal reads the first element, mapping empty and missing
// numeric exponents to NA without materializing compact sequences.
fn scalar_real(heap: &Heap, v: ValueId) -> Option<f64> {
    use r_core::object::{AltrepLogicalType, NA_INTEGER, NA_REAL_BITS};
    let na = f64::from_bits(NA_REAL_BITS);
    let integer = |x: Option<i32>| x.filter(|&n| n != NA_INTEGER).map_or(na, f64::from);
    Some(match heap.object(v)? {
        RObject::Real(vals) => vals.first().copied().unwrap_or(na),
        RObject::Integer(vals) | RObject::Logical(vals) => integer(vals.first().copied()),
        RObject::Altrep(provider) if provider.is_empty() => na,
        RObject::Altrep(provider) => match provider.logical_type() {
            AltrepLogicalType::Integer | AltrepLogicalType::Logical => integer(provider.elt_int(0)),
            AltrepLogicalType::Real => provider.elt_real(0).unwrap_or(na),
            AltrepLogicalType::Unknown => return None,
        },
        _ => return None,
    })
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
            if is_zero(heap, arg2) {
                constant(heap, 1.0)
            } else if is_zero(heap, arg1) {
                constant(heap, 0.0)
            } else if is_one(heap, arg1) {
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

// An edge in a language object can be either the call head or the
// argument spine. Charge both: replace_symbol and equal_expr recurse
// along cdr as well as car. Leave room for nested simplification and
// comparison while the expression frames are still on the stack.
#[cfg(debug_assertions)]
const DERIV_EDGE_BYTES: usize = 16 * 1024;
#[cfg(not(debug_assertions))]
const DERIV_EDGE_BYTES: usize = 2 * 1024;

fn check_derivative_graph(heap: &Heap, root: ValueId) -> Result<(), EvalError> {
    // Keep only the current path, so a shared subtree can be revisited
    // independently in a sibling. A pending right child is consumed once.
    type Frame = (ValueId, Option<ValueId>);
    let mut path = Vec::<Frame>::new();
    let limit = r_core::eval::traversal_stack_remaining(heap) / DERIV_EDGE_BYTES;
    let mut cursor = root;
    // Each occurrence is visited separately by the derivative machinery.
    // A small shared input graph can expand exponentially.
    let mut remaining = heap.limits.node_cap.unwrap_or(u32::MAX as usize);
    loop {
        let edges = match heap.object(cursor) {
            Some(RObject::Language { car, cdr, .. } | RObject::Pairlist { car, cdr, .. }) => {
                Some((*car, Some(*cdr)))
            }
            Some(RObject::Expression(items)) => items.first().map(|&item| (item, None)),
            _ => None,
        };
        if let Some((child, next)) = edges {
            heap.check_numerical_limits()?;
            if path.iter().any(|(id, _)| *id == cursor) {
                return Err(EvalError::TypeError("cyclic expression in derivative"));
            }
            if path.len() >= limit {
                return Err(EvalError::NodeStackOverflow);
            }
            remaining = remaining
                .checked_sub(1)
                .ok_or(EvalError::TypeError("arena node limit exceeded"))?;
            if path.len() == path.capacity() {
                let old = path.capacity();
                let target = old.saturating_mul(2).max(4).min(limit);
                heap.check_allocation(old.saturating_add(target), size_of::<Frame>())?;
                path.try_reserve_exact(target - old)
                    .map_err(|_| EvalError::TypeError("allocation is too large"))?;
            }
            path.push((cursor, next));
            cursor = child;
            continue;
        }
        loop {
            let Some((_, next)) = path.last_mut() else {
                return Ok(());
            };
            if let Some(right) = next.take() {
                cursor = right;
                break;
            }
            path.pop();
        }
    }
}

/// The first derivative can be deeper than its input, especially for
/// products and powers. Validate it before AddParens, CSE or a Hessian
/// pass visits the generated graph.
fn differentiate_checked(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    var_name: SymId,
) -> Result<ValueId, EvalError> {
    let result = differentiate(heap, interner, expr, var_name).map_err(EvalError::Condition)?;
    check_derivative_graph(heap, result)?;
    Ok(result)
}

/// Raw symbolic result before AddParens, preserving the public Rust interface.
pub fn d_expr(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    var_name: &str,
) -> Result<ValueId, String> {
    check_derivative_graph(heap, expr).map_err(|error| match error {
        EvalError::TypeError(reason) => reason.to_owned(),
        _ => "node stack overflow".to_owned(),
    })?;
    let variable = interner.intern_symbol(var_name);
    differentiate(heap, interner, expr, variable)
}

/// D exactly as the recursive table arranges — the chain rule threading
/// through every elementary function entry.
fn differentiate(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    var_name: SymId,
) -> Result<ValueId, String> {
    match heap.object(expr) {
        Some(RObject::Logical(_))
        | Some(RObject::Integer(_))
        | Some(RObject::Real(_))
        | Some(RObject::Complex(_))
        | Some(RObject::Altrep(_)) => Ok(constant(heap, 0.0)),
        Some(RObject::Symbol { name, .. }) => {
            if *name == var_name {
                Ok(constant(heap, 1.0))
            } else {
                Ok(constant(heap, 0.0))
            }
        }
        Some(RObject::Language { car, .. }) => {
            let car = *car;
            let head = match heap.object(car) {
                Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
                _ => {
                    let text = r_core::print::deparse_with_backtick(heap, interner, car, true);
                    return Err(format!("Function '{text}' is not in the derivatives table"));
                }
            };
            let len = call_len(heap, expr);
            let a1 = cadr(heap, expr);
            let a2 = caddr(heap, expr);
            match head.as_str() {
                "(" => differentiate(heap, interner, a1, var_name),
                "+" => {
                    if len == 2 {
                        differentiate(heap, interner, a1, var_name)
                    } else {
                        let d1 = differentiate(heap, interner, a1, var_name)?;
                        let d2 = differentiate(heap, interner, a2, var_name)?;
                        Ok(simplify(heap, interner, "+", d1, d2))
                    }
                }
                "-" => {
                    if len == 2 {
                        let d1 = differentiate(heap, interner, a1, var_name)?;
                        Ok(simplify(heap, interner, "-", d1, MISSING))
                    } else {
                        let d1 = differentiate(heap, interner, a1, var_name)?;
                        let d2 = differentiate(heap, interner, a2, var_name)?;
                        Ok(simplify(heap, interner, "-", d1, d2))
                    }
                }
                "*" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let d2 = differentiate(heap, interner, a2, var_name)?;
                    let t1 = simplify(heap, interner, "*", d1, a2);
                    let t2 = simplify(heap, interner, "*", a1, d2);
                    Ok(simplify(heap, interner, "+", t1, t2))
                }
                "/" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let d2 = differentiate(heap, interner, a2, var_name)?;
                    let num = simplify(heap, interner, "/", d1, a2);
                    let two = constant(heap, 2.0);
                    let denom_sq = simplify(heap, interner, "^", a2, two);
                    let prod = simplify(heap, interner, "*", a1, d2);
                    let frac = simplify(heap, interner, "/", prod, denom_sq);
                    Ok(simplify(heap, interner, "-", num, frac))
                }
                "^" => {
                    if let Some(p) = scalar_real(heap, a2) {
                        let d1 = differentiate(heap, interner, a1, var_name)?;
                        let pm1 = constant(heap, p - 1.0);
                        let pow = simplify(heap, interner, "^", a1, pm1);
                        let inner = simplify(heap, interner, "*", d1, pow);
                        Ok(simplify(heap, interner, "*", a2, inner))
                    } else {
                        // general a^b: a^b * (b' log a + b a'/a) in GNU's arrangement
                        let one = constant(heap, 1.0);
                        let bm1 = simplify(heap, interner, "-", a2, one);
                        let pow1 = simplify(heap, interner, "^", a1, bm1);
                        let d1 = differentiate(heap, interner, a1, var_name)?;
                        let bd1 = simplify(heap, interner, "*", a2, d1);
                        let e1 = simplify(heap, interner, "*", pow1, bd1);
                        let pow2 = simplify(heap, interner, "^", a1, a2);
                        let loga = simplify(heap, interner, "log", a1, MISSING);
                        let d2 = differentiate(heap, interner, a2, var_name)?;
                        let ld2 = simplify(heap, interner, "*", loga, d2);
                        let e2 = simplify(heap, interner, "*", pow2, ld2);
                        Ok(simplify(heap, interner, "+", e1, e2))
                    }
                }
                "exp" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    Ok(simplify(heap, interner, "*", expr, d1))
                }
                "expm1" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let e = simplify(heap, interner, "exp", a1, MISSING);
                    Ok(simplify(heap, interner, "*", e, d1))
                }
                "log" => {
                    if len != 2 {
                        return Err("only single-argument calls to log() are supported;\n  maybe use log(x,a) = log(x)/log(a)".to_string());
                    }
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    Ok(simplify(heap, interner, "/", d1, a1))
                }
                "log1p" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let one = constant(heap, 1.0);
                    let denom = simplify(heap, interner, "+", one, a1);
                    Ok(simplify(heap, interner, "/", d1, denom))
                }
                "log2" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let two = constant(heap, 2.0);
                    let log2c = simplify(heap, interner, "log", two, MISSING);
                    let denom = simplify(heap, interner, "*", a1, log2c);
                    Ok(simplify(heap, interner, "/", d1, denom))
                }
                "log10" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let ten = constant(heap, 10.0);
                    let log10c = simplify(heap, interner, "log", ten, MISSING);
                    let denom = simplify(heap, interner, "*", a1, log10c);
                    Ok(simplify(heap, interner, "/", d1, denom))
                }
                "cos" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let s = simplify(heap, interner, "sin", a1, MISSING);
                    let neg = simplify(heap, interner, "-", d1, MISSING);
                    Ok(simplify(heap, interner, "*", s, neg))
                }
                "sin" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let c = simplify(heap, interner, "cos", a1, MISSING);
                    Ok(simplify(heap, interner, "*", c, d1))
                }
                "tan" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let c = simplify(heap, interner, "cos", a1, MISSING);
                    let two = constant(heap, 2.0);
                    let sq = simplify(heap, interner, "^", c, two);
                    Ok(simplify(heap, interner, "/", d1, sq))
                }
                "cosh" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let sh = simplify(heap, interner, "sinh", a1, MISSING);
                    Ok(simplify(heap, interner, "*", sh, d1))
                }
                "sinh" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let ch = simplify(heap, interner, "cosh", a1, MISSING);
                    Ok(simplify(heap, interner, "*", ch, d1))
                }
                "tanh" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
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
                    differentiate(heap, interner, rewritten, var_name)
                }
                "asin" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let one = constant(heap, 1.0);
                    let two = constant(heap, 2.0);
                    let sq = simplify(heap, interner, "^", a1, two);
                    let diff = simplify(heap, interner, "-", one, sq);
                    let root = simplify(heap, interner, "sqrt", diff, MISSING);
                    Ok(simplify(heap, interner, "/", d1, root))
                }
                "acos" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let one = constant(heap, 1.0);
                    let two = constant(heap, 2.0);
                    let sq = simplify(heap, interner, "^", a1, two);
                    let diff = simplify(heap, interner, "-", one, sq);
                    let root = simplify(heap, interner, "sqrt", diff, MISSING);
                    let frac = simplify(heap, interner, "/", d1, root);
                    Ok(simplify(heap, interner, "-", frac, MISSING))
                }
                "atan" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let one = constant(heap, 1.0);
                    let two = constant(heap, 2.0);
                    let sq = simplify(heap, interner, "^", a1, two);
                    let sum = simplify(heap, interner, "+", one, sq);
                    Ok(simplify(heap, interner, "/", d1, sum))
                }
                "lgamma" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let dg = simplify(heap, interner, "digamma", a1, MISSING);
                    Ok(simplify(heap, interner, "*", d1, dg))
                }
                "gamma" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let dg = simplify(heap, interner, "digamma", a1, MISSING);
                    let inner = simplify(heap, interner, "*", expr, dg);
                    Ok(simplify(heap, interner, "*", d1, inner))
                }
                "digamma" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let tg = simplify(heap, interner, "trigamma", a1, MISSING);
                    Ok(simplify(heap, interner, "*", d1, tg))
                }
                "trigamma" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let two = integer_constant(heap, 2);
                    let ps = simplify(heap, interner, "psigamma", a1, two);
                    Ok(simplify(heap, interner, "*", d1, ps))
                }
                "psigamma" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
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
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let sinp = simplify(heap, interner, "sinpi", a1, MISSING);
                    let pi = sym(heap, interner, "pi");
                    let negpi = simplify(heap, interner, "-", pi, MISSING);
                    let inner = simplify(heap, interner, "*", negpi, d1);
                    Ok(simplify(heap, interner, "*", sinp, inner))
                }
                "sinpi" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let cosp = simplify(heap, interner, "cospi", a1, MISSING);
                    let pi = sym(heap, interner, "pi");
                    let inner = simplify(heap, interner, "*", pi, d1);
                    Ok(simplify(heap, interner, "*", cosp, inner))
                }
                "tanpi" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let pi = sym(heap, interner, "pi");
                    let num = simplify(heap, interner, "*", pi, d1);
                    let cosp = simplify(heap, interner, "cospi", a1, MISSING);
                    let two = constant(heap, 2.0);
                    let denom = simplify(heap, interner, "^", cosp, two);
                    Ok(simplify(heap, interner, "/", num, denom))
                }
                "factorial" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let one = integer_constant(heap, 1);
                    let plus = simplify(heap, interner, "+", a1, one);
                    let dg = simplify(heap, interner, "digamma", plus, MISSING);
                    let inner = simplify(heap, interner, "*", expr, dg);
                    Ok(simplify(heap, interner, "*", d1, inner))
                }
                "lfactorial" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let one = integer_constant(heap, 1);
                    let plus = simplify(heap, interner, "+", a1, one);
                    let dg = simplify(heap, interner, "digamma", plus, MISSING);
                    Ok(simplify(heap, interner, "*", d1, dg))
                }
                "pnorm" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let dn = simplify(heap, interner, "dnorm", a1, MISSING);
                    Ok(simplify(heap, interner, "*", dn, d1))
                }
                "dnorm" => {
                    let d1 = differentiate(heap, interner, a1, var_name)?;
                    let neg = simplify(heap, interner, "-", a1, MISSING);
                    let dn = simplify(heap, interner, "dnorm", a1, MISSING);
                    let inner = simplify(heap, interner, "*", dn, d1);
                    Ok(simplify(heap, interner, "*", neg, inner))
                }
                _ => Err(format!(
                    "Function '{}' is not in the derivatives table",
                    r_core::print::deparse_name(&head)
                )),
            }
        }
        Some(RObject::Expression(items)) => {
            // expression objects differentiate their first entry exactly as
            // GNU's expression-class dispatch arranges.
            if let Some(&first) = items.first() {
                differentiate(heap, interner, first, var_name)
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
    check_derivative_graph(heap, expr_value)?;
    let variable = interner.intern_symbol(var_text);
    let value = differentiate_checked(heap, interner, expr_value, variable)?;
    add_parens(heap, interner, value)
}

/// Every evaluated input GNU's C_deriv entry needs. The public R-level
/// deriv/deriv3 methods are thin adapters around this object-level contract:
/// formula unwrapping and the hessian default happen in the caller, while the
/// construction itself is the native derivative machine.
#[derive(Clone, Copy)]
pub struct DerivativeRequest {
    pub expr: ValueId,
    pub names: ValueId,
    pub function_arg: ValueId,
    pub tag: ValueId,
    pub hessian: ValueId,
    pub global_env: ValueId,
}

fn string_constant(heap: &mut Heap, interner: &mut SymbolInterner, text: &str) -> ValueId {
    let interned = interner.intern_string(text);
    heap.alloc(RObject::String(vec![interned]))
}

/// The caller has checked the path, including the argument spine, for
/// cycles and depth. Rewalk the immutable chain to reserve its exact size
/// before descending into children with the parent's buffer still live.
fn call_items(
    heap: &mut Heap,
    mut cursor: ValueId,
) -> Result<Workspace<(ValueId, ValueId)>, EvalError> {
    let mut end = cursor;
    let mut count = 0;
    while let Some(RObject::Pairlist { cdr, .. }) = heap.object(end) {
        end = *cdr;
        count += 1;
    }
    let mut args = Workspace::new(heap, count)?;
    while let Some(&RObject::Pairlist { car, cdr, tag }) = heap.object(cursor) {
        args.items.push((car, tag));
        cursor = cdr;
    }
    Ok(args)
}

fn rebuild_language(
    heap: &mut Heap,
    head: ValueId,
    items: impl DoubleEndedIterator<Item = (ValueId, ValueId)>,
) -> ValueId {
    let mut cdr = ValueId::NIL;
    for (car, tag) in items.rev() {
        cdr = heap.alloc(RObject::Pairlist { car, cdr, tag });
    }
    heap.alloc(RObject::Language {
        car: head,
        cdr,
        tag: ValueId::NIL,
    })
}

fn langn(heap: &mut Heap, interner: &mut SymbolInterner, head: &str, args: &[ValueId]) -> ValueId {
    let head = sym(heap, interner, head);
    rebuild_language(heap, head, args.iter().map(|&v| (v, ValueId::NIL)))
}

fn head_is(heap: &Heap, interner: &SymbolInterner, expr: ValueId, text: &str) -> bool {
    matches!(
        heap.object(expr),
        Some(RObject::Language { car, .. })
            if matches!(
                heap.object(*car),
                Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == text
            )
    )
}

fn symbol_is(heap: &Heap, interner: &SymbolInterner, expr: ValueId, text: &str) -> bool {
    matches!(
        heap.object(expr),
        Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == text
    )
}

fn make_variable(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    index: usize,
    tag: &str,
) -> ValueId {
    sym(heap, interner, &format!("{tag}{index}"))
}

fn make_variable_text(index: usize, tag: &str) -> String {
    format!("{tag}{index}")
}

fn make_paren(heap: &mut Heap, interner: &mut SymbolInterner, expr: ValueId) -> ValueId {
    lang2(heap, interner, "(", expr)
}

fn form_len_is(
    heap: &Heap,
    interner: &SymbolInterner,
    expr: ValueId,
    head: &str,
    len: usize,
) -> bool {
    head_is(heap, interner, expr, head) && call_len(heap, expr) == len
}

/// GNU's structural equality for derivative subexpressions. Atomic leaves
/// compare their first element exactly as deriv.c's equal() does; language
/// and pairlist spines compare recursively while argument tags stay outside
/// the lattice. Symbols compare by interned name because rport allocates
/// per-node symbol objects rather than GNU's singletons.
fn equal_expr(heap: &Heap, a: ValueId, b: ValueId) -> bool {
    // Do not short-circuit identity: even a shared leaf containing
    // NaN fails GNU's numeric equality test.
    if a == ValueId::MISSING || b == ValueId::MISSING {
        return a == b;
    }
    let a_nil = a == ValueId::NIL || matches!(heap.object(a), Some(RObject::Nil));
    let b_nil = b == ValueId::NIL || matches!(heap.object(b), Some(RObject::Nil));
    if a_nil || b_nil {
        return a_nil && b_nil;
    }
    match (heap.object(a), heap.object(b)) {
        (Some(RObject::Symbol { name: x, .. }), Some(RObject::Symbol { name: y, .. })) => x == y,
        (Some(RObject::Logical(x)), Some(RObject::Logical(y))) => x.first() == y.first(),
        (Some(RObject::Integer(x)), Some(RObject::Integer(y))) => x.first() == y.first(),
        (Some(RObject::Real(x)), Some(RObject::Real(y))) => x.first() == y.first(),
        (Some(RObject::Complex(x)), Some(RObject::Complex(y))) => x.first() == y.first(),
        (
            Some(RObject::Language {
                car: acar,
                cdr: acdr,
                ..
            }),
            Some(RObject::Language {
                car: bcar,
                cdr: bcdr,
                ..
            }),
        )
        | (
            Some(RObject::Pairlist {
                car: acar,
                cdr: acdr,
                ..
            }),
            Some(RObject::Pairlist {
                car: bcar,
                cdr: bcdr,
                ..
            }),
        ) => equal_expr(heap, *acar, *bcar) && equal_expr(heap, *acdr, *bcdr),
        _ => false,
    }
}

/// Scratch storage held across arena allocations. During growth both
/// buffers must fit, then only the new capacity stays charged.
struct Workspace<T> {
    items: Vec<T>,
    charge: Option<WorkspaceCharge>,
}

impl<T> Workspace<T> {
    fn new(heap: &mut Heap, count: usize) -> Result<Self, EvalError> {
        let mut result = Self {
            items: Vec::new(),
            charge: None,
        };
        result.reserve(heap, count)?;
        Ok(result)
    }

    fn reserve(&mut self, heap: &mut Heap, count: usize) -> Result<(), EvalError> {
        let required = self
            .items
            .len()
            .checked_add(count)
            .ok_or(EvalError::TypeError("allocation is too large"))?;
        if required <= self.items.capacity() {
            return Ok(());
        }
        let bytes = required
            .checked_mul(size_of::<T>())
            .ok_or(EvalError::TypeError("allocation is too large"))?;
        let charge = heap.reserve_workspace(bytes)?;
        self.items
            .try_reserve_exact(count)
            .map_err(|_| EvalError::TypeError("allocation is too large"))?;
        self.charge = Some(charge);
        Ok(())
    }
}

impl Workspace<ValueId> {
    fn accumulate(&mut self, heap: &mut Heap, expr: ValueId) -> Result<usize, EvalError> {
        for (index, existing) in self.items.iter().enumerate() {
            if index % 256 == 0 {
                heap.check_numerical_limits()?;
            }
            if equal_expr(heap, *existing, expr) {
                return Ok(index + 1);
            }
        }
        if self.items.len() == self.items.capacity() {
            self.reserve(heap, self.items.len().max(4))?;
        }
        self.items.push(expr);
        Ok(self.items.len())
    }
}

/// FindSubexprs transformed into a pure rebuilding walk. GNU mutates a
/// duplicate in place; because rport's differentiation never mutates its input,
/// rebuilding the disposable tree carries the same lattice without the C
/// implementation's copy/restore dance. The returned index is the root's
/// one-based accumulator position, zero for atoms exactly as GNU.
fn find_subexprs(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    entries: &mut Workspace<ValueId>,
    tag: &str,
) -> Result<usize, EvalError> {
    if expr == ValueId::MISSING {
        return Ok(0);
    }
    match heap.object(expr) {
        Some(RObject::Symbol { .. })
        | Some(RObject::Logical(_))
        | Some(RObject::Integer(_))
        | Some(RObject::Real(_))
        | Some(RObject::Complex(_))
        | Some(RObject::Altrep(_)) => Ok(0),
        Some(&RObject::Language { car, cdr, .. }) => {
            if matches!(
                heap.object(car),
                Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "("
            ) {
                let inner = cadr(heap, expr);
                return find_subexprs(heap, interner, inner, entries, tag);
            }
            let mut args = call_items(heap, cdr)?;
            for (item, _) in &mut args.items {
                let index = find_subexprs(heap, interner, *item, entries, tag)?;
                // GNU only overwrites the argument when it found a
                // temporary. In particular, (x) retains its parentheses.
                if index != 0 {
                    *item = make_variable(heap, interner, index, tag);
                }
            }
            let rebuilt = rebuild_language(heap, car, args.items.iter().copied());
            let index = entries.accumulate(heap, rebuilt)?;
            // GNU MakeVariable formats into 64 bytes including the terminator.
            if tag.len() + index.ilog10() as usize >= 63 {
                return Err(condition("too many variables"));
            }
            Ok(index)
        }
        _ => Err(condition("invalid expression in 'FindSubexprs'")),
    }
}

fn count_occurrences(
    heap: &Heap,
    interner: &SymbolInterner,
    variable: &str,
    expr: ValueId,
) -> usize {
    if symbol_is(heap, interner, expr, variable) {
        return 1;
    }
    match heap.object(expr) {
        Some(RObject::Language { car, cdr, .. }) | Some(RObject::Pairlist { car, cdr, .. }) => {
            let left = count_occurrences(heap, interner, variable, *car);
            if left >= 2 {
                return 2;
            }
            (left + count_occurrences(heap, interner, variable, *cdr)).min(2)
        }
        _ => 0,
    }
}

fn replace_symbol(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    variable: &str,
    replacement: ValueId,
    expr: ValueId,
) -> ValueId {
    if symbol_is(heap, interner, expr, variable) {
        return replacement;
    }
    match heap.object(expr) {
        Some(RObject::Language { car, cdr, tag }) => {
            let (car, cdr, tag) = (*car, *cdr, *tag);
            let car = replace_symbol(heap, interner, variable, replacement, car);
            let cdr = replace_symbol(heap, interner, variable, replacement, cdr);
            heap.alloc(RObject::Language { car, cdr, tag })
        }
        Some(RObject::Pairlist { car, cdr, tag }) => {
            let (car, cdr, tag) = (*car, *cdr, *tag);
            let car = replace_symbol(heap, interner, variable, replacement, car);
            let cdr = replace_symbol(heap, interner, variable, replacement, cdr);
            heap.alloc(RObject::Pairlist { car, cdr, tag })
        }
        _ => expr,
    }
}

/// AddParens exactly as GNU's algebra-preserving annotation arranges. The
/// tree rebuilds rather than mutating in place; parenthesization decisions
/// remain the C table's operator-shape tests verbatim.
fn add_parens(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
) -> Result<ValueId, EvalError> {
    let Some(&RObject::Language { car, cdr, .. }) = heap.object(expr) else {
        return Ok(expr);
    };
    let mut args = call_items(heap, cdr)?;
    let items = &mut args.items;
    for item in items.iter_mut() {
        item.0 = add_parens(heap, interner, item.0)?;
    }
    let head_text = match heap.object(car) {
        Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name),
        _ => "",
    };
    if items.len() == 2 {
        match head_text {
            "+" => {
                if form_len_is(heap, interner, items[1].0, "+", 3) {
                    items[1].0 = make_paren(heap, interner, items[1].0);
                }
            }
            "-" => {
                if form_len_is(heap, interner, items[1].0, "+", 3)
                    || form_len_is(heap, interner, items[1].0, "-", 3)
                {
                    items[1].0 = make_paren(heap, interner, items[1].0);
                }
            }
            "*" | "/" => {
                if form_len_is(heap, interner, items[1].0, "+", 3)
                    || form_len_is(heap, interner, items[1].0, "-", 3)
                    || form_len_is(heap, interner, items[1].0, "*", 3)
                    || form_len_is(heap, interner, items[1].0, "/", 3)
                {
                    items[1].0 = make_paren(heap, interner, items[1].0);
                }
                if form_len_is(heap, interner, items[0].0, "+", 3)
                    || form_len_is(heap, interner, items[0].0, "-", 3)
                {
                    items[0].0 = make_paren(heap, interner, items[0].0);
                }
            }
            "^" => {
                if form_len_is(heap, interner, items[0].0, "^", 3) {
                    items[0].0 = make_paren(heap, interner, items[0].0);
                }
                if form_len_is(heap, interner, items[1].0, "+", 3)
                    || form_len_is(heap, interner, items[1].0, "-", 3)
                    || form_len_is(heap, interner, items[1].0, "*", 3)
                    || form_len_is(heap, interner, items[1].0, "/", 3)
                {
                    items[1].0 = make_paren(heap, interner, items[1].0);
                }
            }
            _ => {}
        }
    }
    Ok(rebuild_language(heap, car, items.iter().copied()))
}

fn assignment(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    target: ValueId,
    value: ValueId,
) -> ValueId {
    lang3(heap, interner, "<-", target, value)
}

fn c_string_call(heap: &mut Heap, interner: &mut SymbolInterner, names: &[InternedStr]) -> ValueId {
    let mut cdr = ValueId::NIL;
    for &name in names.iter().rev() {
        let car = heap.alloc(RObject::String(vec![name]));
        cdr = heap.alloc(RObject::Pairlist {
            car,
            cdr,
            tag: ValueId::NIL,
        });
    }
    let car = sym(heap, interner, "c");
    heap.alloc(RObject::Language {
        car,
        cdr,
        tag: ValueId::NIL,
    })
}

fn length_value_call(heap: &mut Heap, interner: &mut SymbolInterner) -> ValueId {
    let value_sym = sym(heap, interner, ".value");
    lang2(heap, interner, "length", value_sym)
}

fn create_grad(heap: &mut Heap, interner: &mut SymbolInterner, names: &[InternedStr]) -> ValueId {
    let nil = ValueId::NIL;
    let names_c = c_string_call(heap, interner, names);
    let dimnames = langn(heap, interner, "list", &[nil, names_c]);
    let len = length_value_call(heap, interner);
    let n = integer_constant(heap, names.len() as i32);
    let dim = langn(heap, interner, "c", &[len, n]);
    let zero = constant(heap, 0.0);
    let array = langn(heap, interner, "array", &[zero, dim, dimnames]);
    let target = sym(heap, interner, ".grad");
    assignment(heap, interner, target, array)
}

fn create_hess(heap: &mut Heap, interner: &mut SymbolInterner, names: &[InternedStr]) -> ValueId {
    let nil = ValueId::NIL;
    let names_c1 = c_string_call(heap, interner, names);
    let names_c2 = c_string_call(heap, interner, names);
    let dimnames = langn(heap, interner, "list", &[nil, names_c1, names_c2]);
    let len = length_value_call(heap, interner);
    let n1 = integer_constant(heap, names.len() as i32);
    let n2 = integer_constant(heap, names.len() as i32);
    let dim = langn(heap, interner, "c", &[len, n1, n2]);
    let zero = constant(heap, 0.0);
    let array = langn(heap, interner, "array", &[zero, dim, dimnames]);
    let target = sym(heap, interner, ".hessian");
    assignment(heap, interner, target, array)
}

fn bracket_call(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    target_name: &str,
    indices: &[ValueId],
) -> ValueId {
    let target = sym(heap, interner, target_name);
    let head = sym(heap, interner, "[");
    let args = std::iter::once(target).chain(indices.iter().copied());
    rebuild_language(heap, head, args.map(|v| (v, ValueId::NIL)))
}

fn deriv_assign(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    name: InternedStr,
    expr: ValueId,
) -> ValueId {
    let string = heap.alloc(RObject::String(vec![name]));
    let target = bracket_call(heap, interner, ".grad", &[ValueId::MISSING, string]);
    assignment(heap, interner, target, expr)
}

fn hess_assign1(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    name: InternedStr,
    expr: ValueId,
) -> ValueId {
    let string1 = heap.alloc(RObject::String(vec![name]));
    let string2 = heap.alloc(RObject::String(vec![name]));
    let target = bracket_call(
        heap,
        interner,
        ".hessian",
        &[ValueId::MISSING, string1, string2],
    );
    assignment(heap, interner, target, expr)
}

fn hess_assign2(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    name1: InternedStr,
    name2: InternedStr,
    expr: ValueId,
) -> ValueId {
    let n1a = heap.alloc(RObject::String(vec![name1]));
    let n2a = heap.alloc(RObject::String(vec![name2]));
    let target1 = bracket_call(heap, interner, ".hessian", &[ValueId::MISSING, n1a, n2a]);
    let n1b = heap.alloc(RObject::String(vec![name1]));
    let n2b = heap.alloc(RObject::String(vec![name2]));
    let target2 = bracket_call(heap, interner, ".hessian", &[ValueId::MISSING, n2b, n1b]);
    let inner = assignment(heap, interner, target2, expr);
    assignment(heap, interner, target1, inner)
}

fn add_gradient_attr(heap: &mut Heap, interner: &mut SymbolInterner) -> ValueId {
    let value = sym(heap, interner, ".value");
    let gradient = string_constant(heap, interner, "gradient");
    let target = lang3(heap, interner, "attr", value, gradient);
    let grad = sym(heap, interner, ".grad");
    assignment(heap, interner, target, grad)
}

fn add_hessian_attr(heap: &mut Heap, interner: &mut SymbolInterner) -> ValueId {
    let value = sym(heap, interner, ".value");
    let hessian = string_constant(heap, interner, "hessian");
    let target = lang3(heap, interner, "attr", value, hessian);
    let hess = sym(heap, interner, ".hessian");
    assignment(heap, interner, target, hess)
}

// installTrChar translates NA_STRING to the symbol "NA". Keep the
// actual NA string intact in array dimnames and subscripts.
fn variable_symbol(interner: &mut SymbolInterner, name: InternedStr) -> Result<SymId, EvalError> {
    match interner.string_text(name) {
        "" => Err(condition("attempt to use zero-length variable name")),
        "\0NA" => Ok(interner.intern_symbol("NA")),
        _ if interner.string_bytes(name).len() > 10000 => {
            Err(condition("variable names are limited to 10000 bytes"))
        }
        _ => Ok(interner.intern_native_symbol(name)),
    }
}

fn derivative_for(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    name: InternedStr,
) -> Result<ValueId, EvalError> {
    heap.check_numerical_limits()?;
    let variable = variable_symbol(interner, name)?;
    differentiate_checked(heap, interner, expr, variable)
}

/// GNU's asLogical exactly for the derivative hessian switch: atomic vectors
/// answer their first element, empty and unsupported shapes answer NA_LOGICAL,
/// and the C caller's plain `if (hessian)` consequently treats NA as true.
fn deriv_as_logical(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> i32 {
    const TRUE: i32 = 1;
    const FALSE: i32 = 0;
    let na = r_core::object::NA_INTEGER;
    match heap.object(value) {
        Some(RObject::Altrep(provider)) => {
            if provider.is_empty() {
                return na;
            }
            match provider.logical_type() {
                r_core::object::AltrepLogicalType::Logical
                | r_core::object::AltrepLogicalType::Integer => {
                    let x = provider.elt_int(0).unwrap_or(na);
                    if x == na { na } else { i32::from(x != 0) }
                }
                r_core::object::AltrepLogicalType::Real => {
                    let x = provider.elt_real(0).unwrap_or(f64::NAN);
                    if x.is_nan() { na } else { i32::from(x != 0.0) }
                }
                r_core::object::AltrepLogicalType::Unknown => na,
            }
        }
        Some(RObject::Logical(values)) | Some(RObject::Integer(values)) => {
            let Some(&x) = values.first() else { return na };
            if x == na { na } else { i32::from(x != 0) }
        }
        Some(RObject::Real(values)) => {
            let Some(&x) = values.first() else { return na };
            if x.is_nan() { na } else { i32::from(x != 0.0) }
        }
        Some(RObject::Complex(values)) => {
            let Some(&z) = values.first() else { return na };
            if z.r.is_nan() || z.i.is_nan() {
                na
            } else {
                i32::from(z.r != 0.0 || z.i != 0.0)
            }
        }
        Some(RObject::String(values)) => {
            let Some(&text) = values.first() else {
                return na;
            };
            let text = interner.string_text(text);
            if matches!(text, "T" | "True" | "TRUE" | "true") {
                TRUE
            } else if matches!(text, "F" | "False" | "FALSE" | "false") {
                FALSE
            } else {
                na
            }
        }
        Some(RObject::Raw(values)) => {
            let Some(&x) = values.first() else { return na };
            i32::from(x != 0)
        }
        _ => na,
    }
}

// The upper triangle and the first derivatives coexist with the slot
// vector until all references have been installed. Check their combined
// footprint before allocating either index, particularly on wasm32.
fn checked_derivative_workspace(heap: &Heap, n: usize, hessian: bool) -> Result<usize, EvalError> {
    let overflow = || EvalError::TypeError("allocation is too large");
    let triangular = if hessian {
        n.checked_add(1)
            .and_then(|next| n.checked_mul(next))
            .ok_or_else(overflow)?
            / 2
    } else {
        0
    };
    let count = n.checked_add(triangular).ok_or_else(overflow)?;
    heap.check_allocation(count, size_of::<usize>() + size_of::<ValueId>())?;
    Ok(triangular)
}

fn condition(text: &str) -> EvalError {
    EvalError::Condition(text.to_string())
}

/// GNU deriv.c's derivative constructor: common-subexpression accumulation,
/// use-count pruning, gradient/hessian assembly, and the expression/closure
/// result lattice. This is the native core behind both deriv() and deriv3();
/// the only public-method residue in the adapter is formula unwrapping and
/// their different hessian defaults.
pub fn deriv_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    request: DerivativeRequest,
) -> Result<ValueId, EvalError> {
    // No R callbacks occur in the builder. Arena allocations request
    // collection at the next evaluator boundary, not during assembly.
    let roots = heap.eval.eval_roots.frame();
    for id in [
        request.expr,
        request.names,
        request.function_arg,
        request.tag,
        request.hessian,
        request.global_env,
    ] {
        roots.protect(id);
    }
    // .External(C_deriv) receives the first element when the public input is
    // an expression vector exactly as isExpression/VECTOR_ELT arranges.
    let mut expr = request.expr;
    if let Some(RObject::Expression(items)) = heap.object(expr) {
        expr = *items
            .first()
            .ok_or_else(|| condition("attempt access index 0/0 in VECTOR_ELT"))?;
    }

    let nderiv = match heap.object(request.names) {
        Some(RObject::String(values)) if !values.is_empty() => values.len(),
        _ => return Err(condition("invalid variable names")),
    };
    let tag = match heap.object(request.tag) {
        Some(RObject::String(values)) if !values.is_empty() => {
            match interner.string_text(values[0]) {
                "" => return Err(condition("invalid tag")),
                "\0NA" => "NA",
                text if text.len() <= 60 => text,
                _ => return Err(condition("invalid tag")),
            }
        }
        _ => return Err(condition("invalid tag")),
    }
    .to_owned();
    let hessian = deriv_as_logical(heap, interner, request.hessian) != 0;
    check_derivative_graph(heap, expr)?;
    let triangular = checked_derivative_workspace(heap, nderiv, hessian)?;
    let mut variables = Workspace::new(heap, nderiv)?;
    if let Some(RObject::String(values)) = heap.object(request.names) {
        variables.items.extend_from_slice(values);
    }
    let names = &variables.items;
    let mut entries = Workspace::new(heap, 0)?;
    let f_index = find_subexprs(heap, interner, expr, &mut entries, &tag)?;

    let mut indices = Workspace::new(heap, nderiv + triangular)?;
    indices.items.resize(nderiv + triangular, 0usize);
    let (d_index, d2_index) = indices.items.split_at_mut(nderiv);
    let mut k = 0usize;
    for (i, &name) in names.iter().enumerate() {
        let d1 = derivative_for(heap, interner, expr, name)?;
        d_index[i] = find_subexprs(heap, interner, d1, &mut entries, &tag)?;
        if hessian {
            for &name2 in names.iter().skip(i) {
                let d2 = derivative_for(heap, interner, d1, name2)?;
                d2_index[k] = find_subexprs(heap, interner, d2, &mut entries, &tag)?;
                k += 1;
            }
        }
    }

    let nexpr = entries.items.len();
    // .value assignment, .grad, final gradient attribute and .value,
    // plus .hessian and its attribute if requested.
    let extra = indices
        .items
        .len()
        .checked_add(if hessian { 6 } else { 4 })
        .ok_or(EvalError::TypeError("allocation is too large"))?;
    entries.reserve(heap, extra)?;
    let slots = &mut entries.items;
    let (d_index, d2_index) = indices.items.split_at(nderiv);

    // The appended expression positions mirror the nil placeholders GNU
    // appends before overwriting them with assignments. Keeping the positions
    // fixed during pruning is what lets CountOccurrences/Replace see exactly
    // the same downstream lattice as the pairlist implementation.
    if f_index != 0 {
        let v = make_variable(heap, interner, f_index, &tag);
        slots.push(v);
    } else {
        slots.push(expr);
    }
    slots.push(ValueId::NIL); // .grad construction
    if hessian {
        slots.push(ValueId::NIL); // .hessian construction
    }

    k = 0;
    for (i, &name) in names.iter().enumerate() {
        if d_index[i] != 0 {
            let v = make_variable(heap, interner, d_index[i], &tag);
            slots.push(v);
            if hessian {
                let d1 = derivative_for(heap, interner, expr, name)?;
                for &name2 in names.iter().skip(i) {
                    if d2_index[k] != 0 {
                        let v2 = make_variable(heap, interner, d2_index[k], &tag);
                        slots.push(v2);
                    } else {
                        let d2 = derivative_for(heap, interner, d1, name2)?;
                        slots.push(d2);
                    }
                    k += 1;
                }
            }
        } else {
            let d1 = derivative_for(heap, interner, expr, name)?;
            slots.push(d1);
            if hessian {
                for &name2 in names.iter().skip(i) {
                    if d2_index[k] != 0 {
                        let v2 = make_variable(heap, interner, d2_index[k], &tag);
                        slots.push(v2);
                    } else {
                        let d2 = derivative_for(heap, interner, d1, name2)?;
                        if is_zero(heap, d2) {
                            slots.push(ValueId::MISSING);
                        } else {
                            slots.push(d2);
                        }
                    }
                    k += 1;
                }
            }
        }
    }

    drop(indices);
    slots.push(ValueId::NIL); // attr(.value, "gradient")
    if hessian {
        slots.push(ValueId::NIL); // attr(.value, "hessian")
    }
    slots.push(ValueId::NIL); // .value

    // Inline subexpressions used fewer than twice downstream; otherwise turn
    // their slot into the temporary assignment exactly as GNU's pruning pass.
    for i in 0..nexpr {
        heap.check_numerical_limits()?;
        let variable = make_variable_text(i + 1, &tag);
        // The only relevant counts are zero, one, and more than one.
        // Keep the unique destination to avoid rebuilding unrelated slots.
        let mut destination = None;
        let mut repeated = false;
        for (position, &item) in slots.iter().enumerate().skip(i + 1) {
            match count_occurrences(heap, interner, &variable, item) {
                0 => {}
                1 if destination.is_none() => destination = Some(position),
                _ => {
                    repeated = true;
                    break;
                }
            }
        }
        if !repeated {
            if let Some(position) = destination {
                let updated = replace_symbol(heap, interner, &variable, slots[i], slots[position]);
                // Inlining joins two valid paths into a potentially deeper one.
                check_derivative_graph(heap, updated)?;
                slots[position] = updated;
            }
            slots[i] = ValueId::MISSING;
        } else {
            let target = make_variable(heap, interner, i + 1, &tag);
            let value = add_parens(heap, interner, slots[i])?;
            slots[i] = assignment(heap, interner, target, value);
        }
    }

    let mut pos = nexpr;
    let value = add_parens(heap, interner, slots[pos])?;
    let target = sym(heap, interner, ".value");
    slots[pos] = assignment(heap, interner, target, value);
    pos += 1;

    slots[pos] = create_grad(heap, interner, names);
    pos += 1;
    if hessian {
        slots[pos] = create_hess(heap, interner, names);
        pos += 1;
    }

    for (i, &name) in names.iter().enumerate() {
        let value = add_parens(heap, interner, slots[pos])?;
        slots[pos] = deriv_assign(heap, interner, name, value);
        pos += 1;
        if hessian {
            for (j, &name2) in names.iter().enumerate().skip(i) {
                if slots[pos] != ValueId::MISSING {
                    let value = add_parens(heap, interner, slots[pos])?;
                    slots[pos] = if i == j {
                        hess_assign1(heap, interner, name, value)
                    } else {
                        hess_assign2(heap, interner, name, name2, value)
                    };
                }
                pos += 1;
            }
        }
    }

    drop(variables);
    slots[pos] = add_gradient_attr(heap, interner);
    pos += 1;
    if hessian {
        slots[pos] = add_hessian_attr(heap, interner);
        pos += 1;
    }
    slots[pos] = sym(heap, interner, ".value");

    let mut tail = ValueId::NIL;
    for car in slots
        .iter()
        .rev()
        .copied()
        .filter(|&v| v != ValueId::MISSING)
    {
        tail = heap.alloc(RObject::Pairlist {
            car,
            cdr: tail,
            tag: ValueId::NIL,
        });
    }
    drop(entries);
    let car = sym(heap, interner, "{");
    let body = heap.alloc(RObject::Language {
        car,
        cdr: tail,
        tag: ValueId::NIL,
    });

    // function.arg lattice exactly as C_deriv: logical TRUE substitutes the
    // name vector, a closure donates formals and environment, a character
    // vector manufactures missing formals in R_GlobalEnv, and every other
    // shape returns the one-element expression vector.
    let mut function_arg = request.function_arg;
    let function_arg_is_true = match heap.object(function_arg) {
        Some(RObject::Logical(values)) => values.first().is_some_and(|v| *v != 0),
        _ => false,
    };
    if function_arg_is_true {
        function_arg = request.names;
    }

    match heap.object(function_arg) {
        Some(&RObject::Closure { formals, env, .. }) => {
            Ok(heap.alloc(RObject::Closure { formals, body, env }))
        }
        Some(RObject::String(values)) => {
            let count = values.len();
            for &name in values {
                variable_symbol(interner, name)?;
            }
            let mut formals = ValueId::NIL;
            for i in (0..count).rev() {
                heap.check_numerical_limits()?;
                let Some(RObject::String(values)) = heap.object(function_arg) else {
                    unreachable!()
                };
                let tag_sym = variable_symbol(interner, values[i])?;
                let tag = heap.alloc(RObject::Symbol {
                    name: tag_sym,
                    value: ValueId::NIL,
                    internal: ValueId::NIL,
                });
                formals = heap.alloc(RObject::Pairlist {
                    car: ValueId::MISSING,
                    cdr: formals,
                    tag,
                });
            }
            Ok(heap.alloc(RObject::Closure {
                formals,
                body,
                env: request.global_env,
            }))
        }
        _ => Ok(heap.alloc(RObject::Expression(vec![body]))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derivative_graph_denies_deep_calls_and_spines_before_building() {
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        let x = sym(&mut heap, &mut names, "x");
        let mut nested = x;
        let mut spine = ValueId::NIL;
        for _ in 0..1024 {
            nested = lang2(&mut heap, &mut names, "sin", nested);
            spine = heap.alloc(RObject::Pairlist {
                car: x,
                cdr: spine,
                tag: ValueId::NIL,
            });
        }
        let wide = heap.alloc(RObject::Language {
            car: x,
            cdr: spine,
            tag: ValueId::NIL,
        });
        let variables = string_constant(&mut heap, &mut names, "x");
        let tag = string_constant(&mut heap, &mut names, ".expr");
        let hessian = heap.alloc(RObject::Logical(vec![1]));
        let before = heap.live_object_count();
        for expr in [nested, wide] {
            let request = DerivativeRequest {
                expr,
                names: variables,
                function_arg: ValueId::NIL,
                tag,
                hessian,
                global_env: ValueId::NIL,
            };
            assert_eq!(
                deriv_primitive(&mut heap, &mut names, request),
                Err(EvalError::NodeStackOverflow)
            );
            assert_eq!(
                d_primitive(&mut heap, &mut names, expr, "x"),
                Err(EvalError::NodeStackOverflow)
            );
            assert_eq!(heap.live_object_count(), before);
        }
        let result = d_primitive(&mut heap, &mut names, x, "x").unwrap();
        assert!(is_one(&heap, result));
    }

    #[test]
    fn derivative_graph_checks_the_generated_result_before_parenthesizing() {
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        let x = sym(&mut heap, &mut names, "x");
        let y = sym(&mut heap, &mut names, "y");
        let xy = lang3(&mut heap, &mut names, "*", x, y);
        let call = lang2(&mut heap, &mut names, "sin", xy);
        // sin(x*y) uses five call/pairlist edges. cos(x*y)*y uses seven.
        heap.limits.eval_stack_budget =
            Some(r_core::eval::EVAL_STACK_RESERVE + 5 * DERIV_EDGE_BYTES);
        check_derivative_graph(&heap, call).unwrap();
        assert_eq!(
            d_primitive(&mut heap, &mut names, call, "x"),
            Err(EvalError::NodeStackOverflow)
        );
        heap.limits.eval_stack_budget = None;
        let result = d_primitive(&mut heap, &mut names, call, "x").unwrap();
        assert!(head_is(&heap, &names, result, "*"));
    }

    #[test]
    fn derivative_graph_rejects_back_edges_but_allows_shared_operands() {
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        let x = sym(&mut heap, &mut names, "x");
        let call = lang2(&mut heap, &mut names, "sin", x);
        let Some(&RObject::Language { cdr: cell, .. }) = heap.object(call) else {
            unreachable!()
        };
        for (car, cdr) in [(call, ValueId::NIL), (x, cell)] {
            *heap.object_mut(cell).unwrap() = RObject::Pairlist {
                car,
                cdr,
                tag: ValueId::NIL,
            };
            assert_eq!(
                d_primitive(&mut heap, &mut names, call, "x"),
                Err(EvalError::TypeError("cyclic expression in derivative"))
            );
        }
        *heap.object_mut(cell).unwrap() = RObject::Pairlist {
            car: x,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        };
        let shared = lang3(&mut heap, &mut names, "+", call, call);
        let before = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(before);
        assert_eq!(
            d_primitive(&mut heap, &mut names, shared, "x"),
            Err(EvalError::TypeError("memory limit exceeded"))
        );
        assert_eq!(heap.payload_bytes(), before);
        heap.limits.memory_cap_bytes = None;
        let result = d_primitive(&mut heap, &mut names, shared, "x").unwrap();
        assert!(head_is(&heap, &names, result, "+"));
        assert!(head_is(&heap, &names, cadr(&heap, result), "cos"));
        assert!(head_is(&heap, &names, caddr(&heap, result), "cos"));
    }

    #[test]
    fn hessian_workspace_checks_overflow_and_joint_limit() {
        let mut heap = Heap::new();
        assert!(checked_derivative_workspace(&heap, usize::MAX, true).is_err());
        assert!(checked_derivative_workspace(&heap, usize::MAX, false).is_err());
        let bytes = 5 * (size_of::<usize>() + size_of::<ValueId>());
        heap.limits.memory_cap_bytes = Some(heap.payload_bytes() + bytes - 1);
        assert!(checked_derivative_workspace(&heap, 2, true).is_err());
        assert_eq!(checked_derivative_workspace(&heap, 2, false).unwrap(), 0);
        heap.limits.memory_cap_bytes = Some(heap.payload_bytes() + bytes);
        assert_eq!(checked_derivative_workspace(&heap, 2, true).unwrap(), 3);
    }

    #[test]
    fn graph_workspace_charges_growth_and_releases_on_error() {
        let mut heap = Heap::new();
        let initial = heap.payload_bytes();
        let width = size_of::<ValueId>();
        let mut entries = Workspace::new(&mut heap, 2).unwrap();
        entries
            .items
            .extend_from_slice(&[ValueId::NIL, ValueId::MISSING]);
        assert_eq!(heap.payload_bytes(), initial + 2 * width);

        // The old buffer stays live until the replacement has been admitted.
        heap.limits.memory_cap_bytes = Some(initial + 6 * width - 1);
        assert_eq!(
            entries.reserve(&mut heap, 2),
            Err(EvalError::TypeError("memory limit exceeded"))
        );
        assert_eq!(entries.items.len(), 2);
        assert_eq!(heap.payload_bytes(), initial + 2 * width);
        heap.limits.memory_cap_bytes = Some(initial + 6 * width);
        entries.reserve(&mut heap, 2).unwrap();
        assert_eq!(heap.payload_bytes(), initial + 4 * width);
        drop(entries);
        assert_eq!(heap.payload_bytes(), initial);
    }

    #[test]
    fn hessian_result_outlives_source_and_releases_its_graph() {
        use r_core::gc::{RootSet, collect};
        use r_core::roots::{RootStack, RootTable};
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let x = sym(&mut heap, &mut interner, "x");
        let square = lang3(&mut heap, &mut interner, "*", x, x);
        let expr = heap.alloc(RObject::Expression(vec![square]));
        let names = string_constant(&mut heap, &mut interner, "x");
        let tag = string_constant(&mut heap, &mut interner, ".tmp");
        let hessian = heap.alloc(RObject::Logical(vec![1]));
        let request = DerivativeRequest {
            expr,
            names,
            function_arg: names,
            tag,
            hessian,
            global_env: ValueId::NIL,
        };
        let before = heap.payload_bytes();
        // Fail after reserving the index, name and CSE buffers, before
        // publication. Full collection reclaims the partial graph.
        heap.limits.memory_cap_bytes = Some(
            before
                + 4 * size_of::<(ValueId, Option<ValueId>)>()
                + 4 * size_of::<ValueId>()
                + size_of::<InternedStr>()
                + 2 * size_of::<usize>(),
        );
        assert_eq!(
            deriv_primitive(&mut heap, &mut interner, request),
            Err(EvalError::TypeError("memory limit exceeded"))
        );
        assert!(
            heap.payload_bytes() > before,
            "expected a partial derivative before denial"
        );
        heap.limits.memory_cap_bytes = None;
        let stack = RootStack::new();
        let table = RootTable::new();
        let sweep = |heap: &mut Heap, extra: &[ValueId]| {
            collect(
                heap,
                &RootSet {
                    stack: &stack,
                    table: &table,
                    extra,
                },
            );
        };
        sweep(&mut heap, &[expr, names, tag, hessian]);
        assert_eq!(heap.payload_bytes(), before);
        let result = deriv_primitive(&mut heap, &mut interner, request).unwrap();
        sweep(&mut heap, &[result]);
        assert!(!heap.is_live(expr));
        assert!(!heap.is_live(names));
        let Some(&RObject::Closure { formals, body, .. }) = heap.object(result) else {
            panic!("expected generated function")
        };
        assert!(head_is(&heap, &interner, body, "{"));
        assert!(heap.is_live(formals));
        assert!(heap.is_live(x));
        sweep(&mut heap, &[]);
        assert!(!heap.is_live(result));
        assert!(!heap.is_live(body));
        assert!(!heap.is_live(formals));
    }

    #[test]
    fn nested_argument_buffers_share_the_live_limit() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let x = sym(&mut heap, &mut interner, "x");
        let inner = lang2(&mut heap, &mut interner, "sin", x);
        let call = lang2(&mut heap, &mut interner, "cos", inner);
        let before = heap.payload_bytes();
        let two = 2 * size_of::<(ValueId, ValueId)>();
        heap.limits.memory_cap_bytes = Some(before + two - 1);
        assert_eq!(
            add_parens(&mut heap, &mut interner, call),
            Err(EvalError::TypeError("memory limit exceeded"))
        );
        assert_eq!(heap.payload_bytes(), before);
        heap.limits.memory_cap_bytes = Some(before + two);
        let result = add_parens(&mut heap, &mut interner, call).unwrap();
        assert!(equal_expr(&heap, call, result));
        assert_eq!(heap.payload_bytes(), before);
    }
}
