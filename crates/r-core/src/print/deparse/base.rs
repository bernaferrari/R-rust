use crate::eval::EvalError;
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::RObject;

use super::atomic::{
    assemble_atomic, deparse_complex_elements, deparse_int_elements, deparse_real_elements,
    deparse_scipen, deparse_string_elements, is_integer_sequence,
};
use super::context::{
    DeparseCtx, LAYOUT_ATOMIC_C, LAYOUT_FIRST_ELEMENT, LAYOUT_NL, LAYOUT_NO_BREAK,
};
use super::core::{deparse_at_depth, deparse_base_ignoring_names};
use super::language::{deparse_closure_body, deparse_language};
use super::names::{character_literal, deparse_name, scalar_missing_string};
use super::{DELAYPROMISES, QUOTEEXPRESSIONS, SHOWATTRIBUTES, USESOURCE};

pub(super) fn deparse_base(
    ctx: DeparseCtx<'_>,
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    depth: u32,
) -> String {
    // Promises deparse as their source expression exactly as GNU's call
    // deparsing arranges — method dispatch forwarding carries the forced
    // promise in the visible call, and the original symbol answers the
    // attribution rendering `print.zz(x)` exactly as the oracle deparses.
    if let Some(RObject::Promise { expr, .. }) = heap.object(value) {
        let expr = crate::eval::unwrap_bytecode_expr(heap, *expr);
        return deparse_at_depth(ctx, heap, interner, expr, depth + 1);
    }

    // S4 objects deparse as their constructing new() call exactly as GNU —
    // class name first, slots in declaration order, plus `.Data = <payload>` (or positional payload for .S3Class
    // wrappers) when the object is not a pure S4Object.
    if !ctx.skip_s4
        && let Some(class_text) = s4_class_of(heap, interner, value)
    {
        let child_ctx = ctx.without_skip_s4();
        let attr_slots = s4_deparse_slots(ctx, heap, interner, value, &class_text);
        let is_pure_s4 = matches!(heap.object(value), Some(RObject::S4Object));
        let has_s3_class = attr_slots.iter().any(|(n, _)| n == ".S3Class");
        let mut parts: Vec<String> = Vec::new();
        if !is_pure_s4 && !has_s3_class {
            let mut payload_ctx = child_ctx;
            payload_ctx.skip_s4 = true;
            let payload_text =
                deparse_base_ignoring_names(payload_ctx, heap, interner, value, depth);
            parts.push(format!(".Data = {payload_text}"));
        }
        for (slot_name, slot_val) in &attr_slots {
            if !is_pure_s4
                && slot_name == "names"
                && matches!(heap.object(value), Some(RObject::List(_)))
            {
                continue;
            }
            if has_s3_class && slot_name == ".Environment" {
                continue;
            }
            let val_text = if matches!(
                heap.object(*slot_val),
                Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "\u{1}NULL\u{1}"
            ) {
                "NULL".to_string()
            } else {
                deparse_at_depth(child_ctx, heap, interner, *slot_val, depth + 1)
            };
            parts.push(format!("{} = {}", deparse_name(slot_name), val_text));
        }
        if !is_pure_s4 && has_s3_class {
            let mut payload_ctx = child_ctx;
            payload_ctx.skip_s4 = true;
            let payload_text =
                deparse_base_ignoring_names(payload_ctx, heap, interner, value, depth);
            parts.push(payload_text);
        }
        return format!(
            "new(\"{}\"{}{})",
            class_text,
            if parts.is_empty() { "" } else { ", " },
            parts.join(", ")
        );
    }
    if value == ValueId::MISSING {
        return String::new();
    }
    // Compact ranges have a constant-space rendering. Other providers
    // need a checked read at the point they are visited, including when
    // reached through a nested list during names coercion.
    if let Some(RObject::Altrep(provider)) = heap.object(value)
        && let Some(sequence) = provider.compact_integer_sequence()
    {
        return match sequence.length() {
            0 => "integer(0)".into(),
            1 => {
                let (surround, parts) = deparse_int_elements(&[sequence.first()], ctx.control);
                assemble_atomic(&parts, surround.then_some("as.integer"), false)
            }
            n => {
                let first = i64::from(sequence.first());
                let last = first + (n as i64 - 1) * i64::from(sequence.increment());
                format!("{first}:{last}")
            }
        };
    }
    if let Some(RObject::Altrep(provider)) = heap.object(value) {
        // Charge both the dense temporary and the formatting vector
        // before asking a provider for any elements.
        let width = match provider.logical_type() {
            crate::object::AltrepLogicalType::Integer
            | crate::object::AltrepLogicalType::Logical => size_of::<i32>(),
            crate::object::AltrepLogicalType::Real => size_of::<f64>(),
            crate::object::AltrepLogicalType::Unknown => 0,
        };
        let len = provider.len();
        let words = if len > 1 { size_of::<String>() } else { 0 };
        if !ctx.hold(heap, len.saturating_mul(width + words)) {
            return String::new();
        }
    }
    let read = match crate::prim::read_operand(heap, value) {
        Ok(read) => read,
        Err(error) => {
            ctx.failure.set(Some(match error {
                EvalError::TypeError(reason) => reason,
                _ => "invalid ALTREP representation",
            }));
            return String::new();
        }
    };
    match read.as_deref() {
        // Non-syntactic names quote through backticks exactly as GNU's
        // deparse validity discipline. The empty symbol (R_MissingArg)
        // deparses as empty text rather than `` exactly as GNU's deparse.c.
        Some(RObject::Symbol { name, .. }) => {
            let sym_name = interner.symbol_name(*name);
            if sym_name.is_empty() {
                String::new()
            } else {
                let rendered = ctx.symbol(sym_name);
                if depth > 0 && ctx.control & QUOTEEXPRESSIONS != 0 {
                    format!("quote({rendered})")
                } else {
                    rendered
                }
            }
        }
        // Expression vectors deparse inside the expression() wrapper with
        // each element comma-separated exactly as GNU's print shape.
        Some(RObject::Expression(items)) => {
            if items.is_empty() {
                return "expression()".to_string();
            }
            let mut expr_ctx = ctx;
            expr_ctx.control &= !(QUOTEEXPRESSIONS | SHOWATTRIBUTES | DELAYPROMISES);
            let parts: Vec<String> = items
                .iter()
                .map(|item| deparse_at_depth(expr_ctx, heap, interner, *item, depth + 1))
                .collect();
            format!("expression({LAYOUT_FIRST_ELEMENT}{})", parts.join(", "))
        }
        Some(RObject::Language { car, cdr, .. }) => {
            let is_tilde = matches!(
                heap.object(*car),
                Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "~"
            );
            let do_quote = depth > 0 && (ctx.control & QUOTEEXPRESSIONS != 0) && !is_tilde;
            let mut lang_ctx = ctx;
            if ctx.control & QUOTEEXPRESSIONS != 0 {
                if is_tilde {
                    lang_ctx.control &= !QUOTEEXPRESSIONS;
                } else {
                    lang_ctx.control &= !(QUOTEEXPRESSIONS | SHOWATTRIBUTES | DELAYPROMISES);
                }
            }
            let rendered = deparse_language(lang_ctx, heap, interner, *car, *cdr, depth);
            if do_quote {
                format!("quote({rendered})")
            } else {
                rendered
            }
        }
        Some(RObject::Real(vals)) if vals.len() == 1 => {
            let opts = ctx.control;
            let (surround, parts) = deparse_real_elements(vals, opts, deparse_scipen(heap));
            assemble_atomic(&parts, surround.then_some("as.double"), false)
        }
        Some(RObject::Integer(vals)) if vals.len() == 1 => {
            let opts = ctx.control;
            let (surround, parts) = deparse_int_elements(vals, opts);
            assemble_atomic(&parts, surround.then_some("as.integer"), false)
        }
        Some(RObject::Logical(vals)) if vals.len() == 1 => {
            if vals[0] == crate::object::NA_INTEGER {
                "NA".to_string()
            } else if vals[0] != 0 {
                "TRUE".to_string()
            } else {
                "FALSE".to_string()
            }
        }
        Some(RObject::String(vals)) if vals.len() == 1 => {
            let text = interner.string_text(vals[0]);
            if text == "\0NA" {
                scalar_missing_string(ctx.control).to_owned()
            } else {
                character_literal(heap, interner, vals[0])
            }
        }
        Some(RObject::Complex(vals)) if vals.len() == 1 => {
            let opts = ctx.control;
            let (surround, parts) = deparse_complex_elements(vals, opts, deparse_scipen(heap));
            assemble_atomic(&parts, surround.then_some("as.complex"), false)
        }
        // GNU's raw representation round-trips through as.raw(0xhh) exactly as
        // deparse.c arranges, including the c() payload for vectors.
        Some(RObject::Raw(vals)) if vals.len() == 1 => {
            format!("as.raw(0x{:02x})", vals[0])
        }
        // Zero-length atomic vectors deparse through their typed
        // constructor exactly as GNU — integer(0), numeric(0) — the
        // roundtrip reconstructing the precise type.
        Some(RObject::Real(vals)) if vals.is_empty() => "numeric(0)".to_string(),
        Some(RObject::Integer(vals)) if vals.is_empty() => "integer(0)".to_string(),
        Some(RObject::Logical(vals)) if vals.is_empty() => "logical(0)".to_string(),
        Some(RObject::String(vals)) if vals.is_empty() => "character(0)".to_string(),
        Some(RObject::Complex(vals)) if vals.is_empty() => "complex(0)".to_string(),
        Some(RObject::Raw(vals)) if vals.is_empty() => "raw(0)".to_string(),
        Some(RObject::Nil) => "NULL".to_string(),
        // The empty environment has no arena slot but still deparses
        // as an unsourceable environment, including inside a list.
        None if value == ValueId::EMPTY_ENV => "<environment>".to_string(),
        // The NIL sentinel itself — parse produces it for the NULL literal
        // exactly as GNU's R_NilValue deparses.
        None => "NULL".to_string(),
        // Multi-element atomic vectors deparse to their c() construction
        // exactly as GNU — each element rendering through the scalar forms.
        Some(RObject::Real(vals)) if !vals.is_empty() => {
            let opts = ctx.control;
            let (surround, parts) = deparse_real_elements(vals, opts, deparse_scipen(heap));
            assemble_atomic(&parts, surround.then_some("as.double"), true)
        }
        Some(RObject::Integer(vals)) if !vals.is_empty() => {
            // GNU's consecutive-sequence compaction exactly: integer
            // vectors stepping by one deparse through the colon
            // construction — dim = 2:3 rather than c(2L, 3L).
            if is_integer_sequence(vals) {
                format!("{}:{}", vals[0], vals[vals.len() - 1])
            } else {
                let opts = ctx.control;
                let (surround, parts) = deparse_int_elements(vals, opts);
                assemble_atomic(&parts, surround.then_some("as.integer"), true)
            }
        }
        Some(RObject::Logical(vals)) if !vals.is_empty() => {
            let parts: Vec<String> = vals
                .iter()
                .map(|&v| {
                    if v == crate::object::NA_INTEGER {
                        "NA".to_string()
                    } else if v != 0 {
                        "TRUE".to_string()
                    } else {
                        "FALSE".to_string()
                    }
                })
                .collect();
            format!("c{LAYOUT_ATOMIC_C}({})", parts.join(", "))
        }
        Some(RObject::String(vals)) if !vals.is_empty() => {
            let opts = ctx.control;
            let (surround, parts) = deparse_string_elements(heap, interner, vals, opts);
            assemble_atomic(&parts, surround.then_some("as.character"), true)
        }
        Some(RObject::Complex(vals)) if !vals.is_empty() => {
            let opts = ctx.control;
            let (surround, parts) = deparse_complex_elements(vals, opts, deparse_scipen(heap));
            assemble_atomic(&parts, surround.then_some("as.complex"), true)
        }
        Some(RObject::Raw(vals)) if !vals.is_empty() => {
            let parts: Vec<String> = vals.iter().map(|v| format!("0x{v:02x}")).collect();
            format!("as.raw(c({}))", parts.join(", "))
        }
        // Generic vectors deparse through their list() construction
        // exactly as GNU — each element deparsed comma-separated, NULL
        // rendering bare, names attaching as `name = value` entries.
        Some(RObject::List(items)) => {
            let names = crate::attrib::get_attrib(heap, interner, value, "names")
                .and_then(|id| match heap.object(id) {
                    Some(RObject::String(names)) => Some(names.as_slice()),
                    _ => None,
                })
                .unwrap_or_default();
            let parts: Vec<String> = items
                .iter()
                .enumerate()
                .map(|(index, item)| {
                    let body = deparse_at_depth(ctx, heap, interner, *item, depth + 1);
                    match names.get(index).map(|name| interner.string_text(*name)) {
                        Some(n) if !n.is_empty() => format!("{} = {body}", deparse_name(n)),
                        _ => body,
                    }
                })
                .collect();
            format!("list({LAYOUT_FIRST_ELEMENT}{})", parts.join(", "))
        }
        Some(RObject::Pairlist { .. }) => {
            let mut nodes: Vec<(ValueId, Option<String>)> = Vec::new();
            let mut cursor = value;
            let mut has_missing = false;
            let len = ctx.spine_len(heap, cursor);
            if !ctx.hold(
                heap,
                len.saturating_mul(size_of::<(ValueId, Option<String>)>() + size_of::<String>()),
            ) {
                return String::new();
            }
            for _ in 0..len {
                match heap.object(cursor) {
                    Some(RObject::Pairlist { car, cdr, tag }) => {
                        let is_missing = *car == crate::id::ValueId::MISSING
                            || matches!(heap.object(*car), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty());
                        if is_missing {
                            has_missing = true;
                        }
                        let tag_name = match heap.object(*tag) {
                            Some(RObject::Symbol { name, .. }) => {
                                let text = interner.symbol_name(*name).to_string();
                                if text.is_empty() { None } else { Some(text) }
                            }
                            _ => None,
                        };
                        nodes.push((*car, tag_name));
                        cursor = *cdr;
                    }
                    _ => break,
                }
            }
            let mut parts: Vec<String> = Vec::with_capacity(nodes.len());
            for (car, tag_name) in nodes {
                let is_missing = car == crate::id::ValueId::MISSING
                    || matches!(heap.object(car), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty());
                let val_text = if is_missing {
                    String::new()
                } else {
                    deparse_at_depth(ctx, heap, interner, car, depth + 1)
                };
                match tag_name {
                    Some(t) => parts.push(format!("{} = {}", deparse_name(&t), val_text)),
                    None => parts.push(val_text),
                }
            }
            if has_missing {
                format!("as.pairlist(alist{LAYOUT_NO_BREAK}({}))", parts.join(", "))
            } else {
                format!("pairlist{LAYOUT_NO_BREAK}({})", parts.join(", "))
            }
        }
        Some(RObject::Primitive(id)) => {
            let id = *id;
            let mut found_name: Option<String> = None;
            if let Some(base_id) = heap.packages.base_env_id
                && let Some(RObject::Environment { frame, .. }) = heap.object(base_id)
            {
                let mut check = |sym, val| {
                    if found_name.is_none()
                        && matches!(heap.object(val), Some(RObject::Primitive(pid)) if *pid == id)
                    {
                        found_name = Some(interner.symbol_name(sym).to_string());
                    }
                };
                match frame {
                    crate::object::EnvFrame::Hash(map) => {
                        for (sym, binding) in map.entries() {
                            check(sym, binding.value);
                        }
                    }
                    other => {
                        if let Some(entries) = other.ordered_bindings() {
                            for (sym, binding) in entries {
                                check(*sym, binding.value);
                            }
                        }
                    }
                }
            }
            match found_name {
                Some(name) => format!(".Primitive(\"{name}\")"),
                None => "?".to_string(),
            }
        }
        // GNU's CLOSXP format exactly as deparse.c arranges: `function (`
        // then the formals with their defaults, the closing `) ` carrying
        // its trailing space, a line break, then the body — brace bodies
        // expanding one statement per indented line. The environment
        // never surfaces exactly as the deparse output arranges; only
        // print.c's PrintClosure appends it.
        Some(RObject::Closure { formals, body, .. }) => {
            if ctx.control & USESOURCE != 0
                && let Some(source_text) = closure_source_text(heap, interner, value)
            {
                return source_text;
            }
            let mut clos_ctx = ctx;
            clos_ctx.control &= !(QUOTEEXPRESSIONS | SHOWATTRIBUTES | DELAYPROMISES | USESOURCE);
            let mut formal_parts: Vec<String> = Vec::new();
            let mut cursor = *formals;
            let len = ctx.spine_len(heap, cursor);
            if !ctx.hold(heap, len.saturating_mul(size_of::<String>())) {
                return String::new();
            }
            for _ in 0..len {
                match heap.object(cursor) {
                    Some(RObject::Pairlist { car, cdr, tag }) => {
                        let name = match heap.object(*tag) {
                            Some(RObject::Symbol { name, .. }) => {
                                interner.symbol_name(*name).to_string()
                            }
                            _ => String::new(),
                        };
                        let is_missing = *car == crate::id::ValueId::MISSING
                            || matches!(heap.object(*car), Some(RObject::Nil))
                            || matches!(heap.object(*car), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty());
                        if is_missing {
                            formal_parts.push(ctx.tag(&name));
                        } else {
                            formal_parts.push(format!(
                                "{} = {}",
                                ctx.tag(&name),
                                deparse_at_depth(clos_ctx, heap, interner, *car, depth + 1)
                            ));
                        }
                        cursor = *cdr;
                    }
                    _ => break,
                }
            }
            format!(
                "function ({}) {}{}",
                formal_parts.join(", "),
                LAYOUT_NL,
                deparse_closure_body(clos_ctx, heap, interner, *body, depth)
            )
        }
        // GNU's environment rendering exactly as deparse.c arranges — the
        // placeholder never reconstructs, the sourceable flag dropping.
        Some(RObject::Environment { .. }) => "<environment>".to_string(),
        Some(RObject::S4Object) if !heap.get(value).is_some_and(|slot| slot.flags.s4()) => {
            ".OBJSXP()".to_string()
        }
        Some(RObject::S4Object) => "getClass(\"S4\")@prototype".to_string(),
        _ => "?".to_string(),
    }
}

