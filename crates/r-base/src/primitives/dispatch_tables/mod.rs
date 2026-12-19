//! Domain-partitioned primitive dispatch tables.

mod core_eval;
mod delegated;
mod dot_call;
mod external_graphics;
mod internal;
mod internal_ops;
mod io_system;
mod objects_s4;
mod stats_graphics;
mod vectors_math;

pub(super) use delegated::call_delegated_primitive;

use r_core::eval::{EvalError, EvalResult};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::primitive_ids::{C_PKG_DEP_SCAN, DOT_CALL, EXTERNAL_GRAPHICS, INTERNAL, PrimitiveId};

pub(super) fn call_primitive_cold(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    if id == INTERNAL {
        return internal::call(heap, interner, args, caller_env);
    }
    if id == DOT_CALL {
        return dot_call::call(heap, interner, args, caller_env);
    }
    if id == C_PKG_DEP_SCAN {
        return dot_call::package_dependencies_scan(heap, interner, args, caller_env);
    }
    if id == EXTERNAL_GRAPHICS {
        return external_graphics::call(heap, interner, args, caller_env);
    }
    if let Some(result) = core_eval::dispatch(heap, interner, id, args, caller_env) {
        return result;
    }
    if let Some(result) = io_system::dispatch(heap, interner, id, args, caller_env) {
        return result;
    }
    if let Some(result) = vectors_math::dispatch(heap, interner, id, args, caller_env) {
        return result;
    }
    if let Some(result) = stats_graphics::dispatch(heap, interner, id, args, caller_env) {
        return result;
    }
    if let Some(result) = objects_s4::dispatch(heap, interner, id, args, caller_env) {
        return result;
    }
    Err(EvalError::UnsupportedForm("unregistered primitive").into())
}
