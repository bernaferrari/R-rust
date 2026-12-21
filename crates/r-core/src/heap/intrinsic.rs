//! Runtime-owned roots shared by all collection entry points.

use super::{ConditionState, EvalState, PackageState, Runtime};
use crate::id::ValueId;

impl Runtime {
    pub(crate) fn extend_intrinsic_roots(&self, out: &mut Vec<ValueId>) {
        self.eval.extend_roots(out);
        out.extend(
            self.io
                .output_diversions
                .iter()
                .chain(&self.io.message_diversion)
                .map(|destination| destination.connection),
        );
        out.extend(self.io.connection_table.iter().flatten().copied());
        out.extend(
            self.io
                .text_connection_targets
                .values()
                .map(|(env, _)| *env),
        );
        self.conditions.extend_roots(out);
        out.extend(self.packages.global_env_id);
        out.extend(self.arena.retained_roots.roots());
        // Registered weakrefs are intrinsic roots exactly as GNU's global
        // weakref chain: registration, not ordinary object reachability,
        // keeps the weakref node alive until its key dies and its finalizer
        // obligation is discharged. Pending drains also keep the key alive —
        // GNU protects it while the finalizer is invoked, so collection must
        // not reuse the slot underneath the queued call.
        out.extend(self.registered_weakref_ids());
        for (weakref, finalizer) in &self.arena.pending_finalizers {
            out.push(*weakref);
            out.push(*finalizer);
            if let Some(crate::object::RObject::WeakRef { key, .. }) = self.object(*weakref) {
                out.push(*key);
            }
        }
    }
}

impl EvalState {
    fn extend_roots(&self, out: &mut Vec<ValueId>) {
        self.eval_roots.extend_roots(out);
        out.push(self.primitive_call);
        out.extend(self.group_continuation.map(|(args, _)| args));
        out.extend(self.loop_frames.iter().copied());
        for context in &self.contexts {
            out.push(context.frame);
            out.push(context.call);
            out.push(context.closure);
            out.push(context.callenv);
            out.push(context.supplied);
            out.push(context.srcref);
        }
        if let Some(rv) = self.exit_return_value {
            out.push(rv);
        }
        out.push(self.current_srcref);
        for cb in &self.task_callbacks {
            out.push(cb.func);
            if let Some(data) = cb.data {
                out.push(data);
            }
        }
        for (frame, handlers) in &self.exit_handlers {
            out.push(*frame);
            out.extend(handlers.iter().copied());
        }
        out.extend(self.s3_dispatch.iter().map(|(_, object, _)| *object));
        out.extend(self.s4_classes.values().filter_map(|entry| entry.validity));
        for methods in self.primitive_methods.values() {
            out.extend(methods.generic);
            out.extend(methods.table);
        }
        out.extend(self.debugged.iter().copied());
        out.extend(self.options.iter().map(|(_, value)| *value));
        if let Some(id) = self.options_width_fallback {
            out.push(id);
        }
    }
}

impl ConditionState {
    fn extend_roots(&self, out: &mut Vec<ValueId>) {
        out.push(self.error_call);
        for (call, srcref) in self.error_traceback.calls() {
            out.push(call);
            out.push(srcref);
        }
        for entry in &self.restart_stack {
            out.push(entry.handler);
            out.push(entry.object);
        }
        for entry in &self.calling_handlers {
            out.push(entry.handler);
            out.push(entry.call);
        }
        for entry in &self.global_handlers {
            out.push(entry.handler);
            out.push(entry.call);
        }
    }
}

