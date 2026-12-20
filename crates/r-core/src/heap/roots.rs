//! Root-visibility guards for dynamic extents the evaluator cannot inspect.

use super::{Heap, SlotState};
use crate::id::ValueId;
use crate::object::RObject;

/// RAII guard for one opaque primitive activation — while it is alive the
/// loop-safepoint collector vetoes every mid-evaluation round because the
/// activation's Rust-local temporaries are invisible to the tracer. The
/// count decrements exactly once when the guard drops, however evaluation
/// exits the primitive.
#[must_use = "the veto lasts exactly as long as the guard is held"]
pub struct OpaquePrimitiveGuard {
    depth: std::rc::Rc<std::cell::Cell<usize>>,
}

impl Drop for OpaquePrimitiveGuard {
    fn drop(&mut self) {
        debug_assert!(self.depth.get() > 0, "opaque primitive depth underflow");
        self.depth.set(self.depth.get().saturating_sub(1));
    }
}

impl Heap {
    /// Enter a primitive activation whose Rust-local temporaries are not
    /// individually visible to the evaluator's root frames. The returned
    /// RAII guard owns the exit: dropping it on any path — normal return,
    /// signal propagation, or panic unwinding — restores the depth, so the
    /// veto can never leak open and silently disable loop collection for
    /// the rest of the session.
    pub fn enter_opaque_primitive(&mut self) -> OpaquePrimitiveGuard {
        self.eval
            .opaque_primitive_depth
            .set(self.eval.opaque_primitive_depth.get() + 1);
        OpaquePrimitiveGuard {
            depth: std::rc::Rc::clone(&self.eval.opaque_primitive_depth),
        }
    }

    /// True while any opaque primitive activation is on the Rust stack.
    pub fn opaque_primitive_active(&self) -> bool {
        self.eval.opaque_primitive_depth.get() > 0
    }

    pub(crate) fn sole_opaque_primitive(&self) -> bool {
        self.eval.opaque_primitive_depth.get() == 1
    }

    /// Commit a same-shape numeric array replacement into the old slot
    /// when the write has detached it from every observable root. Only
    /// the assignment itself may be opaque: an enclosing primitive could
    /// still be holding the old value in an untraced local.
    pub fn reuse_detached_array(&mut self, old: ValueId, new: ValueId, result: ValueId) -> bool {
        if old == new || !self.sole_opaque_primitive() {
            return false;
        }
        let (Some(before), Some(after)) = (self.get(old), self.get(new)) else {
            return false;
        };
        if before.attrib != after.attrib || before.flags.s4() || after.flags.s4() {
            return false;
        }
        let compatible = match (&before.body, &after.body) {
            (RObject::Integer(a), RObject::Integer(b)) => a.len() == b.len(),
            (RObject::Real(a), RObject::Real(b)) => a.len() == b.len(),
            _ => false,
        };
        if !compatible || !crate::gc::detached_after_assignment(self, old, result) {
            return false;
        }
        let (Some(i), Some(j)) = (old.slot_index(), new.slot_index()) else {
            return false;
        };
        // Invalidate sequence summaries and atomic-leaf metadata through
        // the ordinary mutable access path before borrowing both buffers.
        if self.get_mut(old).is_none() {
            return false;
        }
        let Some([SlotState::Occupied(before), SlotState::Occupied(after)]) =
            self.arena.slots.get_disjoint_mut([i, j])
        else {
            return false;
        };
        match (&mut before.body, &after.body) {
            (RObject::Integer(a), RObject::Integer(b)) => a.copy_from_slice(b),
            (RObject::Real(a), RObject::Real(b)) => a.copy_from_slice(b),
            _ => return false,
        }
        true
    }
}
