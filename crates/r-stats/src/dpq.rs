//! Density, distribution, quantile, and selected special-function wrappers —
//! GNU's DPQ argument-resolution lattice over the pure-Rust nmath cores.

use r_core::attrib::get_attrib;
use r_core::eval::{EvalError, EvalResult, RSignal, eval, force_if_promise};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{
    bind_formals, first_real, logical_or_na, numeric_vector, pairlist_parts, vector_length,
};
use r_core::primitive_ids::*;

fn is_density_name(which: r_core::primitive_ids::PrimitiveId) -> bool {
    matches!(
        which,
        DNORM
            | DPOIS
            | DBINOM
            | DBETA
            | DT
            | DF
            | DCAUCHY
            | DCHISQ
            | DEXP
            | DGAMMA
            | DGEOM
            | DNBINOM
            | DWEIBULL
            | DUNIF
    )
}

/// GNU's wrapper-arithmetic operand classification exactly as the exp and
/// gamma wrapper closures arrange: their `1/rate` reciprocal evaluates at
/// R level before the `.Call` validation, so the operand's type
/// discriminates through the arithmetic lattice rather than the density
/// validation.
enum WrapperOperand {
    /// Logical/integer/real payload — the arithmetic succeeds and the
    /// validation accepts, exactly as the numeric lattice arranges.
    Numeric(Vec<f64>),
    /// NULL — `1/NULL` is the length-zero numeric exactly as the empty
    /// arithmetic arranges; the density lattice recycles to length zero.
    EmptyNumeric,
    /// Complex — the reciprocal arithmetic succeeds but the validation
    /// rejects the complex payload exactly as the mathematical-function
    /// message arranges.
    ValidationRejects,
    /// Character, list, or any other non-numeric — the reciprocal
    /// arithmetic itself fails exactly as the binary-operator message
    /// arranges.
    ArithmeticFails,
    /// Factor — Ops.factor warns the reciprocal is not meaningful for
    /// factors and answers NA for every element. Carries the length.
    FactorNa(usize),
}

/// Classify one wrapper operand exactly as GNU's R-level arithmetic
/// discriminates it — the factor class routes through Ops.factor rather
/// than the integer payload's plain arithmetic.
fn classify_wrapper_operand(heap: &Heap, interner: &SymbolInterner, v: ValueId) -> WrapperOperand {
    let factor_classed = get_attrib(heap, interner, v, "class")
        .and_then(|class_id| match heap.object(class_id) {
            Some(RObject::String(vals)) => {
                Some(vals.iter().any(|s| interner.string_text(*s) == "factor"))
            }
            _ => None,
        })
        .unwrap_or(false);
    if factor_classed {
        return WrapperOperand::FactorNa(vector_length(heap, v).unwrap_or(0));
    }
    match heap.object(v) {
        Some(RObject::Real(vals)) => WrapperOperand::Numeric(vals.clone()),
        Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => WrapperOperand::Numeric(
            vals.iter()
                .map(|&e| {
                    if e == i32::MIN {
                        f64::from_bits(r_core::object::NA_REAL_BITS)
                    } else {
                        e as f64
                    }
                })
                .collect(),
        ),
        None | Some(RObject::Nil) => WrapperOperand::EmptyNumeric,
        Some(RObject::Complex(_)) => WrapperOperand::ValidationRejects,
        _ => WrapperOperand::ArithmeticFails,
    }
}

/// The binary-operator error exactly as GNU's arithmetic lattice raises
/// it for non-numeric operands.
fn binary_operator_err() -> RSignal {
    EvalError::TypeError("non-numeric argument to binary operator").into()
}

/// The mathematical-function validation error exactly as GNU's density
/// validation raises it for non-numeric arguments.
fn math_function_err() -> RSignal {
    EvalError::TypeError("Non-numeric argument to mathematical function").into()
}

