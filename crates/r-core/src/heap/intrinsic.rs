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
        out.extend(self.s4_classes.values().filter_map(|(_, _, validity)| *validity));
        out.extend(self.debugged.iter().copied());
        if let Some(id) = self.global_env_id {
            out.push(id);
        }
        if let Some(id) = self.base_env_id {
            out.push(id);
        }
        out.extend(self.package_registry.values().copied());
        out.push(self.error_call);
        out.push(self.primitive_call);
        out.push(self.warning_call_override);
        for entry in &self.restart_stack {
            out.push(entry.handler);
            out.push(entry.object);
        }
        out.extend(self.calling_handlers.iter().map(|entry| entry.handler));
        out.extend(self.exiting_warning_handlers.iter().map(|(_, handler, _)| *handler));
        out.extend(self.options.iter().map(|(_, value)| *value));
        if let Some(id) = self.options_width_fallback {
            out.push(id);
        }
    }
}
