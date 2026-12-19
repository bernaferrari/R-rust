use std::cell::Cell;

use crate::eval::EvalError;
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::{InternedStr, SymbolInterner};
use crate::object::RObject;

use super::atomic::{deparse_elements, is_integer_sequence};
use super::base::{deparse_base, s4_class_of};
use super::context::{DeparseCtx, LAYOUT_ATOMIC_C, LAYOUT_FIRST_ELEMENT, LAYOUT_LITERAL};
use super::layout::layout_value;
use super::names::{
    deparse_escape_string, is_syntactic_name, literal_length, scalar_missing_string,
};
use super::{DEFAULT_DEPARSE_OPTS, DELAYPROMISES, NICE_NAMES, QUOTEEXPRESSIONS, SHOWATTRIBUTES};

/// GNU's deparse discipline for attributed objects: names alone inline
/// into the c() construction as `name = value` entries; any further
/// attribute wraps the data rendering in structure() with every
/// attribute deparsed in chain order exactly as deparse.c arranges.
pub fn deparse(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> String {
    deparse_with_control(heap, interner, value, DEFAULT_DEPARSE_OPTS)
}

/// Deparse under an explicit control bitmap. The context is constructed at
/// this boundary and copied through the walk, so one entry can never observe
/// control or layout state left behind by another.
pub fn deparse_with_control(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    control: u32,
) -> String {
    try_deparse_with_control(heap, interner, value, control).unwrap_or_else(|_| "...".into())
}

pub fn try_deparse_with_control(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    control: u32,
) -> Result<String, EvalError> {
    let failure = Cell::new(None);
    let retained = Cell::new(0);
    let mut flat = deparse_at_depth(
        DeparseCtx::new(control, &failure, &retained),
        heap,
        interner,
        value,
        0,
    );
    if let Some(reason) = failure.get() {
        return Err(EvalError::TypeError(reason));
    }
    if control & QUOTEEXPRESSIONS != 0 {
        let should_quote = match heap.object(value) {
            Some(RObject::Symbol { name, .. }) => !interner.symbol_name(*name).is_empty(),
            Some(RObject::Language { car, .. }) => !matches!(
                heap.object(*car),
                Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "~"
            ),
            _ => false,
        };
        if should_quote {
            heap.check_allocation(
                flat.capacity().saturating_add(flat.len()).saturating_add(7),
                1,
            )?;
            flat = format!("quote({flat})");
        }
    }
    layout_value(heap, value, flat, 60)
}

/// The backtick choice applies throughout the expression, except to call heads.
pub fn deparse_with_backtick(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    backtick: bool,
) -> String {
    deparse_with_width(heap, interner, value, backtick, 60)
}

pub fn deparse_with_width(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    backtick: bool,
    cutoff: usize,
) -> String {
    deparse_with_width_control(
        heap,
        interner,
        value,
        backtick,
        cutoff,
        DEFAULT_DEPARSE_OPTS,
    )
}

/// Width-cutting deparse under an explicit control bitmap — the primitive
/// entries' exact shape, with the scoped state beginning empty for each walk.
pub fn deparse_with_width_control(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    backtick: bool,
    cutoff: usize,
    control: u32,
) -> String {
    try_deparse_with_width_control(heap, interner, value, backtick, cutoff, control)
        .unwrap_or_else(|_| "...".into())
}

pub fn try_deparse_with_width_control(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    backtick: bool,
    cutoff: usize,
    control: u32,
) -> Result<String, EvalError> {
    let failure = Cell::new(None);
    let retained = Cell::new(0);
    let ctx = DeparseCtx {
        backtick,
        ..DeparseCtx::new(control, &failure, &retained)
    };
    let flat = deparse_at_depth(ctx, heap, interner, value, 0);
    if let Some(reason) = failure.get() {
        return Err(EvalError::TypeError(reason));
    }
    layout_value(heap, value, flat, cutoff)
}

pub(super) fn deparse_base_ignoring_names(
    ctx: DeparseCtx<'_>,
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    depth: u32,
) -> String {
    if let Some(RObject::List(items)) = heap.object(value) {
        let item_ctx = ctx.without_skip_s4();
        let parts: Vec<String> = items
            .iter()
            .map(|item| deparse_at_depth(item_ctx, heap, interner, *item, depth + 1))
            .collect();
        return format!("list({LAYOUT_FIRST_ELEMENT}{})", parts.join(", "));
    }
    if let Some(RObject::Expression(items)) = heap.object(value) {
        if items.is_empty() {
            return "expression()".to_string();
        }
        let mut expr_ctx = ctx.without_skip_s4();
        expr_ctx.control &= !(QUOTEEXPRESSIONS | SHOWATTRIBUTES | DELAYPROMISES);
        let parts: Vec<String> = items
            .iter()
            .map(|item| deparse_at_depth(expr_ctx, heap, interner, *item, depth + 1))
            .collect();
        return format!("expression({LAYOUT_FIRST_ELEMENT}{})", parts.join(", "));
    }
    deparse_base(ctx, heap, interner, value, depth)
}

pub(super) fn deparse_at_depth(
    ctx: DeparseCtx<'_>,
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    depth: u32,
) -> String {
    let Some((entry, wrappers)) = ctx.enter(heap, value) else {
        return String::new();
    };
    let value = entry.value;
    let ctx = DeparseCtx {
        ancestors: Some(&entry),
        ..ctx
    };
    let previous = ctx.retained.get();
    // Admit the element table before collecting it. Dense vectors use
    // the same formatting path as a materialized provider. Consecutive
    // integers and plain singleton lists can bypass the table entirely.
    let parts = match heap.object(value) {
        Some(RObject::List(items) | RObject::Expression(items)) => items.len(),
        Some(RObject::Integer(v)) if v.len() > 1 && !is_integer_sequence(v) => v.len(),
        Some(RObject::Logical(v)) if v.len() > 1 => v.len(),
        Some(RObject::Raw(v)) if v.len() > 1 => v.len(),
        Some(RObject::Real(v)) if v.len() > 1 => v.len(),
        Some(RObject::Complex(v)) if v.len() > 1 => v.len(),
        Some(RObject::String(v))
            if v.len() == 1
                && heap
                    .get(value)
                    .is_some_and(|slot| slot.attrib == ValueId::NIL) =>
        {
            // A plain scalar has no element table. Admit just its final
            // literal, including escapes, before writing the first byte.
            let text = interner.string_text(v[0]);
            let bytes = if text == "\0NA" {
                scalar_missing_string(ctx.control).len()
            } else {
                literal_length(heap, interner, v[0])
            };
            if !ctx.fits(heap, bytes) {
                return String::new();
            }
            0
        }
        Some(RObject::String(v)) => {
            // Repeated IDs still produce independent escaped strings.
            for &id in v {
                let bytes = if interner.string_bytes(id) == b"\0NA" {
                    scalar_missing_string(ctx.control).len()
                } else {
                    literal_length(heap, interner, id)
                };
                if !ctx.hold(heap, bytes) {
                    return String::new();
                }
            }
            v.len()
        }
        _ => 0,
    };
    if parts > 0 && !ctx.hold(heap, parts.saturating_mul(size_of::<String>())) {
        return String::new();
    }
    let mut result = deparse_inner(ctx, heap, interner, value, depth + u32::from(wrappers != 0));
    if !ctx.fits(heap, result.capacity()) {
        return String::new();
    }
    ctx.retained.set(previous);
    if wrappers != 0 {
        let unit = "list(".len() + LAYOUT_FIRST_ELEMENT.len_utf8() + 1;
        let length = wrappers.saturating_mul(unit).saturating_add(result.len());
        if !ctx.fits(heap, length.saturating_add(result.capacity())) {
            return String::new();
        }
        let mut out = String::new();
        if out.try_reserve_exact(length).is_err() {
            ctx.failure.set(Some("allocation is too large"));
            return String::new();
        }
        for _ in 0..wrappers {
            out.push_str("list(");
            out.push(LAYOUT_FIRST_ELEMENT);
        }
        out.push_str(&result);
        out.extend(std::iter::repeat_n(')', wrappers));
        result = out;
    }
    ctx.retained.set(previous.saturating_add(result.capacity()));
    result
}

fn deparse_inner(
    ctx: DeparseCtx<'_>,
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    depth: u32,
) -> String {
    let attrib = heap
        .get(value)
        .map(|slot| slot.attrib)
        .unwrap_or(crate::id::ValueId::NIL);
    // Collect the chain in insertion order — (name, value) pairs.
    let mut entries: Vec<(String, crate::id::ValueId)> = Vec::new();
    let mut cursor = attrib;
    let len = ctx.spine_len(heap, cursor);
    if !ctx.hold(heap, len.saturating_mul(size_of::<(String, ValueId)>())) {
        return String::new();
    }
    for _ in 0..len {
        match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => {
                if let Some(RObject::Symbol { name, .. }) = heap.object(*tag) {
                    entries.push((interner.symbol_name(*name).to_string(), *car));
                }
                cursor = *cdr;
            }
            _ => break,
        }
    }
    let supports_attributes = matches!(
        heap.object(value),
        Some(RObject::Real(_))
            | Some(RObject::Integer(_))
            | Some(RObject::Logical(_))
            | Some(RObject::String(_))
            | Some(RObject::Complex(_))
            | Some(RObject::Raw(_))
            | Some(RObject::List(_))
            | Some(RObject::Expression(_))
            | Some(RObject::Pairlist { .. })
            | Some(RObject::Closure { .. })
            | Some(RObject::S4Object)
    );
    // S4 objects own their rendering entirely — the new() construction
    // already accounts for class and slots, so the generic attribute
    // wrap never applies exactly as GNU's object-aware deparse arranges.
    if !supports_attributes
        || entries.is_empty()
        || (!ctx.skip_s4 && s4_class_of(heap, interner, value).is_some())
    {
        return deparse_base(ctx, heap, interner, value, depth);
    }
    // GNU's control matrix exactly as deparse.c documents it:
    //   niceNames + showAttributes — every attribute but srcref, names
    //     inlining when usable;
    //   !niceNames + showAttributes — structure() for everything, names
    //     never inlining;
    //   niceNames + !showAttributes — no attributes but names, the names
    //     inlining even when malformed;
    //   !niceNames + !showAttributes — nothing, not even names.
    let opts = ctx.control;
    let nice_names = opts & NICE_NAMES != 0;
    let show_attr = opts & SHOWATTRIBUTES != 0;
    if !nice_names && !show_attr {
        // Neither bit — nothing prints, not even names, exactly as the
        // !NN && !SA matrix entry arranges.
        return deparse_base_ignoring_names(ctx, heap, interner, value, depth);
    }
    // srcref never surfaces in the construction exactly as attr2 arranges.
    entries.retain(|(name, _)| name != "srcref");
    // Pairlist names live in tags. With showAttributes alone GNU opens
    // structure() before filtering srcref from the attribute chain.
    if entries.is_empty()
        && show_attr
        && !nice_names
        && matches!(heap.object(value), Some(RObject::Pairlist { .. }))
    {
        let base = deparse_base(ctx, heap, interner, value, depth);
        return format!("structure({base})");
    }
    if entries.is_empty() {
        return deparse_base(ctx, heap, interner, value, depth);
    }
    // Borrow labels, including repeated large names, without cloning
    // the vector or its interned text.
    let names_of = |names_id: ValueId| -> &[InternedStr] {
        match heap.object(names_id) {
            Some(RObject::String(vals)) => vals.as_slice(),
            _ => &[],
        }
    };
    let inline_named = |names: &[InternedStr]| -> Option<String> {
        if names.is_empty() || names.iter().any(|&id| interner.string_text(id) == "\0NA") {
            return None;
        }
        let elems = if let Some(RObject::List(items)) = heap.object(value) {
            items
                .iter()
                .map(|item| deparse_at_depth(ctx, heap, interner, *item, depth + 1))
                .collect()
        } else if let Some(RObject::Expression(items)) = heap.object(value) {
            let mut expr_ctx = ctx;
            expr_ctx.control &= !(QUOTEEXPRESSIONS | SHOWATTRIBUTES | DELAYPROMISES);
            items
                .iter()
                .map(|item| deparse_at_depth(expr_ctx, heap, interner, *item, depth + 1))
                .collect()
        } else {
            deparse_elements(ctx, heap, interner, value)
        };
        if elems.len() != names.len() {
            return None;
        }
        let mut parts = elems;
        for (v, &id) in parts.iter_mut().zip(names) {
            let n = interner.string_text(id);
            if n.is_empty() {
                continue;
            }
            let bare = is_syntactic_name(n);
            let protect =
                |c: char| c.is_ascii_control() || matches!(c, '"' | '\\' | '(' | ')' | ',');
            let markers = if bare {
                0
            } else {
                n.chars().filter(|&c| protect(c)).count()
            };
            let extra = n
                .len()
                .saturating_add(if bare { 3 } else { 5 })
                .saturating_add(markers);
            if !ctx.hold(heap, extra) || !ctx.fits(heap, v.len()) {
                return None;
            }
            let mut part = String::with_capacity(extra.checked_add(v.len())?);
            if bare {
                part.push_str(n);
            } else {
                let quote = if ctx.backtick { '`' } else { '"' };
                part.push(quote);
                for c in n.chars() {
                    if protect(c) {
                        part.push(LAYOUT_LITERAL);
                    }
                    part.push(c);
                }
                part.push(quote);
            }
            part.push_str(" = ");
            part.push_str(v);
            *v = part;
        }
        if matches!(heap.object(value), Some(RObject::List(_))) {
            Some(format!("list({LAYOUT_FIRST_ELEMENT}{})", parts.join(", ")))
        } else if matches!(heap.object(value), Some(RObject::Expression(_))) {
            Some(format!(
                "expression({LAYOUT_FIRST_ELEMENT}{})",
                parts.join(", ")
            ))
        } else if matches!(heap.object(value), Some(RObject::Raw(_))) {
            Some(format!("as.raw(c({}))", parts.join(", ")))
        } else {
            Some(format!("c{LAYOUT_ATOMIC_C}({})", parts.join(", ")))
        }
    };
    // names() maps a one-dimensional array's first dimnames element
    // to labels. Keep the actual dimnames in the attribute rendering.
    let inline_names_id = || {
        let attr = |key: &str| entries.iter().find(|(n, _)| n == key).map(|(_, id)| *id);
        if let Some(dim) = attr("dim")
            && matches!(heap.object(dim),Some(RObject::Integer(dims)) if dims.len()==1)
            && let Some(dn) = attr("dimnames")
            && let Some(RObject::List(axes)) = heap.object(dn)
        {
            return axes.first().copied();
        }
        attr("names")
    };
    // GNU's STR_names lattice exactly as vector2buff arranges: integer
    // sequences and empty vectors can never carry names inside their
    // construction, so the names print through structure() even when
    // niceNames is on. The sequence compaction exactly mirrors
    // deparse_base's colon lattice.
    let forced_structure_names = match heap.object(value) {
        Some(RObject::Integer(vals)) if vals.len() >= 2 => is_integer_sequence(vals),
        Some(RObject::Real(vals)) if vals.is_empty() => true,
        Some(RObject::Integer(vals)) if vals.is_empty() => true,
        Some(RObject::Logical(vals)) if vals.is_empty() => true,
        Some(RObject::String(vals)) if vals.is_empty() => true,
        Some(RObject::Complex(vals)) if vals.is_empty() => true,
        Some(RObject::Raw(vals)) if vals.is_empty() => true,
        Some(RObject::List(items)) if items.is_empty() => true,
        Some(RObject::Expression(items)) if items.is_empty() => true,
        _ => false,
    };
    // niceNames without showAttributes — names inline even when malformed
    // exactly as attr1's OK_NAMES-without-show_attr arm arranges, every
    // remaining attribute dropping out of the construction entirely.
    if !show_attr {
        if !forced_structure_names && let Some(names_id) = inline_names_id() {
            let names = names_of(names_id);
            if let Some(inline) = inline_named(names) {
                return inline;
            }
        }
        return deparse_base(ctx, heap, interner, value, depth);
    }
    // GNU's usable_nice_names exactly — no missing names, never the
    // c() keywords recursive/use.names on atomic vectors, and never an
    // entirely empty name vector.
    let usable_names = |names: &[InternedStr]| -> bool {
        if names.is_empty() || names.iter().all(|&id| interner.string_text(id).is_empty()) {
            return false;
        }
        let is_atomic = !matches!(
            heap.object(value),
            Some(RObject::List(_)) | Some(RObject::Expression(_))
        );
        names.iter().all(|&id| {
            let n = interner.string_text(id);
            n != "\0NA" && (!is_atomic || (n != "recursive" && n != "use.names"))
        })
    };
    // Names-only chains inline into their c()/list() construction exactly
    // as GNU when every name is representable there. A missing name cannot
    // label an element, so that lattice falls through to structure() with
    // the names attribute deparsed as data rather than inventing a NUL-
    // byte backtick label.
    let only_names = entries.iter().all(|(n, _)| n == "names");
    if only_names && nice_names && !forced_structure_names {
        let names = names_of(entries[0].1);
        if usable_names(names)
            && let Some(inline) = inline_named(names)
        {
            return inline;
        }
    }
    // GNU's absorption lattice exactly — representable names never print
    // among the trailing structure arguments, the base rendering carrying
    // them inline exactly as c()/list() arrange. Unrepresentable (missing)
    // names stay a trailing attribute instead. niceNames off never
    // absorbs exactly as the !NN && SA matrix entry arranges.
    let mut names_absorbed = false;
    let base = if nice_names
        && !forced_structure_names
        && let Some(names_id) = inline_names_id()
    {
        let names = names_of(names_id);
        if usable_names(names)
            && let Some(inline) = inline_named(names)
        {
            names_absorbed = true;
            inline
        } else {
            deparse_base_ignoring_names(ctx, heap, interner, value, depth)
        }
    } else {
        // The names never print twice — the structure() arguments carry
        // them as data exactly as GNU's trailing attribute lattice
        // arranges, so the base construction itself ignores them.
        deparse_base_ignoring_names(ctx, heap, interner, value, depth)
    };
    // GNU vector2buff clears NICE_NAMES while emitting the attributes
    // of named integer sequences and empty atomic vectors. For a 1D
    // array, names come from its first dimnames component.
    let mut attr_ctx = ctx;
    if forced_structure_names
        && !matches!(
            heap.object(value),
            Some(RObject::List(_) | RObject::Expression(_))
        )
        && inline_names_id().is_some_and(|id| id != ValueId::NIL)
    {
        attr_ctx.control &= !NICE_NAMES;
    }
    let mut parts: Vec<String> = vec![base];
    for (name, attr_value) in &entries {
        if name == "names" && names_absorbed {
            continue;
        }
        let rendered = deparse_at_depth(attr_ctx, heap, interner, *attr_value, depth + 1);
        // Attribute tags use string literals for non-syntactic names,
        // even when ordinary symbols are printed with backticks.
        if is_syntactic_name(name) {
            parts.push(format!("{name} = {rendered}"));
        } else {
            parts.push(format!(r#""{}" = {rendered}"#, deparse_escape_string(name)));
        }
    }
    format!("structure({})", parts.join(", "))
}