pub fn dpq_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    which: r_core::primitive_ids::PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut positional: Vec<ValueId> = Vec::new();
    let mut named: Vec<(String, ValueId)> = Vec::new();
    // The deparsed argument texts ride along exactly as GNU's warning
    // attribution arranges — the wrapper's rate/scale conflict warning
    // prints the original call.
    let mut arg_texts: Vec<(String, String)> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let text = r_core::print::deparse(heap, interner, car);
        let tag_text = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
            _ => String::new(),
        };
        arg_texts.push((tag_text, text));
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                named.push((interner.symbol_name(*name).to_string(), value));
            }
            _ => positional.push(value),
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    // GNU's argument matching exactly as matchArgs arranges — positional
    // arguments fill the formals in order, skipping every position a
    // named argument already claimed. The family formal lattice arranges
    // the positions exactly as the lookup lattice below consumes them.
    let (fp1, fp2, fncp): (&str, &str, Option<usize>) = match which {
        DNORM | PNORM | QNORM => ("mean", "sd", None),
        DPOIS | PPOIS | QPOIS => ("lambda", "", None),
        DBINOM | PBINOM | QBINOM => ("size", "prob", None),
        PBETA | DBETA | QBETA => ("shape1", "shape2", Some(3)),
        DT | PT | QT => ("df", "", Some(2)),
        DF | PF | QF => ("df1", "df2", Some(3)),
        DCAUCHY | PCAUCHY | QCAUCHY => ("location", "scale", None),
        DCHISQ | PCHISQ | QCHISQ => ("df", "", Some(2)),
        DEXP | PEXP | QEXP => ("rate", "", None),
        DGAMMA | PGAMMA | QGAMMA => ("shape", "rate", None),
        DGEOM | PGEOM | QGEOM => ("prob", "", None),
        DNBINOM | PNBINOM | QNBINOM => ("size", "prob", None),
        DWEIBULL | PWEIBULL | QWEIBULL => ("shape", "scale", None),
        DUNIF | PUNIF | QUNIF => ("min", "max", None),
        _ => ("", "", None),
    };
    // GNU's first formal exactly — x for the densities, q for the
    // cumulative families, p for the quantile families.
    let x_formals: [&str; 1] = [if is_density_name(which) {
        "x"
    } else if matches!(
        which,
        QNORM
            | QPOIS
            | QBINOM
            | QBETA
            | QT
            | QF
            | QCAUCHY
            | QCHISQ
            | QEXP
            | QGAMMA
            | QGEOM
            | QNBINOM
            | QWEIBULL
            | QUNIF
    ) {
        "p"
    } else {
        "q"
    }];
    let positional_map: std::collections::HashMap<usize, ValueId> = {
        let is_density_f = is_density_name(which);
        let param_count_f =
            (if fp1.is_empty() { 0 } else { 1 }) + (if fp2.is_empty() { 0 } else { 1 });
        let ncp_slot = fncp.is_some() as usize;
        let lt_pos = 1 + param_count_f + ncp_slot;
        let log_pos = if is_density_f { lt_pos } else { lt_pos + 1 };
        let mut formal_name: std::collections::HashMap<usize, &str> =
            std::collections::HashMap::new();
        if !fp1.is_empty() {
            formal_name.insert(1, fp1);
        }
        if !fp2.is_empty() {
            formal_name.insert(2, fp2);
        }
        if let Some(np) = fncp {
            formal_name.insert(np, "ncp");
        }
        formal_name.insert(lt_pos, "lower.tail");
        formal_name.insert(log_pos, "log.p");
        let claimed = |position: usize| -> bool {
            let names_at: Vec<&str> = if position == 0 {
                x_formals.to_vec()
            } else {
                formal_name.get(&position).copied().into_iter().collect()
            };
            names_at.iter().any(|formal| {
                named.iter().any(|(n, _)| n == formal)
                    || named
                        .iter()
                        .filter(|(n, _)| !n.is_empty() && formal.starts_with(n.as_str()))
                        .count()
                        == 1
            })
        };
        let total = log_pos + 1;
        let mut map = std::collections::HashMap::new();
        let mut iter = positional.iter();
        for position in 0..total {
            if claimed(position) {
                continue;
            }
            if let Some(v) = iter.next() {
                map.insert(position, *v);
            } else {
                break;
            }
        }
        map
    };
    let lookup = |name: &str, position: usize| -> Option<ValueId> {
        named
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| *v)
            .or_else(|| {
                let partials: Vec<ValueId> = named
                    .iter()
                    .filter(|(n, _)| !n.is_empty() && name.starts_with(n.as_str()))
                    .map(|(_, v)| *v)
                    .collect();
                if partials.len() == 1 {
                    Some(partials[0])
                } else {
                    None
                }
            })
            .or_else(|| positional_map.get(&position).copied())
    };
    // GNU's elementwise recycling exactly — vector parameters iterate in
    // parallel with the quantile lattice exactly as the dpq families
    // arrange.
    let real_vec = |name: &str, position: usize, default: f64| -> Result<Vec<f64>, RSignal> {
        match lookup(name, position) {
            Some(v) => {
                let vals = match heap.object(v) {
                    Some(RObject::Real(vals)) => vals.clone(),
                    Some(RObject::Integer(vals)) => vals
                        .iter()
                        .map(|&e| {
                            if e == i32::MIN {
                                f64::from_bits(r_core::object::NA_REAL_BITS)
                            } else {
                                e as f64
                            }
                        })
                        .collect(),
                    Some(RObject::Logical(vals)) => vals
                        .iter()
                        .map(|&e| {
                            if e == i32::MIN {
                                f64::from_bits(r_core::object::NA_REAL_BITS)
                            } else {
                                e as f64
                            }
                        })
                        .collect(),
                    None | Some(RObject::Nil) => {
                        return Err(EvalError::TypeError(
                            "Non-numeric argument to mathematical function",
                        )
                        .into());
                    }
                    Some(RObject::String(_)) => {
                        return Err(EvalError::TypeError(
                            "Non-numeric argument to mathematical function",
                        )
                        .into());
                    }
                    _ => {
                        return Err(EvalError::TypeError(
                            "Non-numeric argument to mathematical function",
                        )
                        .into());
                    }
                };
                Ok(vals)
            }
            None => Ok(vec![default]),
        }
    };
    let logical_of = |heap: &Heap, v: ValueId| -> Result<bool, RSignal> {
        match heap.object(v) {
            Some(RObject::Logical(vals)) => Ok(vals.first().copied().unwrap_or(0) != 0),
            Some(RObject::Real(vals)) => Ok(vals.first().copied().unwrap_or(0.0) != 0.0),
            Some(RObject::Integer(vals)) => Ok(vals.first().copied().unwrap_or(0) != 0),
            _ => Err(EvalError::TypeError("logical flag expected").into()),
        }
    };
    let logical_flag = |names: &[&str], position: usize, default: bool| -> Result<bool, RSignal> {
        for name in names {
            if let Some(v) = named.iter().find(|(n, _)| n == name).map(|(_, v)| *v) {
                return logical_of(heap, v);
            }
            // GNU's unique partial prefix matching over the formal's name.
            let partials: Vec<ValueId> = named
                .iter()
                .filter(|(n, _)| !n.is_empty() && name.starts_with(n.as_str()))
                .map(|(_, v)| *v)
                .collect();
            if partials.len() == 1 {
                return logical_of(heap, partials[0]);
            }
        }
        if let Some(v) = positional_map.get(&position) {
            return logical_of(heap, *v);
        }
        Ok(default)
    };
    let x_name = if is_density_name(which) {
        "x"
    } else if matches!(
        which,
        PNORM
            | PPOIS
            | PBINOM
            | PBETA
            | PT
            | PF
            | PCAUCHY
            | PCHISQ
            | PEXP
            | PGAMMA
            | PGEOM
            | PNBINOM
            | PWEIBULL
            | PUNIF
    ) {
        "q"
    } else {
        "p"
    };
    let x_value = lookup("x", 0)
        .or_else(|| lookup("q", 0))
        .or_else(|| lookup("p", 0))
        .ok_or(RSignal::Error(EvalError::TypeError(Box::leak(
            format!("argument \"{}\" is missing, with no default", x_name).into_boxed_str(),
        ))))?;
    let (p1n, p1d, p2n, p2d): (&str, f64, &str, f64) = match which {
        DNORM | PNORM | QNORM => ("mean", 0.0, "sd", 1.0),
        DPOIS | PPOIS => ("lambda", f64::NAN, "", 0.0),
        DBINOM | PBINOM => ("size", f64::NAN, "prob", f64::NAN),
        PBETA | DBETA | QBETA => ("shape1", f64::NAN, "shape2", f64::NAN),
        DT | PT | QT => ("df", f64::NAN, "", 0.0),
        DF | PF | QF => ("df1", f64::NAN, "df2", f64::NAN),
        DCAUCHY | PCAUCHY | QCAUCHY => ("location", 0.0, "scale", 1.0),
        DCHISQ | PCHISQ | QCHISQ => ("df", f64::NAN, "", 0.0),
        DEXP | PEXP | QEXP => ("rate", 1.0, "", 0.0),
        DGAMMA | PGAMMA | QGAMMA => ("shape", f64::NAN, "rate", 1.0),
        DGEOM | PGEOM | QGEOM => ("prob", f64::NAN, "", 0.0),
        DNBINOM | PNBINOM | QNBINOM => ("size", f64::NAN, "prob", f64::NAN),
        DWEIBULL | PWEIBULL | QWEIBULL => ("shape", f64::NAN, "scale", 1.0),
        QPOIS => ("lambda", f64::NAN, "", 0.0),
        QBINOM => ("size", f64::NAN, "prob", f64::NAN),
        DUNIF | PUNIF | QUNIF => ("min", 0.0, "max", 1.0),
        _ => unreachable!(),
    };
    // GNU's required-argument lattice exactly — parameters without
    // defaults raise the missing message naming the parameter exactly as
    // the wrapper's positional forcing arranges, ahead of the wrapper
    // arithmetic and the density validation. The NaN defaults in the
    // family table mark exactly the required positions, and nbinom's mu
    // alternative satisfies prob exactly as the wrapper arranges.
    let mu_supplied =
        matches!(which, DNBINOM | PNBINOM | QNBINOM) && named.iter().any(|(n, _)| n == "mu");
    if !p1n.is_empty() && p1d.is_nan() && lookup(p1n, 1).is_none() {
        return Err(RSignal::Error(EvalError::TypeError(Box::leak(
            format!("argument \"{}\" is missing, with no default", p1n).into_boxed_str(),
        ))));
    }
    if !p2n.is_empty() && p2d.is_nan() && lookup(p2n, 2).is_none() && !mu_supplied {
        return Err(RSignal::Error(EvalError::TypeError(Box::leak(
            format!("argument \"{}\" is missing, with no default", p2n).into_boxed_str(),
        ))));
    }
    // Wrapper warnings queue exactly as the deferred-warning discipline
    // arranges — the conflict-consistency and factor reciprocal warnings
    // flush once extraction completes because the validation closures
    // hold the heap across the extraction lattice.
    let mut queued_warnings: Vec<(String, Option<String>)> = Vec::new();
    // GNU's validation lattice over a parameter value exactly — the
    // direct density validation accepts logical, integer, and real
    // payloads exactly as isNumeric arranges, rejecting everything else
    // with the mathematical-function message.
    let validation_values = |v: ValueId| -> Result<Vec<f64>, RSignal> {
        match heap.object(v) {
            Some(RObject::Real(vals)) => Ok(vals.clone()),
            Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => Ok(vals
                .iter()
                .map(|&e| {
                    if e == i32::MIN {
                        f64::from_bits(r_core::object::NA_REAL_BITS)
                    } else {
                        e as f64
                    }
                })
                .collect()),
            _ => Err(math_function_err()),
        }
    };
    // GNU's wrapper arithmetic exactly — the exponential and gamma
    // closures evaluate `1/rate` at R level ahead of the .Call validation,
    // so the exponential family's rate discriminates through the
    // arithmetic lattice rather than the validation: character and list
    // operands fail the arithmetic itself exactly as the binary-operator
    // message arranges, NULL produces the length-zero numeric exactly as
    // 1/NULL arranges, and complex passes the arithmetic only to fail the
    // validation exactly as the mathematical-function message arranges.
    let param1s: Vec<f64> = if matches!(which, DEXP | PEXP | QEXP) {
        match lookup(p1n, 1) {
            Some(v) => match classify_wrapper_operand(heap, interner, v) {
                WrapperOperand::Numeric(vals) => vals,
                WrapperOperand::EmptyNumeric => Vec::new(),
                WrapperOperand::ValidationRejects => return Err(math_function_err()),
                WrapperOperand::ArithmeticFails => return Err(binary_operator_err()),
                WrapperOperand::FactorNa(len) => {
                    queued_warnings.push((
                        "'/' not meaningful for factors".to_string(),
                        Some("Ops.factor(1, rate)".to_string()),
                    ));
                    vec![f64::from_bits(r_core::object::NA_REAL_BITS); len]
                }
            },
            None => vec![p1d],
        }
    } else {
        real_vec(p1n, 1, p1d)?
    };
    let mut param2s: Vec<f64> = if matches!(which, DGAMMA | PGAMMA | QGAMMA) {
        // GNU's gamma wrapper exactly — scale defaults to the rate's
        // reciprocal evaluated at R level, so a missing scale puts the
        // rate through the arithmetic lattice exactly as the exponential
        // wrapper arranges. An explicit scale validates directly instead,
        // and rate and scale together multiply inside the consistency
        // test exactly as the specification lattice arranges. The
        // reciprocal arranges the scale values the kernels consume
        // directly — no second inversion.
        let scale_exact = named.iter().find(|(n, _)| n == "scale").map(|(_, v)| *v);
        let scale_partials: Vec<ValueId> = named
            .iter()
            .filter(|(n, _)| !n.is_empty() && "scale".starts_with(n.as_str()))
            .map(|(_, v)| *v)
            .collect();
        let scale_value = scale_exact.or_else(|| {
            if scale_partials.len() == 1 {
                Some(scale_partials[0])
            } else {
                None
            }
        });
        match scale_value {
            Some(sv) => {
                if let Some(rv) = lookup(p2n, 2) {
                    // The consistency multiplication arranges its own type
                    // failures exactly as the wrapper's arithmetic
                    // discriminates them — non-numeric operands fail the
                    // multiplication itself, NULL empties the comparison,
                    // and an indeterminate product reads as the missing
                    // TRUE/FALSE exactly as the if lattice arranges.
                    match (
                        classify_wrapper_operand(heap, interner, rv),
                        classify_wrapper_operand(heap, interner, sv),
                    ) {
                        (WrapperOperand::ArithmeticFails, _)
                        | (_, WrapperOperand::ArithmeticFails) => {
                            return Err(binary_operator_err());
                        }
                        (WrapperOperand::EmptyNumeric, _) | (_, WrapperOperand::EmptyNumeric) => {
                            return Err(EvalError::TypeError("argument is of length zero").into());
                        }
                        (WrapperOperand::ValidationRejects, _)
                        | (_, WrapperOperand::ValidationRejects) => {
                            return Err(math_function_err());
                        }
                        (WrapperOperand::FactorNa(_), _) | (_, WrapperOperand::FactorNa(_)) => {
                            return Err(EvalError::TypeError(
                                "missing value where TRUE/FALSE needed",
                            )
                            .into());
                        }
                        (WrapperOperand::Numeric(rates), WrapperOperand::Numeric(scales)) => {
                            let (Some(r), Some(s)) =
                                (rates.first().copied(), scales.first().copied())
                            else {
                                return Err(
                                    EvalError::TypeError("argument is of length zero").into()
                                );
                            };
                            let deviation = (r * s - 1.0).abs();
                            if deviation.is_nan() {
                                return Err(EvalError::TypeError(
                                    "missing value where TRUE/FALSE needed",
                                )
                                .into());
                            }
                            if deviation < 1e-15 {
                                // Consistent — the wrapper warns and
                                // proceeds with scale exactly as the
                                // specification lattice arranges, the
                                // warning attributing the original call.
                                let fname = match which {
                                    DGAMMA => "dgamma",
                                    PGAMMA => "pgamma",
                                    _ => "qgamma",
                                };
                                let inner: Vec<String> = arg_texts
                                    .iter()
                                    .map(|(tag, text)| {
                                        if tag.is_empty() {
                                            text.clone()
                                        } else {
                                            format!("{tag} = {text}")
                                        }
                                    })
                                    .collect();
                                queued_warnings.push((
                                    "specify 'rate' or 'scale' but not both".to_string(),
                                    Some(format!("{fname}({})", inner.join(", "))),
                                ));
                            } else {
                                return Err(EvalError::TypeError(
                                    "specify 'rate' or 'scale' but not both",
                                )
                                .into());
                            }
                        }
                    }
                }
                validation_values(sv)?
            }
            None => {
                match lookup(p2n, 2) {
                    Some(rv) => {
                        let rates = match classify_wrapper_operand(heap, interner, rv) {
                            WrapperOperand::Numeric(vals) => vals,
                            WrapperOperand::EmptyNumeric => Vec::new(),
                            WrapperOperand::ValidationRejects => return Err(math_function_err()),
                            WrapperOperand::ArithmeticFails => return Err(binary_operator_err()),
                            WrapperOperand::FactorNa(len) => {
                                queued_warnings.push((
                                    "'/' not meaningful for factors".to_string(),
                                    Some("Ops.factor(1, rate)".to_string()),
                                ));
                                vec![f64::from_bits(r_core::object::NA_REAL_BITS); len]
                            }
                        };
                        // scale = 1/rate exactly as the wrapper's lazy
                        // default arranges — one reciprocal, elementwise.
                        rates.iter().map(|r| 1.0 / r).collect()
                    }
                    None => vec![1.0 / p2d],
                }
            }
        }
    } else if p2n.is_empty() {
        vec![0.0]
    } else {
        real_vec(p2n, 2, p2d)?
    };
    // GNU's nbinom mu lattice exactly — when `mu` is supplied, route to
    // the native `*_mu` nmath kernels (preserving tail precision and
    // size = Inf -> Poisson limits without converting via size/(size+mu)).
    let mut nbinom_use_mu = false;
    if matches!(which, DNBINOM | PNBINOM | QNBINOM) {
        let mu_exact = named.iter().find(|(n, _)| n == "mu").map(|(_, v)| *v);
        if let Some(mv) = mu_exact {
            if lookup("prob", 2).is_some() {
                return Err(EvalError::TypeError("'prob' and 'mu' both specified").into());
            }
            param2s = validation_values(mv)?;
            nbinom_use_mu = true;
        }
    }
    // GNU's validation lattice exactly — non-numeric first arguments
    // raise the mathematical-function message exactly as the density
    // validation arranges.
    let xs: Vec<f64> = match heap.object(x_value) {
        Some(RObject::Real(vals)) => vals.clone(),
        Some(RObject::Integer(vals)) => vals
            .iter()
            .map(|&v| {
                if v == i32::MIN {
                    f64::from_bits(r_core::object::NA_REAL_BITS)
                } else {
                    v as f64
                }
            })
            .collect(),
        Some(RObject::Logical(vals)) => vals
            .iter()
            .map(|&v| {
                if v == i32::MIN {
                    f64::from_bits(r_core::object::NA_REAL_BITS)
                } else {
                    v as f64
                }
            })
            .collect(),
        _ => {
            return Err(
                EvalError::TypeError("Non-numeric argument to mathematical function").into(),
            );
        }
    };
    // GNU's ncp lattice exactly: beta carries it after both shapes, t
    // after df, F after both degrees of freedom, and chi-squared after
    // df — zero selects the central kernels exactly as the noncentral
    // entries arrange.
    let ncp_position = match which {
        PBETA | DBETA | QBETA => 3,
        DT | PT | QT | DCHISQ | PCHISQ | QCHISQ => 2,
        DF | PF | QF => 3,
        _ => usize::MAX,
    };
    let ncps: Vec<f64> = if ncp_position == usize::MAX {
        vec![0.0]
    } else {
        real_vec("ncp", ncp_position, 0.0)?
    };
    // GNU's positional formals exactly: each family carries lower.tail and
    // log.p after its distributional parameters — two-parameter families
    // with ncp place the flags at positions four and five, one-parameter
    // families at two and three.
    let param_count = (if p1n.is_empty() { 0 } else { 1 }) + (if p2n.is_empty() { 0 } else { 1 });
    let has_ncp_slot = matches!(
        which,
        PBETA | DBETA | QBETA | DT | PT | QT | DF | PF | QF | DCHISQ | PCHISQ | QCHISQ
    );
    let lt_position = 1 + param_count + if has_ncp_slot { 1 } else { 0 };
    // The density variants carry no lower.tail — their log flag occupies
    // the position the quantile and cumulative variants give lower.tail.
    let is_density = matches!(
        which,
        DNORM
            | DPOIS
            | DBINOM
            | DBETA
            | DT
            | DF
            | DCAUCHY
            | DCHISQ
            | DEXP
            | DGAMMA
            | DGEOM
            | DNBINOM
            | DWEIBULL
            | DUNIF
    );
    let log_position = if is_density {
        lt_position
    } else {
        lt_position + 1
    };
    let log_flag = logical_flag(&["log", "log.p"], log_position, false)?;
    let lower_flag = logical_flag(&["lower.tail"], lt_position, true)?;
    // The wrapper warnings flush exactly as the deferred-warning
    // discipline arranges — extraction is complete, so the validation
    // closures no longer hold the heap across this queue.
    if !queued_warnings.is_empty() {
        heap.conditions
            .pending_warnings
            .append(&mut queued_warnings);
    }
    // GNU's zero-length arrangement exactly — any empty input recycles
    // the lattice to length zero rather than answering scalar values.
    if xs.is_empty() || param1s.is_empty() || param2s.is_empty() || ncps.is_empty() {
        let empty = heap.alloc(RObject::Real(Vec::new()));
        return Ok(empty);
    }
    let out_len = xs
        .len()
        .max(param1s.len())
        .max(param2s.len())
        .max(ncps.len());
    let warnings = &mut heap.math.warnings;
    let mut produced_nan = false;
    let out: Vec<f64> = (0..out_len)
        .map(|i| {
            let x0 = xs[i % xs.len()];
            let param1 = param1s[i % param1s.len()];
            let param2 = param2s[i % param2s.len()];
            let ncp = ncps[i % ncps.len()];
            let x = x0;
            // GNU's SETUP_Math lattice exactly: any NA input answers the
            // canonical NA without entering the kernel; otherwise any NaN
            // input answers NaN the same way. Missing inputs therefore
            // never raise the wrapper's produced-NaN aggregate.
            let input_na = x0.to_bits() == r_core::object::NA_REAL_BITS
                || param1.to_bits() == r_core::object::NA_REAL_BITS
                || param2.to_bits() == r_core::object::NA_REAL_BITS
                || ncp.to_bits() == r_core::object::NA_REAL_BITS;
            let input_nan = x0.is_nan() || param1.is_nan() || param2.is_nan() || ncp.is_nan();
            if input_na {
                f64::from_bits(r_core::object::NA_REAL_BITS)
            } else if input_nan {
                f64::NAN
            } else {
                let value = match which {
                    DNORM => r_math::dist::normal::dnorm4_inner(x, param1, param2, log_flag),
                    PNORM => {
                        r_math::dist::normal::pnorm5_inner(x, param1, param2, lower_flag, log_flag)
                    }
                    QNORM => {
                        r_math::dist::normal::qnorm5_inner(x, param1, param2, lower_flag, log_flag)
                    }
                    DPOIS => r_math::dist::poisson::dpois_inner_with_warnings(
                        x, param1, log_flag, warnings,
                    ),
                    PPOIS => r_math::dist::poisson::ppois_inner_with_warnings(
                        x, param1, lower_flag, log_flag, warnings,
                    ),
                    DBINOM => r_math::dist::binomial::dbinom_inner_with_warnings(
                        x, param1, param2, log_flag, warnings,
                    ),
                    PBINOM => r_math::dist::binomial::pbinom_inner_with_warnings(
                        x, param1, param2, lower_flag, log_flag, warnings,
                    ),
                    DBETA => {
                        if ncp != 0.0 {
                            r_math::dist::nbeta::dnbeta_inner(x, param1, param2, ncp, log_flag)
                        } else {
                            r_math::dist::beta::dbeta_inner(x, param1, param2, log_flag)
                        }
                    }
                    PBETA => {
                        if ncp != 0.0 {
                            r_math::dist::nbeta::pnbeta_inner_with_warnings(
                                x, param1, param2, ncp, lower_flag, log_flag, warnings,
                            )
                        } else {
                            r_math::dist::beta::pbeta_inner_with_warnings(
                                x, param1, param2, lower_flag, log_flag, warnings,
                            )
                        }
                    }
                    QBETA => {
                        if ncp != 0.0 {
                            r_math::dist::nbeta::qnbeta_inner_with_warnings(
                                x, param1, param2, ncp, lower_flag, log_flag, warnings,
                            )
                        } else {
                            r_math::dist::beta::qbeta_inner_with_warnings(
                                x, param1, param2, lower_flag, log_flag, warnings,
                            )
                        }
                    }
                    DT => {
                        if ncp != 0.0 {
                            r_math::dist::nt_dist::dnt_inner_with_warnings(
                                x, param1, ncp, log_flag, warnings,
                            )
                        } else {
                            r_math::dist::t_dist::dt_inner(x, param1, log_flag)
                        }
                    }
                    PT => {
                        if ncp != 0.0 {
                            r_math::dist::nt_dist::pnt_inner_with_warnings(
                                x, param1, ncp, lower_flag, log_flag, warnings,
                            )
                        } else {
                            r_math::dist::t_dist::pt_inner_with_warnings(
                                x, param1, lower_flag, log_flag, warnings,
                            )
                        }
                    }
                    QT => {
                        if ncp != 0.0 {
                            r_math::dist::nt_dist::qnt_inner_with_warnings(
                                x, param1, ncp, lower_flag, log_flag, warnings,
                            )
                        } else {
                            r_math::dist::t_dist::qt_inner_with_warnings(
                                x, param1, lower_flag, log_flag, warnings,
                            )
                        }
                    }
                    DF => {
                        if ncp != 0.0 {
                            r_math::dist::nf_dist::dnf_inner_with_warnings(
                                x, param1, param2, ncp, log_flag, warnings,
                            )
                        } else {
                            r_math::dist::f_dist::df_inner(x, param1, param2, log_flag)
                        }
                    }
                    PF => {
                        if ncp != 0.0 {
                            r_math::dist::nf_dist::pnf_inner_with_warnings(
                                x, param1, param2, ncp, lower_flag, log_flag, warnings,
                            )
                        } else {
                            r_math::dist::f_dist::pf_inner(x, param1, param2, lower_flag, log_flag)
                        }
                    }
                    QF => {
                        if ncp != 0.0 {
                            r_math::dist::nf_dist::qnf_inner_with_warnings(
                                x, param1, param2, ncp, lower_flag, log_flag, warnings,
                            )
                        } else {
                            r_math::dist::f_dist::qf_inner(x, param1, param2, lower_flag, log_flag)
                        }
                    }
                    DCAUCHY => r_math::dist::cauchy::dcauchy_inner(x, param1, param2, log_flag),
                    PCAUCHY => {
                        r_math::dist::cauchy::pcauchy_inner(x, param1, param2, lower_flag, log_flag)
                    }
                    QCAUCHY => {
                        r_math::dist::cauchy::qcauchy_inner(x, param1, param2, lower_flag, log_flag)
                    }
                    DCHISQ => {
                        if ncp != 0.0 {
                            r_math::dist::nchisq::dnchisq_inner(x, param1, ncp, log_flag)
                        } else {
                            r_math::dist::chisq::dchisq_inner(x, param1, log_flag)
                        }
                    }
                    PCHISQ => {
                        if ncp != 0.0 {
                            r_math::dist::nchisq::pnchisq_inner_with_warnings(
                                x, param1, ncp, lower_flag, log_flag, warnings,
                            )
                        } else {
                            r_math::dist::chisq::pchisq_inner(x, param1, lower_flag, log_flag)
                        }
                    }
                    QCHISQ => {
                        if ncp != 0.0 {
                            r_math::dist::nchisq::qnchisq_inner_with_warnings(
                                x, param1, ncp, lower_flag, log_flag, warnings,
                            )
                        } else {
                            r_math::dist::chisq::qchisq_inner(x, param1, lower_flag, log_flag)
                        }
                    }
                    DEXP => r_math::dist::exponential::dexp_inner(x, 1.0 / param1, log_flag),
                    // rate inverts to the core's scale exactly as the d-variant.
                    PEXP => {
                        r_math::dist::exponential::pexp_inner(x, 1.0 / param1, lower_flag, log_flag)
                    }
                    QEXP => {
                        r_math::dist::exponential::qexp_inner(x, 1.0 / param1, lower_flag, log_flag)
                    }
                    // GNU's gamma wrapper hands the kernels the scale
                    // directly exactly as the .Call arranges — the reciprocal
                    // already evaluated once at extraction when only rate
                    // arrived, an explicit scale never inverting at all.
                    DGAMMA => r_math::dist::gamma::dgamma_inner(x, param1, param2, log_flag),
                    PGAMMA => {
                        r_math::dist::gamma::pgamma_inner(x, param1, param2, lower_flag, log_flag)
                    }
                    QGAMMA => {
                        r_math::dist::gamma::qgamma_inner(x, param1, param2, lower_flag, log_flag)
                    }
                    DGEOM => r_math::dist::geometric::dgeom_inner_with_warnings(
                        x, param1, log_flag, warnings,
                    ),
                    PGEOM => r_math::dist::geometric::pgeom_inner(x, param1, lower_flag, log_flag),
                    QGEOM => r_math::dist::geometric::qgeom_inner(x, param1, lower_flag, log_flag),
                    DNBINOM => {
                        if nbinom_use_mu {
                            r_math::dist::nbinom::dnbinom_mu_inner_with_warnings(
                                x, param1, param2, log_flag, warnings,
                            )
                        } else {
                            r_math::dist::nbinom::dnbinom_inner_with_warnings(
                                x, param1, param2, log_flag, warnings,
                            )
                        }
                    }
                    PNBINOM => {
                        if nbinom_use_mu {
                            r_math::dist::nbinom::pnbinom_mu_inner_with_warnings(
                                x, param1, param2, lower_flag, log_flag, warnings,
                            )
                        } else {
                            r_math::dist::nbinom::pnbinom_inner_with_warnings(
                                x, param1, param2, lower_flag, log_flag, warnings,
                            )
                        }
                    }
                    QNBINOM => {
                        if nbinom_use_mu {
                            r_math::dist::nbinom::qnbinom_mu_inner_with_warnings(
                                x, param1, param2, lower_flag, log_flag, warnings,
                            )
                        } else {
                            r_math::dist::nbinom::qnbinom_inner_with_warnings(
                                x, param1, param2, lower_flag, log_flag, warnings,
                            )
                        }
                    }
                    DWEIBULL => r_math::dist::weibull::dweibull_inner(x, param1, param2, log_flag),
                    PWEIBULL => r_math::dist::weibull::pweibull_inner(
                        x, param1, param2, lower_flag, log_flag,
                    ),
                    QWEIBULL => r_math::dist::weibull::qweibull_inner(
                        x, param1, param2, lower_flag, log_flag,
                    ),
                    QPOIS => r_math::dist::poisson::qpois_inner_with_warnings(
                        x, param1, lower_flag, log_flag, warnings,
                    ),
                    QBINOM => r_math::dist::binomial::qbinom_inner_with_warnings(
                        x, param1, param2, lower_flag, log_flag, warnings,
                    ),
                    DUNIF => r_math::dist::uniform::dunif_inner(x, param1, param2, log_flag),
                    PUNIF => {
                        r_math::dist::uniform::punif_inner(x, param1, param2, lower_flag, log_flag)
                    }
                    QUNIF => {
                        r_math::dist::uniform::qunif_inner(x, param1, param2, lower_flag, log_flag)
                    }
                    _ => unreachable!(),
                };
                if value.is_nan() {
                    produced_nan = true;
                }
                value
            }
        })
        .collect();
    // GNU's wrapper aggregate exactly — a produced NaN over input that
    // carried none raises the single "NaNs produced" after the per-element
    // mathlib warnings have queued; incoming NA/NaN never warns because
    // those elements bypassed the kernel above.
    if produced_nan {
        r_math::error::warn_nans_produced_to(&mut heap.math.warnings);
    }
    Ok(heap.alloc(RObject::Real(out)))
}

