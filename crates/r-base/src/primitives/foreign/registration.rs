//! Baked adapters have owned, typed declarations, not executable addresses.
//! No unregistered address is converted to a Rust function. A host loader
//! would need its own unsafe ABI, declaration validation and unload leases.

use super::*;
#[cfg(test)]
use crate::packages::NativeRoutineRegistration;

const INVALID_ADDRESS: &str = "NULL value passed as symbol address";
const INVALID_SYMBOL: &str =
    "first argument must be a string (of length 1) or native symbol reference";

// Resolve the first expression exactly once. Pass the authenticated address
// itself to adapters, never the list that user code can mutate while forcing
// a later argument.
pub(super) fn invoke(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    primitive: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
    dispatch: impl FnOnce(&mut Heap, &mut SymbolInterner, ValueId) -> EvalResult,
) -> EvalResult {
    let Some((expr, rest, tag)) = pairlist_parts(heap, args) else {
        return dispatch(heap, interner, args);
    };
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    roots.protect(caller_env);
    let first = eval(heap, interner, expr, caller_env)?;
    let first = roots.protect(force_if_promise(heap, interner, first)?);
    let address = match heap.object(first) {
        Some(RObject::List(items)) => items.get(1).copied().unwrap_or(ValueId::NIL),
        Some(RObject::External(_)) => first,
        // Existing pure-Rust primitive aliases do not load host symbols.
        Some(RObject::String(_) | RObject::Primitive(_) | RObject::Symbol { .. }) => {
            let car = roots.protect(heap.alloc(RObject::Promise {
                expr,
                env: caller_env,
                value: first,
            }));
            let args = roots.protect(heap.alloc(RObject::Pairlist {
                car,
                cdr: rest,
                tag,
            }));
            return dispatch(heap, interner, args);
        }
        _ => ValueId::NIL,
    };
    roots.protect(address);
    let interface = match primitive {
        DOT_C => "C",
        DOT_FORTRAN => "Fortran",
        DOT_CALL => "Call",
        DOT_EXTERNAL | DOT_EXTERNAL2 | EXTERNAL_GRAPHICS => "External",
        _ => return Err(EvalError::TypeError(INVALID_SYMBOL).into()),
    };
    let buffers = matches!(primitive, DOT_C | DOT_FORTRAN);
    let tagged = raw_args_tagged(heap, rest);
    let mut actual = 0;
    let mut has_controls = false;
    for &(_, tag) in &tagged {
        match pairlist_tag_text(heap, interner, tag).as_str() {
            "PACKAGE" => has_controls = true,
            "DUP" | "NAOK" | "ENCODING" if buffers => has_controls = true,
            _ => actual += 1,
        }
    }
    let admission = match native_registration_of(heap, address) {
        None if !matches!(heap.object(address), Some(RObject::External(_))) => {
            Err(EvalError::TypeError(INVALID_SYMBOL).into())
        }
        Some(reg) if reg.interface == interface && reg.arity >= -1 => {
            match usize::try_from(reg.arity) {
                Ok(n) if n != actual => Err(incorrect_foreign_count(reg.symbol, actual, n)),
                _ => Ok(()), // GNU uses -1 for variable arity.
            }
        }
        _ => Err(EvalError::TypeError(INVALID_ADDRESS).into()),
    };
    // GNU eagerly evaluates all arguments before rejecting a declaration.
    // For the common admitted path the adapter itself does that work.
    let mut rest = rest;
    if admission.is_err() || has_controls {
        let mut evaluated = Vec::with_capacity(tagged.len());
        for (expr, tag) in tagged {
            let value = eval(heap, interner, expr, caller_env)?;
            let value = roots.protect(force_if_promise(heap, interner, value)?);
            evaluated.push((expr, tag, value));
        }
        // Control diagnostics follow evaluation, even on arity errors.
        let mut forwarded = Vec::new();
        for (expr, tag, value) in evaluated {
            if pairlist_tag_text(heap, interner, tag) == "PACKAGE" {
                if buffers {
                    match heap.object(value) {
                        Some(RObject::String(names)) if !names.is_empty() => (),
                        Some(RObject::String(_)) => {
                            return Err(EvalError::TypeError(
                                "'Rf_translateChar' must be called on a CHARSXP, but got 'NULL'",
                            )
                            .into());
                        }
                        _ => {
                            return Err(EvalError::Condition(format!(
                                "incorrect type ({}) of PACKAGE argument\n",
                                types::type_name(heap, value),
                            ))
                            .into());
                        }
                    }
                } else if !matches!(heap.object(value), Some(RObject::String(names)) if names.len() == 1)
                {
                    return Err(EvalError::TypeError(
                        "PACKAGE argument must be a single character string",
                    )
                    .into());
                }
            } else if admission.is_ok() || buffers {
                // Forward an already forced argument without evaluating a
                // language object returned by the original expression.
                let cached = roots.protect(heap.alloc(RObject::Promise {
                    expr,
                    env: caller_env,
                    value,
                }));
                forwarded.push((cached, tag));
            }
        }
        if buffers && admission.is_err() && has_controls {
            strip_dotcode_controls(heap, interner, &forwarded, caller_env)?;
        }
        admission?;
        rest = ValueId::NIL;
        for (car, tag) in forwarded.into_iter().rev() {
            rest = heap.alloc(RObject::Pairlist {
                car,
                cdr: rest,
                tag,
            });
        }
    }
    let checked = roots.protect(heap.alloc(RObject::Pairlist {
        car: address,
        cdr: rest,
        tag,
    }));
    dispatch(heap, interner, checked)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_compatible_registrations_reach_the_callback() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let mut calls = 0;
        for (arity, interface, accepted) in [
            (2, "Call", false),
            (0, "Call", false),
            (1, "External", false),
            (-2, "Call", false),
            (-1, "Call", true),
            (1, "Call", true),
        ] {
            let registration = NativeRoutineRegistration {
                package: "test",
                binding: "C_counter",
                symbol: "counter",
                interface,
                arity,
            };
            let symbol =
                crate::packages::make_native_symbol_object(&mut heap, &mut interner, &registration);
            let ns = r_core::env::new_environment(&mut heap, ValueId::EMPTY_ENV);
            r_core::env::define(
                &mut heap,
                ns,
                interner.intern_symbol(registration.binding),
                symbol,
            )
            .unwrap();
            heap.register_loaded_namespace(registration.package, ns);
            let value = heap.alloc(RObject::Integer(vec![1]));
            let args = value_pairlist(&mut heap, &[symbol, value]);
            let before = calls;
            let result = invoke(
                &mut heap,
                &mut interner,
                DOT_CALL,
                args,
                ValueId::EMPTY_ENV,
                |heap, _, checked| {
                    calls += 1;
                    let (address, _, _) = pairlist_parts(heap, checked).unwrap();
                    let declaration = native_registration_of(heap, address).unwrap();
                    assert_eq!(declaration.arity, arity);
                    Ok(value)
                },
            );
            assert_eq!(result.is_ok(), accepted);
            assert_eq!(calls - before, usize::from(accepted));
            heap.packages.package_registry.remove(registration.package);
            let result = invoke(
                &mut heap,
                &mut interner,
                DOT_CALL,
                args,
                ValueId::EMPTY_ENV,
                |_, _, _| panic!("retired registration reached its provider"),
            );
            assert!(result.is_err());
        }
    }
}
