//! Intrinsic runtime roots owned by the heap itself.

use super::Heap;
use crate::id::ValueId;

impl Heap {
    /// Append every heap-owned runtime edge the mark phase must preserve
    /// while evaluation is in flight. Statement-boundary collection sees
    /// most of these stacks empty; mid-evaluation collection is precisely
    /// when context frames, condition handlers, restart objects, in-flight
    /// primitive calls, and option values become structurally reachable
    /// only through the heap's runtime state rather than the workspace.
    pub(crate) fn extend_intrinsic_roots(&self, out: &mut Vec<ValueId>) {
        for context in &self.contexts {
            out.push(context.frame);
            out.push(context.call);
            out.push(context.closure);
            out.push(context.callenv);
            out.push(context.supplied);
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
        out.extend(self.debugged.iter().copied());
        if let Some(id) = self.global_env_id {
            out.push(id);
        }
        if let Some(id) = self.base_env_id {
            out.push(id);
        }
        if let Some(id) = self.base_namespace_id {
            out.push(id);
        }
        out.extend(self.package_registry.values().copied());
        for runtime in self.namespace_runtime.values() {
            out.extend(runtime.namespace_env);
            out.extend(runtime.imports_env);
            out.extend(runtime.exports_env);
            out.extend(runtime.lazydata_env);
            out.extend(runtime.s3methods_env);
            out.extend(runtime.attached_env);
            out.extend(runtime.reference_envs.values().copied());
        }
        // Registered weakrefs are intrinsic roots exactly as GNU's global
        // weakref chain: registration, not ordinary object reachability,
        // keeps the weakref node alive until its key dies and its finalizer
        // obligation is discharged. Pending drains also keep the key alive —
        // GNU protects it while the finalizer is invoked, so collection must
        // not reuse the slot underneath the queued call.
        out.extend(self.registered_weakref_ids());
        for (weakref, finalizer) in &self.pending_finalizers {
            out.push(*weakref);
            out.push(*finalizer);
            if let Some(crate::object::RObject::WeakRef { key, .. }) = self.object(*weakref) {
                out.push(*key);
            }
        }
        out.push(self.error_call);
        out.push(self.primitive_call);
        out.push(self.warning_call_override);
        for entry in &self.restart_stack {
            out.push(entry.handler);
            out.push(entry.object);
        }
        out.extend(self.calling_handlers.iter().map(|entry| entry.handler));
        out.extend(
            self.exiting_warning_handlers
                .iter()
                .map(|(_, handler, _)| *handler),
        );
        out.extend(self.options.iter().map(|(_, value)| *value));
        if let Some(id) = self.options_width_fallback {
            out.push(id);
        }
    }
}