/// besselJ(x, nu) — GNU's vector-recycled wrapper exactly: inputs recycle
/// against the longer extent, incoming NA/NaN propagating silently, empty
/// input answering empty. Domain failures surface through the mathlib
/// queue per element with the produced-NaN aggregate emitted once after.
pub fn bessel_j_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    bessel_vector_primitive(heap, interner, args, caller_env, BesselKind::J)
}

#[derive(Clone, Copy)]
enum BesselKind {
    I,
    K,
    J,
    Y,
}

/// Shared GNU math2b/math3 vector lattice for the four Bessel primitives.
/// x and nu recycle pairwise, incoming NA/NaN propagates silently, and a
/// domain-produced NaN queues GNU's one aggregate warning after the scalar
/// mathlib warnings exactly as bessel_j_primitive arranges.
fn bessel_vector_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    kind: BesselKind,
) -> EvalResult {
    let names: &[&str] = match kind {
        BesselKind::I | BesselKind::K => &["x", "nu", "expo"],
        BesselKind::J | BesselKind::Y => &["x", "nu"],
    };
    let bound = bind_formals(heap, interner, args, caller_env, names)?;
    let vec_of = |v: Option<&ValueId>| -> Vec<f64> {
        match v {
            Some(id) => match heap.object(*id) {
                Some(RObject::Real(vals)) => vals.clone(),
                Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => vals
                    .iter()
                    .map(|&e| if e == i32::MIN { f64::NAN } else { e as f64 })
                    .collect(),
                _ => Vec::new(),
            },
            None => Vec::new(),
        }
    };
    let xs = vec_of(bound[0].as_ref());
    let nus = vec_of(bound[1].as_ref());
    if xs.is_empty() || nus.is_empty() {
        return Ok(heap.alloc(RObject::Real(Vec::new())));
    }
    let expo = match kind {
        BesselKind::I | BesselKind::K => vec_of(bound[2].as_ref()).first().copied().unwrap_or(1.0),
        BesselKind::J | BesselKind::Y => 1.0,
    };
    let n = xs.len().max(nus.len());
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let x = xs[i % xs.len()];
        let nu = nus[i % nus.len()];
        if x.is_nan() || nu.is_nan() {
            out.push(f64::NAN);
            continue;
        }
        out.push(match kind {
            BesselKind::I => r_math::special::bessel_i::bessel_i_with_warnings(
                x,
                nu,
                expo,
                &mut heap.math.warnings,
            ),
            BesselKind::K => r_math::special::bessel_k::bessel_k_with_warnings(
                x,
                nu,
                expo,
                &mut heap.math.warnings,
            ),
            BesselKind::J => {
                // GNU math2B routes every R-level besselJ through the
                // workspace variant exactly — the order-cap warning
                // carrying its `> 1e7;` clause.
                let nb = if nu.is_finite() {
                    // GNU math2B sizes the workspace off the absolute
                    // order exactly — negative orders recurring into
                    // their positive reflection inside the workspace.
                    (nu.abs().min(1e7) as usize) + 1
                } else {
                    1
                };
                let mut work = vec![0.0; nb];
                r_math::special::bessel_j::bessel_j_ex_with_warnings(
                    x,
                    nu,
                    &mut work,
                    &mut heap.math.warnings,
                )
            }
            BesselKind::Y => {
                r_math::special::bessel_y::bessel_y_with_warnings(x, nu, &mut heap.math.warnings)
            }
        });
    }
    let produced = out
        .iter()
        .enumerate()
        .any(|(i, v)| v.is_nan() && !xs[i % xs.len()].is_nan() && !nus[i % nus.len()].is_nan());
    if produced {
        r_math::error::warn_nans_produced_to(&mut heap.math.warnings);
    }
    Ok(heap.alloc(RObject::Real(out)))
}

