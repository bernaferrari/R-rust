//! Dynamic evaluator state. A scope lends the heap to its body and runs
//! the matching restoration on return, R signals, and Rust unwinding.

use super::{CallingHandlerEntry, ContextFrame, Heap};
use crate::id::ValueId;

/// An interpreted subscript inherits the source assignment until a closure,
/// handler or restart supplies a nearer call. Compiled indices execute before
/// the setter and keep their own attribution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ReplacementContext {
    frames: usize,
    handlers: usize,
    restart: Option<ValueId>,
}

impl ReplacementContext {
    fn current(heap: &Heap) -> Self {
        Self {
            frames: heap.eval.contexts.len(),
            handlers: heap.conditions.calling_handlers.len(),
            restart: heap.conditions.restart_context.map(|context| context.call),
        }
    }
}

struct Scope<'a, F: FnMut(&mut Heap)> {
    heap: &'a mut Heap,
    restore: F,
}

impl<F: FnMut(&mut Heap)> Drop for Scope<'_, F> {
    #[inline]
    fn drop(&mut self) {
        (self.restore)(self.heap);
    }
}

impl Heap {
    #[inline]
    pub(crate) fn with_cleanup<T>(
        &mut self,
        restore: impl FnMut(&mut Heap),
        body: impl FnOnce(&mut Heap) -> T,
    ) -> T {
        let scope = Scope {
            heap: self,
            restore,
        };
        body(scope.heap)
    }

    /// The active primitive call is an intrinsic root. Keep its suspended
    /// caller alive too when collections are possible during dispatch.
    #[inline]
    pub fn with_primitive_call<T>(
        &mut self,
        call: ValueId,
        body: impl FnOnce(&mut Heap) -> T,
    ) -> T {
        let previous = self.eval.primitive_call;
        let special = self.eval.special_internal_env;
        let _roots = (previous != ValueId::NIL && !self.opaque_primitive_active()).then(|| {
            let roots = self.eval.eval_roots.frame();
            roots.protect(previous);
            roots
        });
        self.eval.primitive_call = call;
        self.with_cleanup(
            |heap| {
                heap.eval.primitive_call = previous;
                heap.eval.special_internal_env = special;
            },
            body,
        )
    }

    pub(crate) fn with_replacement_call<T>(
        &mut self,
        setter: ValueId,
        assignment: ValueId,
        body: impl FnOnce(&mut Heap) -> T,
    ) -> T {
        let previous_call = self.eval.replacement_call.replace((setter, assignment));
        let previous_context = self.eval.replacement_context;
        self.eval.replacement_context =
            (!self.eval.jit.is_active()).then(|| ReplacementContext::current(self));
        self.with_cleanup(
            |heap| {
                heap.eval.replacement_call = previous_call;
                heap.eval.replacement_context = previous_context;
            },
            body,
        )
    }

    pub fn replacement_warning_call(&self) -> Option<ValueId> {
        let (setter, assignment) = self.eval.replacement_call?;
        let direct = setter == self.eval.primitive_call;
        let in_index = !self.eval.jit.is_active()
            && self.eval.replacement_context == Some(ReplacementContext::current(self));
        (direct || in_index).then_some(assignment)
    }

    /// A frame's call site stays rooted in the context stack while the
    /// body advances its own source reference.
    #[inline]
    pub(crate) fn with_context<T>(
        &mut self,
        context: ContextFrame,
        body: impl FnOnce(&mut Heap) -> T,
    ) -> T {
        let depth = self.eval.contexts.len();
        let srcref = context.srcref;
        self.eval.contexts.push(context);
        self.with_cleanup(
            |heap| {
                heap.eval.current_srcref = srcref;
                heap.eval.contexts.truncate(depth);
            },
            body,
        )
    }

    /// eval and withCallingHandlers contribute a traceback entry while
    /// their arguments continue to evaluate in the caller's environment.
    pub(crate) fn with_wrapper_context<T>(
        &mut self,
        call: ValueId,
        args: ValueId,
        caller_env: ValueId,
        body: impl FnOnce(&mut Heap) -> T,
    ) -> T {
        let context = ContextFrame {
            frame: ValueId::NIL,
            call,
            closure: ValueId::NIL,
            nargs: crate::prim::raw_args(self, args).len(),
            callenv: caller_env,
            supplied: ValueId::NIL,
            srcref: self.eval.current_srcref,
        };
        self.with_primitive_call(call, |heap| heap.with_context(context, body))
    }