pub fn closure_source_text(heap: &Heap, interner: &SymbolInterner, fun: ValueId) -> Option<String> {
    let reference = crate::attrib::get_attrib_public(heap, interner, fun, "srcref")?;
    let file = crate::attrib::get_attrib_public(heap, interner, reference, "srcfile")?;
    let Some(RObject::Integer(span)) = heap.object(reference) else {
        return None;
    };
    let [first, start, last, end, ..] = span.as_slice() else {
        return None;
    };
    let RObject::Environment { frame, .. } = heap.object(file)? else {
        return None;
    };
    let mut lines_id = None;
    match frame {
        crate::object::EnvFrame::Hash(map) => {
            for (sym, binding) in map.entries() {
                if interner.symbol_name(sym) == "lines" {
                    lines_id = Some(binding.value);
                    break;
                }
            }
        }
        other => {
            if let Some(entries) = other.ordered_bindings() {
                for (sym, binding) in entries {
                    if interner.symbol_name(*sym) == "lines" {
                        lines_id = Some(binding.value);
                        break;
                    }
                }
            }
        }
    }
    let Some(RObject::String(lines)) = heap.object(lines_id?) else {
        return None;
    };
    let first = usize::try_from(*first).ok()?.checked_sub(1)?;
    let last = usize::try_from(*last).ok()?.checked_sub(1)?;
    let mut result = String::new();
    for (i, line) in lines.get(first..=last)?.iter().enumerate() {
        let text = interner.string_text(*line);
        let from = if i == 0 {
            usize::try_from(*start).ok()?.checked_sub(1)?
        } else {
            0
        };
        let to = if first + i == last {
            usize::try_from(*end).ok()?
        } else {
            text.len()
        };
        if i != 0 {
            result.push('\n');
        }
        result.push_str(text.get(from..to)?);
    }
    Some(result)
}

