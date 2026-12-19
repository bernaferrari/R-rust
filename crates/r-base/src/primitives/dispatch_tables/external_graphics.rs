//! `.External.graphics` native routine dispatch.

use super::super::{coercion, contour_grid, layers, surface};
use crate::packages::native_registration_of;
use r_core::eval::{EvalError, EvalResult, RSignal, eval, force_if_promise};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{eval_args, pairlist_parts, string_operand};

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

pub(super) fn call(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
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
        operands[0] = roots.protect(coercion::graphics_annotation(heap, interner, operands[0])?);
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
    let name = string_operand(heap, interner, operands[0]).unwrap_or_else(|| "unknown".to_string());
    Err(RSignal::Error(EvalError::Condition(format!(
        "'{name}' not in load table"
    ))))
}
