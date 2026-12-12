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
        out.extend(
            self.s4_classes
                .values()
                .filter_map(|(_, _, validity)| *validity),
        );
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
