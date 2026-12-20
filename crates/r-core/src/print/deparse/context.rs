use std::cell::Cell;

use crate::eval::EvalError;
use crate::heap::Heap;
use crate::id::ValueId;
use crate::object::RObject;

use super::S_COMPAT;
use super::names::{deparse_name, deparse_quoted_string, is_syntactic_name};

/// Reserve space for one segment between walk entries, including
/// attributed values, call operands and error unwinding.
#[cfg(debug_assertions)]
pub(super) const DEPARSE_STACK_RESERVE: usize = 192 * 1024;
#[cfg(not(debug_assertions))]
pub(super) const DEPARSE_STACK_RESERVE: usize = 24 * 1024;

// The heap is immutably borrowed for the entire walk. Each ancestor lives
// in its own Rust stack frame and expires before a sibling is visited.
// ValueId includes the generation, so no pointer or global registry is
// needed. The S4 payload may visit the same value once with skip_s4 set.
pub(super) struct Ancestor<'a> {
    pub(super) value: ValueId,
    skip_s4: bool,
    parent: Option<&'a Ancestor<'a>>,
}

impl Ancestor<'_> {
    fn repeats(&self) -> bool {
        let mut cursor = self.parent;
        while let Some(entry) = cursor {
            if entry.value == self.value && entry.skip_s4 == self.skip_s4 {
                return true;
            }
            cursor = entry.parent;
        }
        false
    }
}

/// The immutable state one deparse walk threads through its recursion —
/// the control bitmap exactly as deparse.c's LocalParseData opts arranges,
/// plus the scoped layout counters. The counters copy downward rather than
/// mutating in place: every child frame receives the section it belongs to,
/// so no shared cell can leak state across entries or hosts.
#[derive(Clone, Copy)]
pub(super) struct DeparseCtx<'a> {
    pub(super) ancestors: Option<&'a Ancestor<'a>>,
    pub(super) failure: &'a Cell<Option<&'static str>>,
    pub(super) retained: &'a Cell<usize>,
    pub(super) stack_base: usize,
    pub(super) backtick: bool,
    pub(super) control: u32,
    pub(super) incurly: u32,
    pub(super) inlist: u32,
    pub(super) skip_s4: bool,
    pub(super) right_op_prec: Option<u8>,
}

impl<'a> DeparseCtx<'a> {
    pub(super) fn new(
        control: u32,
        failure: &'a Cell<Option<&'static str>>,
        retained: &'a Cell<usize>,
    ) -> Self {
        DeparseCtx {
            ancestors: None,
            failure,
            retained,
            stack_base: crate::eval::stack_watermark(),
            backtick: true,
            control,
            incurly: 0,
            inlist: 0,
            skip_s4: false,
            right_op_prec: None,
        }
    }

    // Sibling renderings stay live until their parent assembles its
    // result. Account them once, including repeated edges in a shared DAG.
    pub(super) fn fits(self, heap: &Heap, more: usize) -> bool {
        if self.failure.get().is_some() {
            return false;
        }
        if let Err(EvalError::TypeError(reason)) =
            heap.check_allocation(self.retained.get().saturating_add(more), 1)
        {
            self.failure.set(Some(reason));
            return false;
        }
        true
    }

    pub(super) fn hold(self, heap: &Heap, bytes: usize) -> bool {
        if !self.fits(heap, bytes) {
            return false;
        }
        self.retained.set(self.retained.get().saturating_add(bytes));
        true
    }

    // The recursive ancestor stack sees car edges, but never the cdr
    // spine. Check that spine without collecting IDs or reading any lazy
    // elements. An improper tail ends the same prefix as the renderer.
    pub(super) fn spine_len(self, heap: &Heap, start: ValueId) -> usize {
        let mut count: usize = 0;
        let mut slow = start;
        let mut fast = start;
        while let Some(RObject::Pairlist { cdr, .. }) = heap.object(fast) {
            count += 1;
            fast = *cdr;
            if count.is_multiple_of(2) {
                let Some(RObject::Pairlist { cdr, .. }) = heap.object(slow) else {
                    break;
                };
                slow = *cdr;
            }
            if fast == slow {
                self.failure.set(Some("cannot deparse a cyclic object"));
                return 0;
            }
        }
        count
    }