pub fn bessel_i_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    bessel_vector_primitive(heap, interner, args, caller_env, BesselKind::I)
}

pub fn bessel_k_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    bessel_vector_primitive(heap, interner, args, caller_env, BesselKind::K)
}

pub fn bessel_y_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    bessel_vector_primitive(heap, interner, args, caller_env, BesselKind::Y)
}

/// qhyper(p, m, n, k) — three-parameter hypergeometric quantile, outside
/// the two-parameter dpq machinery.
pub fn qhyper_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = bind_formals(
        heap,
        interner,
        args,
        caller_env,
        &["x", "m", "n", "k", "lower.tail", "log.p"],
    )?;
    let positional: Vec<ValueId> = bound.iter().map(|s| s.unwrap_or(ValueId::NIL)).collect();
    let x = bound[0].ok_or(EvalError::TypeError("qhyper requires input"))?;
    let xs = numeric_vector(heap, x);
    let m = positional
        .get(1)
        .and_then(|v| first_real(heap, *v).ok())
        .unwrap_or(f64::NAN);
    let n = positional
        .get(2)
        .and_then(|v| first_real(heap, *v).ok())
        .unwrap_or(f64::NAN);
    let k = positional
        .get(3)
        .and_then(|v| first_real(heap, *v).ok())
        .unwrap_or(f64::NAN);
    let present = |v: &ValueId| {
        if *v == ValueId::NIL {
            None
        } else {
            logical_or_na(heap, *v)
        }
    };
    let lower = positional.get(4).and_then(present).unwrap_or(true);
    let logp = positional.get(5).and_then(present).unwrap_or(false);
    let out: Vec<f64> = xs
        .iter()
        .map(|&v| {
            r_math::dist::hypergeometric::qhyper_inner_with_warnings(
                v,
                m,
                n,
                k,
                lower,
                logp,
                &mut heap.math.warnings,
            )
        })
        .collect();
    Ok(heap.alloc(RObject::Real(out)))
}

