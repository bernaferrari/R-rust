use std::cell::Cell;

use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::RObject;

use super::base::{s4_class_of, s4_deparse_slots};
use super::context::DeparseCtx;
use super::{DELAYPROMISES, QUOTEEXPRESSIONS, SHOWATTRIBUTES, USESOURCE};

/// GNU's `d->sourceable` flag from deparse.c — false whenever deparsing
/// visits an un-reconstructible object (environment, external pointer,
/// weak reference, bytecode) or a language object carrying attributes
/// (such as formulas carrying `.Environment` or calls carrying `srcref`).
pub fn deparse_is_sourceable(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    control: u32,
) -> bool {
    let failure = Cell::new(None);
    let retained = Cell::new(0);
    deparse_sourceable_walk(
        DeparseCtx::new(control, &failure, &retained),
        heap,
        interner,
        value,
    ) && failure.get().is_none()
}

fn deparse_sourceable_walk(
    ctx: DeparseCtx<'_>,
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> bool {
    let Some((entry, _)) = ctx.enter(heap, value) else {
        return false;
    };
    let value = entry.value;
    let ctx = DeparseCtx {
        ancestors: Some(&entry),
        ..ctx
    };
    if value == ValueId::NIL || value == ValueId::MISSING {
        return true;
    }
    if value == ValueId::EMPTY_ENV {
        return false;
    }
    if let Some(RObject::Promise { expr, .. }) = heap.object(value) {
        return deparse_sourceable_walk(
            ctx,
            heap,
            interner,
            crate::eval::unwrap_bytecode_expr(heap, *expr),
        );
    }
    if !ctx.skip_s4
        && let Some(class) = s4_class_of(heap, interner, value)
    {
        let child_ctx = ctx.without_skip_s4();
        let attrs = s4_deparse_slots(ctx, heap, interner, value, &class);
        let has_s3_class = attrs.iter().any(|(name, _)| name == ".S3Class");
        let is_pure_s4 = matches!(heap.object(value), Some(RObject::S4Object));
        if !is_pure_s4 {
            // GNU deparse.c passes the positional payload through asS3().
            // Unlike .Data, it retains a class attribute. A language object
            // with attributes cannot be reconstructed from its call alone.
            if has_s3_class && matches!(heap.object(value), Some(RObject::Language { .. })) {
                return false;
            }
            let mut payload_ctx = child_ctx;
            payload_ctx.skip_s4 = true;
            if !deparse_sourceable_walk(payload_ctx, heap, interner, value) {
                return false;
            }
        }
        for (slot_name, slot_val) in attrs {
            if has_s3_class && slot_name == ".Environment" {
                continue;
            }
            if !deparse_sourceable_walk(child_ctx, heap, interner, slot_val) {
                return false;
            }
        }
        return true;
    }
    // The .Data payload excludes its owner's attributes. Its children
    // still use their own classes and attributes.
    let attrib = if ctx.skip_s4 {
        ValueId::NIL
    } else {
        heap.get(value).map_or(ValueId::NIL, |slot| slot.attrib)
    };
    let ctx = ctx.without_skip_s4();
    match heap.object(value) {
        Some(
            RObject::Environment { .. }
            | RObject::External(_)
            | RObject::WeakRef { .. }
            | RObject::Bytecode(_),
        ) => return false,
        Some(RObject::Language { car, cdr, .. }) => {
            if attrib != ValueId::NIL {
                return false;
            }
            let is_tilde = matches!(
                heap.object(*car),
                Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "~"
            );
            let mut lang_ctx = ctx;
            if ctx.control & QUOTEEXPRESSIONS != 0 {
                if is_tilde {
                    lang_ctx.control &= !QUOTEEXPRESSIONS;
                } else {
                    lang_ctx.control &= !(QUOTEEXPRESSIONS | SHOWATTRIBUTES | DELAYPROMISES);
                }
            }
            if !deparse_sourceable_walk(lang_ctx, heap, interner, *car) {
                return false;
            }
            let mut cursor = *cdr;
            for _ in 0..ctx.spine_len(heap, cursor) {
                match heap.object(cursor) {
                    Some(RObject::Pairlist {
                        car: item,
                        cdr: next,
                        ..
                    }) => {
                        if !deparse_sourceable_walk(lang_ctx, heap, interner, *item) {
                            return false;
                        }
                        cursor = *next;
                    }
                    _ => break,
                }
            }
            return true;
        }
        Some(RObject::Closure { formals, body, .. }) => {
            if ctx.control & USESOURCE != 0
                && crate::attrib::get_attrib_public(heap, interner, value, "srcref").is_some()
            {
                return true;
            }
            let mut clos_ctx = ctx;
            clos_ctx.control &= !(QUOTEEXPRESSIONS | SHOWATTRIBUTES | DELAYPROMISES | USESOURCE);
            if !deparse_sourceable_walk(clos_ctx, heap, interner, *formals) {
                return false;
            }
            if !deparse_sourceable_walk(clos_ctx, heap, interner, *body) {
                return false;
            }
        }
        Some(RObject::List(items)) => {
            for &item in items {
                if !deparse_sourceable_walk(ctx, heap, interner, item) {
                    return false;
                }
            }
        }
        Some(RObject::Expression(items)) => {
            let mut expr_ctx = ctx;
            expr_ctx.control &= !(QUOTEEXPRESSIONS | SHOWATTRIBUTES | DELAYPROMISES);
            for &item in items {
                if !deparse_sourceable_walk(expr_ctx, heap, interner, item) {
                    return false;
                }
            }
        }
        Some(RObject::Pairlist { .. }) => {
            let mut cursor = value;
            for _ in 0..ctx.spine_len(heap, cursor) {
                match heap.object(cursor) {
                    Some(RObject::Pairlist { car, cdr, .. }) => {
                        if !deparse_sourceable_walk(ctx, heap, interner, *car) {
                            return false;
                        }
                        cursor = *cdr;
                    }
                    _ => break,
                }
            }
        }
        _ => {}
    }
    if ctx.control & SHOWATTRIBUTES != 0 && attrib != ValueId::NIL {
        let mut cursor = attrib;
        for _ in 0..ctx.spine_len(heap, cursor) {
            match heap.object(cursor) {
                Some(RObject::Pairlist { car, cdr, tag }) => {
                    let skip_srcref = matches!(
                        heap.object(*tag),
                        Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "srcref"
                    ) && matches!(
                        heap.object(value),
                        Some(RObject::Closure { .. })
                    );
                    if !skip_srcref && !deparse_sourceable_walk(ctx, heap, interner, *car) {
                        return false;
                    }
                    cursor = *cdr;
                }
                _ => break,
            }
        }
    }
    true
}
