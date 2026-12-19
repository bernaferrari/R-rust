//! Primitive name registry, ID lookup, internal-only classification, and `builtins()`.

mod direct_internal;
mod id_lookup;
mod internal_names;
mod names;

use super::*;
use internal_names::GNU_INTERNAL_ONLY_NAMES;

pub(super) use direct_internal::{DirectInternal, direct_internal};
pub use id_lookup::primitive_id_for_name;
pub(super) use internal_names::gnu_internal_only_primitive;
pub use names::primitive_names;

/// GNU do_builtins scans either base bindings or the internal function
/// table. A pinned name alone does not establish an installed handler.
pub fn builtins_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let flag = r_core::prim::scalar_as_logical(heap, interner, operands[0]);
    if matches!(flag, 0 | r_core::object::NA_INTEGER) {
        let base = heap.packages.base_env_id.unwrap_or(ValueId::BASE_ENV);
        let listing = ls_primitive(heap, interner, base, true, true)?;
        if let Some(RObject::String(names)) = heap.object_mut(listing) {
            names.reverse();
        }
        return Ok(listing);
    }
    let mut names: Vec<_> = GNU_INTERNAL_ONLY_NAMES
        .iter()
        .copied()
        .filter(|name| primitive_id_for_name(name).is_some() || direct_internal(name).is_some())
        .collect();
    names.sort_unstable_by(|a, b| b.cmp(a));
    Ok(heap.alloc(RObject::String(
        names
            .into_iter()
            .map(|name| interner.intern_string(name))
            .collect(),
    )))
}
