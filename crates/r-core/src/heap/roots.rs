//! Root-visibility guards for dynamic extents the evaluator cannot inspect.

use super::Heap;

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
}