/// phyper(x, m, n, k) — three-parameter hypergeometric CDF, mirroring
/// the quantile primitive exactly with the sign conventions inverted.
pub fn phyper_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = bind_formals(
        heap,
        interner,
        args,
        caller_env,
        &["x", "m", "n", "k", "lower.tail", "log.p"],
    )?;
    let positional: Vec<ValueId> = bound.iter().map(|s| s.unwrap_or(ValueId::NIL)).collect();
    let x = bound[0].ok_or(EvalError::TypeError("phyper requires input"))?;
    let xs = numeric_vector(heap, x);
    let m = positional
        .get(1)
        .and_then(|v| first_real(heap, *v).ok())
        .unwrap_or(f64::NAN);
    let n = positional
        .get(2)
        .and_then(|v| first_real(heap, *v).ok())
        .unwrap_or(f64::NAN);
    let k = positional
        .get(3)
        .and_then(|v| first_real(heap, *v).ok())
        .unwrap_or(f64::NAN);
    let present = |v: &ValueId| {
        if *v == ValueId::NIL {
            None
        } else {
            logical_or_na(heap, *v)
        }
    };
    let lower = positional.get(4).and_then(present).unwrap_or(true);
    let logp = positional.get(5).and_then(present).unwrap_or(false);
    let out: Vec<f64> = xs
        .iter()
        .map(|&v| {
            r_math::dist::hypergeometric::phyper_inner_with_warnings(
                v,
                m,
                n,
                k,
                lower,
                logp,
                &mut heap.math.warnings,
            )
        })
        .collect();
    Ok(heap.alloc(RObject::Real(out)))
}

