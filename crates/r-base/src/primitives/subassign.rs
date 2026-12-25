use r_core::{heap::Heap, id::ValueId};

mod array;
mod complex;
mod extract_assign;
mod helpers;
mod replace;
mod replace_typed;
mod s3_dispatch;

pub use array::subset_assign_primitive;
pub(super) use array::{array_bounds_error, signal_missing_subscript_error, subset_assign_default};
pub use complex::assign_replacement;
pub(super) use complex::setter_diagnostic;
pub use extract_assign::subset2_assign_primitive;
pub use replace::subset_replace;
pub use s3_dispatch::replace_s3_dispatch;

/// A synthetic setter inherits the exact source assignment. For explicit
/// compiled setters GNU R_getBCInterpreterExpression reconstructs the
/// assignment only if the last argument is tagged `value`.
pub(super) fn assignment_call(
    heap: &mut Heap,
    interner: &mut r_core::intern::SymbolInterner,
) -> Option<ValueId> {
    use r_core::RObject;

    let current = heap.eval.primitive_call;
    if let Some(assignment) = heap.replacement_warning_call() {
        return Some(assignment);
    }
    if !heap.eval.jit.is_active() {
        return None;
    }
    let RObject::Language { car, cdr, .. } = *heap.object(current)? else {
        return None;
    };
    let getter = match heap.object(car) {
        Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).strip_suffix("<-"),
        _ => None,
    };
    let Some(getter) = getter.filter(|name| !name.is_empty()) else {
        // An alias or computed head still identifies a compiled setter.
        // Coercion warnings from unrelated primitives keep their context.
        return heap.eval.jit.is_compiled_setter().then_some(current);
    };
    let mut args = helpers::pairlist_cells(heap, cdr);
    let Some((rhs, tag)) = args.pop() else {
        return Some(current);
    };
    if args.is_empty()
        || !matches!(heap.object(tag), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "value")
    {
        return Some(current);
    }
    let getter = getter.to_owned();
    let getter = interner.intern_symbol(&getter);
    let mut lhs = Vec::with_capacity(args.len() + 1);
    lhs.push(helpers::symbol_object(heap, getter));
    lhs.extend(args.into_iter().map(|(arg, _)| arg));
    let lhs = super::language_rebuild(heap, &lhs);
    let assign = helpers::symbol_object(heap, interner.intern_symbol("<-"));
    Some(super::language_rebuild(heap, &[assign, lhs, rhs]))
}
