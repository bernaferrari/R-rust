//! Baked adapters have owned, typed declarations, not executable addresses.
//! No unregistered address is converted to a Rust function. A host loader
//! would need its own unsafe ABI, declaration validation and unload leases.

use super::*;
#[cfg(test)]
use crate::packages::NativeRoutineRegistration;

const INVALID_ADDRESS: &str = "NULL value passed as symbol address";
const INVALID_SYMBOL: &str =
    "first argument must be a string (of length 1) or native symbol reference";

// GNU dotcode.c bounds .Call, .C and .Fortran independently of the
// registered arity. .External receives a pairlist without this bound.
const MAX_ARGS: usize = 65;

fn empty_argument(position: usize) -> RSignal {
    EvalError::Condition(format!("argument {position} is empty")).into()
}

fn check_registration(
    heap: &Heap,
    address: ValueId,
    interface: &str,
    actual: usize,
) -> Result<(), RSignal> {
    let Some(reg) = native_registration_of(heap, address) else {
        let message = if matches!(heap.object(address), Some(RObject::External(_))) {
            INVALID_ADDRESS
        } else {
            INVALID_SYMBOL
        };
        return Err(EvalError::TypeError(message).into());
    };
    if reg.interface != interface || reg.arity < -1 {
        return Err(EvalError::TypeError(INVALID_ADDRESS).into());
    }
    if interface != "External" && actual > MAX_ARGS {
        return Err(EvalError::TypeError("too many arguments in foreign function call").into());
    }
    if let Ok(n) = usize::try_from(reg.arity)
        && n != actual
    {
        return Err(incorrect_foreign_count(reg.symbol, actual, n));
    }
    Ok(()) // GNU uses -1 for variable arity.
}

type Actual = (ValueId, ValueId, ValueId);

// pkgtrim examines the next node and advances once after unlinking it.
// Consecutive PACKAGE tags can leave an ordinary positional argument.
// A trailing skipped PACKAGE is GNU's singleton case, returning nil.
fn trim_package(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: &mut Vec<Actual>,
    caller_env: ValueId,
) -> Result<Option<ValueId>, RSignal> {
    let mut package = None;
    let mut used = 0;
    let mut skip = false;
    let mut keep = 0;
    for i in 0..args.len() {
        let (_, tag, value) = args[i];
        let last = i + 1 == args.len();
        if (skip && !last) || pairlist_tag_text(heap, interner, tag) != "PACKAGE" {
            args[keep] = args[i];
            keep += 1;
            skip = false;
            continue;
        }
        used += 1;
        if used == 2 {
            conditions::signal_warning(
                heap,
                interner,
                "'PACKAGE' used more than once",
                caller_env,
            )?;
        }
        if !matches!(heap.object(value), Some(RObject::String(names)) if names.len() == 1) {
            return Err(
                EvalError::TypeError("PACKAGE argument must be a single character string").into(),
            );
        }
        package = Some(value);
        if skip && last {
            keep = 0;
        }
        skip = true;
    }
    args.truncate(keep);
    Ok(package)
}

fn unresolved_name(
    interface: &str,
    heap: &Heap,
    interner: &SymbolInterner,
    name: ValueId,
    package: Option<ValueId>,
) -> RSignal {
    let text = |id| {
        let RObject::String(values) = heap.object(id)? else {
            return None;
        };
        let s = interner.string_text(*values.first()?);
        Some(if s == "\0NA" { "NA" } else { s })
    };
    let Some(name) = text(name) else {
        return EvalError::TypeError(INVALID_SYMBOL).into();
    };
    let message = if let Some(package) = package.and_then(text) {
        let package = if interface == "Fortran" {
            package
        } else {
            package.strip_prefix("package:").unwrap_or(package)
        };
        if package.is_empty() {
            return EvalError::TypeError("PACKAGE = \"\" is invalid").into();
        }
        format!("\"{name}\" not available for .{interface}() for package \"{package}\"")
    } else {
        let family = if interface == "Fortran" {
            "Fortran"
        } else {
            "C"
        };
        format!("{family} symbol name \"{name}\" not in load table")
    };
    EvalError::Condition(message).into()
}

// naokfind consumes all PACKAGE and DUP controls. Only the final NAOK
// affects validation and the adapter's missing-value checks.
fn trim_buffers(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: &mut Vec<Actual>,
    caller_env: ValueId,
) -> Result<(usize, Option<ValueId>), RSignal> {
    let mut package = None;
    let mut packages = 0;
    let mut naoks = 0;
    let mut dups = 0;
    let mut naok = None;
    let mut keep = 0;
    for i in 0..args.len() {
        let (_, tag, value) = args[i];
        let duplicate = match pairlist_tag_text(heap, interner, tag).as_str() {
            "PACKAGE" => {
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
                package = Some(value);
                packages += 1;
                (packages > 2).then_some("'PACKAGE' used more than once")
            }
            "DUP" => {
                dups += 1;
                (dups == 2).then_some("'DUP' used more than once")
            }
            "NAOK" => {
                naok = Some(args[i]);
                naoks += 1;
                (naoks == 2).then_some("'NAOK' used more than once")
            }
            "ENCODING" => Some("ENCODING is defunct and will be ignored"),
            _ => {
                args[keep] = args[i];
                keep += 1;
                None
            }
        };
        if let Some(message) = duplicate {
            conditions::signal_warning(heap, interner, message, caller_env)?;
        }
    }
    args.truncate(keep);
    if let Some(control) = naok {
        dotcode_naok_value(heap, control.2)?;
        args.push(control);
    }
    Ok((keep, package))
}