    pub(super) fn enter(self, heap: &Heap, mut value: ValueId) -> Option<(Ancestor<'a>, usize)> {
        if self.failure.get().is_some() {
            return None;
        }
        // Use the active evaluator's budget when available. Standalone walks
        // measure from their own entry, even without host stack bounds.
        let evaluating = heap.limits.eval_depth > 0 && heap.limits.eval_stack_base != 0;
        let (base, budget) = if evaluating {
            (
                heap.limits.eval_stack_base,
                crate::eval::effective_stack_budget(heap),
            )
        } else {
            // An earlier evaluation may have measured a different thread.
            (
                self.stack_base,
                heap.limits
                    .eval_stack_budget
                    .unwrap_or(crate::eval::DEFAULT_EVAL_STACK_BUDGET),
            )
        };
        let here = if cfg!(miri) {
            base
        } else {
            crate::eval::stack_watermark()
        };
        let needed = base.abs_diff(here).saturating_add(DEPARSE_STACK_RESERVE);
        let remaining = if cfg!(miri) {
            None
        } else {
            stacker::remaining_stack()
        };
        // stacker 0.1.25 has no bounds on Android or wasm32. Keep its
        // unmeasured default within the portable release budget even with
        // larger debug frames. Android embedders can supply a known budget.
        let unmeasured = remaining.is_none()
            && (cfg!(target_arch = "wasm32")
                || (cfg!(target_os = "android") && heap.limits.eval_stack_budget.is_none()));
        if needed > budget
            || (unmeasured && needed > 384 * 1024)
            || remaining
                .is_some_and(|n| n < DEPARSE_STACK_RESERVE + crate::eval::EVAL_STACK_THREAD_MARGIN)
        {
            self.failure.set(Some("deparse nesting too deep"));
            return None;
        }

        // Plain singleton lists add only a list(...) wrapper. Follow this
        // deterministic path iteratively. A longer run than the live heap
        // must repeat, and any cycle leaving the run must revisit its end.
        let mut wrappers = 0;
        while let Some(slot) = heap.get(value) {
            if slot.attrib != ValueId::NIL || slot.flags.s4() {
                break;
            }
            let RObject::List(items) = &slot.body else {
                break;
            };
            let [child] = items.as_slice() else { break };
            wrappers += 1;
            if *child == value || wrappers > heap.live_object_count() {
                self.failure.set(Some("cannot deparse a cyclic object"));
                return None;
            }
            value = *child;
        }
        let entry = Ancestor {
            value,
            skip_s4: self.skip_s4,
            parent: self.ancestors,
        };
        if entry.repeats() {
            self.failure.set(Some("cannot deparse a cyclic object"));
            return None;
        }
        Some((entry, wrappers))
    }

    pub(super) fn symbol(self, text: &str) -> String {
        if self.control & S_COMPAT != 0 && !is_syntactic_name(text) {
            deparse_quoted_string(text)
        } else if self.backtick {
            deparse_name(text)
        } else {
            text.to_owned()
        }
    }

    pub(super) fn tag(self, text: &str) -> String {
        if self.backtick || is_syntactic_name(text) {
            deparse_name(text)
        } else {
            deparse_quoted_string(text)
        }
    }

    pub(super) fn without_skip_s4(mut self) -> Self {
        self.skip_s4 = false;
        self
    }

    pub(super) fn enter_curly(mut self) -> Self {
        self.incurly = self.incurly.saturating_add(1);
        self
    }

    pub(super) fn enter_inlist(mut self) -> Self {
        self.inlist = self.inlist.saturating_add(1);
        self
    }

    pub(super) fn inside_curly(self) -> bool {
        self.incurly > 0
    }

    pub(super) fn inside_inlist(self) -> bool {
        self.inlist > 0
    }
}

/// Structural layout markers embedded in the flat rendering exactly as
/// deparse.c's writeline/indent state machine arranges. They never
/// survive into the emitted text: the width-cut post-processor expands
/// them into newlines and indentation while tracking the same len/indent
/// counter GNU threads through one pass. Control bytes never appear in
/// deparsed content — string literals escape them — so the markers are
/// unambiguous in the flat stream.
pub(super) const LAYOUT_INC: char = '\u{1}';
pub(super) const LAYOUT_DEC: char = '\u{2}';
pub(super) const LAYOUT_NL: char = '\u{3}';
// Binary-expression frames are deliberately distinct: unlike braces and
// calls they do not indent the expression's first line, but once their
// operator breaks the width the continuation gains one level until the
// frame closes, exactly as binop2buff's lazy indentation arranges.
pub(super) const LAYOUT_BIN_INC: char = '\u{4}';
pub(super) const LAYOUT_BIN_DEC: char = '\u{5}';
// Atomic vector constructors need vector2buff's unincremented width-break
// frame, unlike a language call to c(), which is an ordinary args2buff
// frame. The marker sits between the constructor name and its parenthesis
// in the flat stream and never reaches emitted text.
pub(super) const LAYOUT_ATOMIC_C: char = '\u{6}';
// Spaced PP_BINARY operators carry their width decision structurally at
// the operator's tail. The flat text alone cannot distinguish that infix
// position from a call argument's `tag =` separator — both spell as a
// spaced equals — so the scanner must never recover operatorhood lexically.
pub(super) const LAYOUT_BIN_OP: char = '\u{7}';
// Pairlist constructors (`as.pairlist(alist(...))` / `pairlist(...)`) do not
// break at their own argument commas in GNU's deparse.c, unlike language calls
// to `alist(...)` or `pairlist(...)`.
pub(super) const LAYOUT_NO_BREAK: char = '\u{8}';
// vec2buff checks the width before the first list or expression element.
// A language call with the same spelling is an args2buff frame instead.
pub(super) const LAYOUT_FIRST_ELEMENT: char = '\u{e}';
/// GNU writes non-syntactic list labels verbatim, even embedded quotes.
/// Protect their punctuation from the layout pass without changing its width.
pub(super) const LAYOUT_LITERAL: char = '\u{f}';