impl PackageState {
    pub(crate) fn extend_gc_roots(&self, out: &mut Vec<ValueId>) {
        if let Some(id) = self.base_env_id {
            out.push(id);
        }
        if let Some(id) = self.base_namespace_id {
            out.push(id);
        }
        out.extend(self.device_list);
        out.extend(self.rate_reciprocal);
        out.extend(self.rate_scale_deviation);
        out.extend(self.nnet_layout.into_iter().flatten());
        out.extend(self.nnet_training.into_iter().flatten());
        out.extend(self.package_registry.values().copied());
        for runtime in self.namespace_runtime.values() {
            out.extend(runtime.namespace_env);
            out.extend(runtime.imports_env);
            out.extend(runtime.exports_env);
            out.extend(runtime.lazydata_env);
            out.extend(runtime.s3methods_env);
            out.extend(runtime.attached_env);
            out.extend(runtime.reference_envs.values().copied());
            for database in &runtime.lazy_databases {
                out.extend(database.reference_envs.values().copied());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::eval::{RSignal, set_error_call};
    use crate::gc::{RootSet, collect};
    use crate::heap::{CallingHandlerEntry, ContextFrame, Heap, RestartEntry, TaskCallbackEntry};
    use crate::id::ValueId;
    use crate::intern::SymbolInterner;
    use crate::object::RObject;
    use crate::roots::{RootStack, RootTable};

    fn collect_intrinsic(heap: &mut Heap) {
        collect(
            heap,
            &RootSet {
                stack: &RootStack::new(),
                table: &RootTable::new(),
                extra: &[],
            },
        );
    }

    #[test]
    fn runtime_fields_retain_distinct_values_until_removed() {
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        // Each field is the only path to its value. A shared sentinel would mask
        // missing edges in individual parts of the intrinsic trace.
        let ids: [_; 16] = std::array::from_fn(|i| heap.alloc(RObject::Integer(vec![i as i32])));
        let [
            frame,
            call,
            closure,
            callenv,
            supplied,
            srcref,
            func,
            data,
            option,
            local_call,
            local_handler,
            global_call,
            global_handler,
            handler,
            object,
            error,
        ] = ids;
        heap.eval.contexts.push(ContextFrame {
            frame,
            call,
            closure,
            callenv,
            supplied,
            srcref,
            nargs: 0,
        });
        heap.eval.task_callbacks.push(TaskCallbackEntry {
            id: 1,
            name: "callback".into(),
            func,
            data: Some(data),
        });
        heap.eval.options.push(("nwarnings".into(), option));
        let local = CallingHandlerEntry {
            exit: None,
            context_depth: 1,
            call: local_call,
            handler: local_handler,
            class_name: names.intern_string("warning"),
        };
        heap.conditions.calling_handlers.push(local);
        heap.conditions.global_handlers.push(CallingHandlerEntry {
            call: global_call,
            handler: global_handler,
            ..local
        });
        heap.conditions.restart_stack.push(RestartEntry {
            id: 1,
            handler,
            object,
        });
        heap.conditions.error_call = error;
        collect_intrinsic(&mut heap);
        for id in ids {
            assert!(heap.is_live(id), "missing root {id:?}");
        }
        heap.eval = Default::default();
        heap.conditions = Default::default();
        collect_intrinsic(&mut heap);
        for id in ids {
            assert!(!heap.is_live(id), "leaked root {id:?}");
        }
    }

    #[test]
    fn nested_warning_unwind_keeps_traceback_on_original_heap() {
        let mut owner = Heap::new();
        let mut names = SymbolInterner::new();
        let call = owner.alloc(RObject::Integer(vec![1]));
        let srcref = owner.alloc(RObject::Integer(vec![2]));
        let error = owner.alloc(RObject::Integer(vec![3]));
        owner.eval.contexts.push(ContextFrame {
            frame: ValueId::NIL,
            call,
            closure: ValueId::NIL,
            callenv: ValueId::NIL,
            supplied: ValueId::NIL,
            srcref,
            nargs: 0,
        });
        set_error_call(&mut owner, &names, error);
        owner.eval.contexts.pop();
        owner.eval.warning_dispatcher = Some(|heap, names, text, env, attribution| {
            let guard = heap.eval.eval_roots.frame();
            let temporary = guard.protect(heap.alloc(RObject::Integer(vec![4])));
            heap.defer_warning((text.into(), None));
            if text == "outer" {
                return heap.evaluator_warning(names, "inner", env, attribution);
            }
            collect_intrinsic(heap);
            assert!(heap.is_live(temporary));
            assert!(heap.is_live(attribution));
            assert_eq!(heap.eval.eval_roots.frame_depth(), 2);
            Err(RSignal::Abort)
        });
        let mut moved = std::mem::take(&mut owner);
        assert!(matches!(
            moved.evaluator_warning(&mut names, "outer", ValueId::NIL, call),
            Err(RSignal::Abort)
        ));
        assert!(owner.conditions.pending_warnings.is_empty());
        assert_eq!(moved.conditions.pending_warnings.len(), 2);
        assert_eq!(moved.eval.eval_roots.frame_depth(), 0);
        collect_intrinsic(&mut moved);
        assert_eq!(moved.live_count(), 3);
        assert!(moved.is_live(error) && moved.is_live(call) && moved.is_live(srcref));
        moved.conditions = Default::default();
        collect_intrinsic(&mut moved);
        assert_eq!(moved.live_count(), 0);
    }
}