// dotcode.c uses errorcall for call shape, address and arity. Argument
// evaluation and PACKAGE validation keep their own diagnostic context.
fn registration_error(heap: &mut Heap, interner: &SymbolInterner, error: RSignal) -> RSignal {
    let call = heap.eval.primitive_call;
    r_core::eval::set_error_call(heap, interner, call);
    error
}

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
        return Err(registration_error(
            heap,
            interner,
            EvalError::TypeError("'.NAME' is missing").into(),
        ));
    };
    if expr == ValueId::MISSING {
        return Err(registration_error(heap, interner, empty_argument(1)));
    }
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    roots.protect(caller_env);
    let first = eval(heap, interner, expr, caller_env)?;
    let first = roots.protect(force_if_promise(heap, interner, first)?);
    let tagged = raw_args_tagged(heap, rest);
    if tag != ValueId::NIL || tagged.iter().any(|(expr, _)| *expr == ValueId::MISSING) {
        // GNU evaluates actuals from left to right before check1arg2.
        for (index, (expr, _)) in tagged.iter().enumerate() {
            if *expr == ValueId::MISSING {
                return Err(registration_error(
                    heap,
                    interner,
                    empty_argument(index + 2),
                ));
            }
            let v = eval(heap, interner, *expr, caller_env)?;
            roots.protect(force_if_promise(heap, interner, v)?);
        }
        return Err(registration_error(
            heap,
            interner,
            EvalError::TypeError("the first argument should not be named").into(),
        ));
    }
    // External and base's forceSymbols registrations require an address.
    // Preserve the separate string aliases used by other Rust adapters.
    let unresolved = match heap.object(first) {
        Some(RObject::String(_)) if matches!(primitive, DOT_EXTERNAL | DOT_EXTERNAL2) => true,
        Some(RObject::String(names)) if matches!(primitive, DOT_FORTRAN | DOT_CALL) => {
            names.first().is_some_and(|id| {
                crate::packages::BASE_REGISTRATIONS
                    .iter()
                    .any(|entry| entry.symbol == interner.string_text(*id))
            })
        }
        _ => false,
    };
    let address = match heap.object(first) {
        _ if unresolved => first,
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
    let has_controls = tagged.iter().any(|&(_, tag)| {
        if tag == ValueId::NIL {
            return false;
        }
        match pairlist_tag_text(heap, interner, tag).as_str() {
            "PACKAGE" => true,
            "DUP" | "NAOK" | "ENCODING" => buffers,
            _ => false,
        }
    });
    let mut rest = rest;
    // On the common admitted path the adapter evaluates its own arguments.
    // Controls and errors must follow eager evaluation, even on arity failure.
    if has_controls || check_registration(heap, address, interface, tagged.len()).is_err() {
        let mut evaluated = Vec::with_capacity(tagged.len());
        for (expr, tag) in tagged {
            let value = eval(heap, interner, expr, caller_env)?;
            let value = roots.protect(force_if_promise(heap, interner, value)?);
            evaluated.push((expr, tag, value));
        }
        let (actual, package) = if buffers {
            trim_buffers(heap, interner, &mut evaluated, caller_env)?
        } else {
            let package = trim_package(heap, interner, &mut evaluated, caller_env)?;
            (evaluated.len(), package)
        };
        if unresolved {
            let error = unresolved_name(interface, heap, interner, first, package);
            return Err(registration_error(heap, interner, error));
        }
        check_registration(heap, address, interface, actual)
            .map_err(|error| registration_error(heap, interner, error))?;
        rest = ValueId::NIL;
        for (expr, tag, value) in evaluated.into_iter().rev() {
            let car = heap.alloc(RObject::Promise {
                expr,
                env: caller_env,
                value,
            });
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
            let missing = value_pairlist(&mut heap, &[symbol, ValueId::MISSING]);
            let rejected = invoke(
                &mut heap,
                &mut interner,
                DOT_CALL,
                missing,
                ValueId::EMPTY_ENV,
                |_, _, _| panic!("empty argument reached the callback"),
            );
            assert!(rejected.is_err());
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
                    // A callback can retire its provider. The in-flight owned
                    // declaration survives but no future dispatch may use it.
                    heap.packages.package_registry.remove(declaration.package);
                    assert!(native_registration_of(heap, address).is_none());
                    assert_eq!(declaration.symbol, "counter");
                    assert_eq!(declaration.interface, "Call");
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