/// dhyper(x, m, n, k) — three-parameter hypergeometric density.
pub fn dhyper_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = bind_formals(
        heap,
        interner,
        args,
        caller_env,
        &["x", "m", "n", "k", "log"],
    )?;
    let positional: Vec<ValueId> = bound.iter().map(|s| s.unwrap_or(ValueId::NIL)).collect();
    let x = bound[0].ok_or(EvalError::TypeError("dhyper requires input"))?;
    let xs = numeric_vector(heap, x);
    // GNU's recycling lattice exactly — parameters iterate against the
    // input exactly as the vectorized arrangement arranges.
    let vec_of = |v: Option<&ValueId>| -> Vec<f64> {
        match v {
            Some(id) => match heap.object(*id) {
                Some(RObject::Real(vals)) => vals.clone(),
                Some(RObject::Integer(vals)) => vals
                    .iter()
                    .map(|&e| if e == i32::MIN { f64::NAN } else { e as f64 })
                    .collect(),
                Some(RObject::Logical(vals)) => vals
                    .iter()
                    .map(|&e| if e == i32::MIN { f64::NAN } else { e as f64 })
                    .collect(),
                _ => vec![f64::NAN],
            },
            None => vec![f64::NAN],
        }
    };
    let ms = vec_of(positional.get(1));
    let ns = vec_of(positional.get(2));
    let ks = vec_of(positional.get(3));
    let present4 = |v: &ValueId| {
        if *v == ValueId::NIL {
            None
        } else {
            logical_or_na(heap, *v)
        }
    };
    let logp = positional.get(4).and_then(present4).unwrap_or(false);
    let out_len = xs.len().max(ms.len()).max(ns.len()).max(ks.len());
    if xs.is_empty() || ms.is_empty() || ns.is_empty() || ks.is_empty() {
        return Ok(heap.alloc(RObject::Real(Vec::new())));
    }
    let out: Vec<f64> = (0..out_len)
        .map(|i| {
            r_math::dist::hypergeometric::dhyper_inner_with_warnings(
                xs[i % xs.len()],
                ms[i % ms.len()],
                ns[i % ns.len()],
                ks[i % ks.len()],
                logp,
                &mut heap.math.warnings,
            )
        })
        .collect();
    Ok(heap.alloc(RObject::Real(out)))
}