    #[inline]
    pub(crate) fn with_calling_handlers<T>(
        &mut self,
        handlers: &[CallingHandlerEntry],
        body: impl FnOnce(&mut Heap) -> T,
    ) -> T {
        let depth = self.conditions.calling_handlers.len();
        self.with_cleanup(
            |heap| heap.conditions.calling_handlers.truncate(depth),
            |heap| {
                heap.conditions.calling_handlers.extend_from_slice(handlers);
                body(heap)
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::{EvalResult, RSignal, eval, eval_replacement_setter};
    use crate::intern::SymbolInterner;
    use crate::object::RObject;
    use crate::parser::parse_native_expressions;
    use crate::primitive_ids as p;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    #[test]
    fn nested_dispatch_restores_suspended_calls_on_signal_and_panic() {
        let mut heap = Heap::new();
        let outer = heap.alloc(RObject::Integer(vec![1]));
        let inner = heap.alloc(RObject::Integer(vec![2]));
        let result: EvalResult = heap.with_primitive_call(outer, |heap| {
            heap.eval.special_internal_env = Some(ValueId::GLOBAL_ENV);
            let result = heap.with_primitive_call(inner, |heap| {
                assert!(heap.eval.eval_roots.roots().any(|id| id == outer));
                assert_eq!(heap.eval.primitive_call, inner);
                heap.eval.special_internal_env = None;
                Err(RSignal::Abort)
            });
            assert_eq!(heap.eval.primitive_call, outer);
            assert_eq!(heap.eval.special_internal_env, Some(ValueId::GLOBAL_ENV));
            let panic = catch_unwind(AssertUnwindSafe(|| {
                heap.with_primitive_call(inner, |heap| {
                    heap.eval.special_internal_env = None;
                    panic!("dispatch failed");
                });
            }));
            assert!(panic.is_err());
            assert_eq!(heap.eval.primitive_call, outer);
            assert_eq!(heap.eval.special_internal_env, Some(ValueId::GLOBAL_ENV));
            result
        });
        assert_eq!(result, Err(RSignal::Abort));
        assert_eq!(heap.eval.primitive_call, ValueId::NIL);
        assert_eq!(heap.eval.special_internal_env, None);
        assert_eq!(heap.eval.eval_roots.frame_depth(), 0);
    }

    #[test]
    fn setter_panic_unwinds_eval_handler_and_restart_extents() {
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        let env = crate::env::new_environment(&mut heap, ValueId::EMPTY_ENV);
        for (name, id) in [
            ("withCallingHandlers", p::WITH_CALLING_HANDLERS),
            ("withRestarts", p::WITH_RESTARTS),
            ("eval", p::EVAL_FN),
            (".Internal", p::INTERNAL),
        ] {
            let fun = heap.alloc(RObject::Primitive(id));
            crate::env::define(&mut heap, env, names.intern_symbol(name), fun).unwrap();
        }
        let exprs = parse_native_expressions(
            "withCallingHandlers(withRestarts(eval(payload), retry=1), warning=2);
             .Internal(Recall()); 42",
            &mut heap,
            &mut names,
        )
        .unwrap();
        let payload = heap.alloc(RObject::Expression(vec![exprs[1]]));
        crate::env::define(&mut heap, env, names.intern_symbol("payload"), payload).unwrap();
        heap.eval.current_srcref = exprs[2];
        heap.eval.primitive_dispatcher = Some(|heap, _, id, _, env| {
            assert_eq!(id, p::INTERNAL);
            assert!(heap.opaque_primitive_active());
            assert_eq!(heap.eval.special_internal_env, Some(env));
            assert_eq!(heap.eval.current_srcref, ValueId::NIL);
            assert_eq!(heap.eval.contexts.len(), 3);
            assert!(heap.eval.replacement_call.is_some());
            assert!(heap.eval.replacement_context.is_some());
            assert_eq!(heap.replacement_warning_call(), None);
            assert_eq!(heap.conditions.calling_handlers.len(), 1);
            assert_eq!(heap.conditions.restart_stack.len(), 1);
            assert!(heap.conditions.restart_context.is_some());
            panic!("injected dispatcher panic");
        });
        let panic = catch_unwind(AssertUnwindSafe(|| {
            eval_replacement_setter(&mut heap, &mut names, exprs[0], exprs[2], env)
        }))
        .unwrap_err();
        assert_eq!(
            panic.downcast_ref::<&str>(),
            Some(&"injected dispatcher panic")
        );
        assert_eq!(heap.eval.current_srcref, exprs[2]);
        assert_eq!(heap.eval.primitive_call, ValueId::NIL);
        assert_eq!(heap.eval.special_internal_env, None);
        assert_eq!(heap.eval.replacement_call, None);
        assert_eq!(heap.eval.replacement_context, None);
        assert!(!heap.opaque_primitive_active());
        assert!(heap.eval.contexts.is_empty());
        assert!(heap.conditions.calling_handlers.is_empty());
        assert!(heap.conditions.restart_stack.is_empty());
        assert!(heap.conditions.restart_context.is_none());
        assert!(!heap.conditions.error_signaled);
        assert_eq!(heap.limits.eval_depth, 0);
        assert_eq!(heap.eval.eval_roots.frame_depth(), 0);
        assert_eq!(eval(&mut heap, &mut names, exprs[2], env), Ok(exprs[2]));
    }

    #[test]
    fn panicking_exit_handler_restores_enclosing_return_value_and_visibility() {
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        let env = crate::env::new_environment(&mut heap, ValueId::EMPTY_ENV);
        let fun = heap.alloc(RObject::Primitive(p::LIST));
        let handler = heap.alloc(RObject::Language {
            car: fun,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        heap.eval.exit_handlers.insert(env, vec![handler]);
        heap.eval.primitive_dispatcher = Some(|heap, _, _, _, _| {
            heap.eval.visible = true;
            panic!("exit handler failed");
        });
        heap.eval.visible = false;
        heap.eval.exit_return_value = Some(fun);
        let panic = catch_unwind(AssertUnwindSafe(|| {
            crate::eval::finish_closure_activation(&mut heap, &mut names, env, Ok(ValueId::NIL))
        }));
        assert!(panic.is_err());
        assert!(!heap.eval.visible);
        assert_eq!(heap.eval.exit_return_value, Some(fun));
        assert!(heap.eval.exiting_frames.is_empty());
        assert!(heap.eval.exit_handlers.is_empty());
        assert_eq!(heap.eval.eval_roots.frame_depth(), 0);
    }
}
