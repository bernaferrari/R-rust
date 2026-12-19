//! Dots (`...`) forwarding, positional `..N` parsing, and cycle-safe
//! lookup of visible dots pairlists.

use super::*;

/// Dots forwarding exactly as GNU: a bare `...` argument splices the
/// caller's dots pairlist into the call, promises carried intact so
/// downstream forcing shares the original cells. This machinery lives
/// outside the call frame because its vectors and rebuild walk are cold —
/// almost no call sites mention `...` — and the tree-walking recursion
/// descends through the frame that would otherwise reserve their slots on
/// every level.
#[inline(never)]
pub(super) fn splice_dots(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> ValueId {
    let dots_sym = interner.intern_symbol("...");
    // Rebuild the chain: ordinary cells copy through, `...` cells
    // expand into the visible dots in order.
    let source = collect_pairlist(heap, args);
    let mut expanded: Vec<(ValueId, ValueId)> = Vec::new();
    let mut spliced = false;
    for (car, tag) in source {
        if matches!(heap.object(car), Some(RObject::Symbol { name, .. }) if *name == dots_sym) {
            if let Some(cells) = dots_cells(heap, interner, caller_env) {
                for (cell_car, cell_tag) in cells {
                    expanded.push((cell_car, cell_tag));
                }
                spliced = true;
            }
        } else {
            expanded.push((car, tag));
        }
    }
    if spliced {
        let mut rebuilt = ValueId::NIL;
        for (car, tag) in expanded.iter().rev() {
            rebuilt = heap.alloc(RObject::Pairlist {
                car: *car,
                cdr: rebuilt,
                tag: *tag,
            });
        }
        rebuilt
    } else {
        args
    }
}

/// Whether this argument pairlist carries a bare `...` cell — the cheap
/// scan that keeps the splice machinery cold.
pub(super) fn args_have_dots(heap: &Heap, interner: &SymbolInterner, args: ValueId) -> bool {
    let mut cursor = args;
    let mut cycle = crate::prim::CycleGuard::new(cursor);
    while let Some(RObject::Pairlist { car, cdr, .. }) = heap.object(cursor) {
        if matches!(heap.object(*car), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "...")
        {
            return true;
        }
        if *cdr == ValueId::NIL {
            return false;
        }
        cursor = *cdr;
        if cycle.step_is_cycle(cursor) {
            return false;
        }
    }
    false
}

/// Parse `..N` symbol names into their 1-based dots position.
pub fn parse_dotdot_index(label: &str) -> Option<usize> {
    let digits = label.strip_prefix("..")?;
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// Force the Nth dots element visible from an environment — the shared
/// core of `..N`, `...elt`, and forwarding exactly as GNU's promise chain.
pub fn dots_elt(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    env_id: ValueId,
    index: usize,
) -> Option<ValueId> {
    let dots_sym = interner.intern_symbol("...");
    let (_, binding) = env::lookup(heap, env_id, dots_sym)?;
    let mut cursor = binding.value;
    let mut position = 1usize;
    let mut cycle = crate::prim::CycleGuard::new(cursor);
    while let Some(RObject::Pairlist { car, cdr, .. }) = heap.object(cursor) {
        if position == index {
            return force_if_promise(heap, interner, *car).ok();
        }
        position += 1;
        if *cdr == ValueId::NIL {
            return None;
        }
        cursor = *cdr;
        if cycle.step_is_cycle(cursor) {
            return None;
        }
    }
    None
}

/// Read the raw dots pairlist visible from an environment — forwarding
/// splices these cells exactly as GNU's promise-preserving expansion.
/// Non-DOTSXP values bound to `...` (e.g. `NULL`, numeric) are skipped
/// when `inherits` is true, matching GNU R 4.6+ `R_findDotsEnv` (PR#18928).
pub fn dots_cells_in(
    heap: &Heap,
    interner: &mut SymbolInterner,
    env_id: ValueId,
    inherits: bool,
) -> Option<Vec<(ValueId, ValueId)>> {
    let dots_sym = interner.intern_symbol("...");
    let mut cur_env = env_id;
    let mut cycle = crate::prim::CycleGuard::new(cur_env);
    loop {
        if let Some(binding) = env::lookup_in_frame(heap, cur_env, dots_sym) {
            if binding.value == ValueId::MISSING {
                return Some(Vec::new());
            }
            if matches!(heap.object(binding.value), Some(RObject::Pairlist { .. })) {
                return Some(collect_pairlist(heap, binding.value));
            }
        }
        if !inherits {
            return None;
        }
        match heap.object(cur_env) {
            Some(RObject::Environment { enclos, .. }) if *enclos != ValueId::EMPTY_ENV => {
                cur_env = *enclos;
                if cycle.step_is_cycle(cur_env) {
                    return None;
                }
            }
            _ => return None,
        }
    }
}

/// Read the raw dots pairlist visible from an environment (inheriting).
pub fn dots_cells(
    heap: &Heap,
    interner: &mut SymbolInterner,
    env_id: ValueId,
) -> Option<Vec<(ValueId, ValueId)>> {
    dots_cells_in(heap, interner, env_id, true)
}