/// ptukey(q, nmeans, df, nranges) — the studentized range CDF; the core
/// takes nranges ahead of nmeans, inverted at this boundary.
pub fn ptukey_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = bind_formals(
        heap,
        interner,
        args,
        caller_env,
        &["q", "nmeans", "df", "nranges", "lower.tail", "log.p"],
    )?;
    let positional: Vec<ValueId> = bound.iter().map(|s| s.unwrap_or(ValueId::NIL)).collect();
    let x = bound[0].ok_or(EvalError::TypeError("ptukey requires input"))?;
    let xs = numeric_vector(heap, x);
    let nmeans = positional
        .get(1)
        .and_then(|v| first_real(heap, *v).ok())
        .unwrap_or(f64::NAN);
    let df = positional
        .get(2)
        .and_then(|v| first_real(heap, *v).ok())
        .unwrap_or(f64::NAN);
    let nranges = positional
        .get(3)
        .and_then(|v| first_real(heap, *v).ok())
        .unwrap_or(1.0);
    let present = |v: &ValueId| {
        if *v == ValueId::NIL {
            None
        } else {
            logical_or_na(heap, *v)
        }
    };
    let lower = positional.get(4).and_then(present).unwrap_or(true);
    let logp = positional.get(5).and_then(present).unwrap_or(false);
    let out: Vec<f64> = xs
        .iter()
        .map(|&v| {
            r_math::dist::tukey::ptukey_inner_with_warnings(
                v,
                nranges,
                nmeans,
                df,
                lower,
                logp,
                &mut heap.math.warnings,
            )
        })
        .collect();
    Ok(heap.alloc(RObject::Real(out)))
}