/// deparse.c uses names(getClassDef(class)@slots), in declaration
/// order. Extra attributes are visible to str(), but are neither new()
/// arguments nor inputs to the incomplete-deparse warning.
pub(super) fn s4_deparse_slots(
    ctx: DeparseCtx<'_>,
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    class: &str,
) -> Vec<(String, ValueId)> {
    if heap.eval.s4_classes.contains_key(class) {
        return crate::attrib::s4_all_slots(heap, class)
            .into_iter()
            .filter_map(|(name, _)| {
                let slot = crate::attrib::get_attrib_public(heap, interner, value, &name)?;
                Some((name, slot))
            })
            .collect();
    }
    // Imported objects can lack a local class definition.
    let mut cursor = heap
        .get(value)
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    let mut attrs: Vec<(String, ValueId)> = Vec::new();
    for _ in 0..ctx.spine_len(heap, cursor) {
        match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => {
                if let Some(RObject::Symbol { name, .. }) = heap.object(*tag) {
                    let attr_name = interner.symbol_name(*name).to_string();
                    if attr_name != "class" && attr_name != "srcref" {
                        attrs.push((attr_name, *car));
                    }
                }
                cursor = *cdr;
            }
            _ => break,
        }
    }
    attrs
}

/// The object's class when it names an S4 object — honoring the S4 flag
/// first (matching GNU's IS_S4_OBJECT) and falling back to registered S4
/// classes.
pub(super) fn s4_class_of(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Option<String> {
    let attrib = crate::attrib::get_attrib_public(heap, interner, value, "class")?;
    if let Some(RObject::String(vals)) = heap.object(attrib) {
        if heap.get(value).is_some_and(|slot| slot.flags.s4())
            && let Some(first) = vals.first()
        {
            return Some(interner.string_text(*first).to_string());
        }
        for v in vals.iter() {
            let text = interner.string_text(*v).to_string();
            if heap.eval.s4_classes.contains_key(&text) {
                return Some(text);
            }
        }
    }
    None
}
