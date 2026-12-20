//! Retained-value and opaque typed-handle ownership across host evaluations.

use super::super::value_snapshot::bounded_snapshot;
use super::super::values::RValue;
use super::types::{PureSession, PureValueHandle};
use crate::value::id::ValueId;
use crate::value::roots::RootToken;

impl PureSession {
    fn retained_entry(&self, handle: u64) -> Option<(RootToken, ValueId)> {
        let token = *self.retained.get(&handle)?;
        let value = self.session.heap.arena.retained_roots.get(token)?;
        Some((token, value))
    }

    /// Evaluate code and retain the result as a host-held handle — the
    /// facade's define_retained exactly: the value stays live across
    /// collections until the embedder releases it.
    pub fn define_retained(&mut self, code: &str) -> Result<u64, String> {
        self.begin_evaluation();
        let full = self.session.eval_full(code);
        match (full.error, full.value) {
            (Some(message), _) => Err(message),
            (None, Some(value)) => {
                self.retained
                    .try_reserve(1)
                    .map_err(|_| "cannot reserve a retained handle")?;
                let handle =
                    super::session::next_host_id().ok_or("retained handle space exhausted")?;
                let token = self.session.heap.arena.retained_roots.register(value);
                self.retained.insert(handle, token);
                Ok(handle)
            }
            (None, None) => Err("evaluation produced no value".to_string()),
        }
    }

    /// Snapshot a retained value — the FFI boundary's read exactly.
    pub fn retained_snapshot(&self, handle: u64) -> Result<RValue, String> {
        match self.retained_entry(handle) {
            Some((_, value)) => bounded_snapshot(
                &self.session.heap,
                &self.session.interner,
                value,
                self.result_limit,
            ),
            None => Err("stale or unknown retained handle".to_string()),
        }
    }

    /// Whether the handle still references a live retained value.
    pub fn validate_retained(&self, handle: u64) -> bool {
        self.retained_entry(handle).is_some()
    }

    /// Replace a retained value with a fresh evaluation — the embedder's
    /// update path exactly as the facade's set_retained contract.
    pub fn set_retained(&mut self, handle: u64, code: &str) -> Result<(), String> {
        let (token, _) = self
            .retained_entry(handle)
            .ok_or_else(|| "stale or unknown retained handle".to_string())?;
        // Keep the previous value rooted while the replacement evaluates.
        // A failed evaluation must leave the original token usable.
        self.begin_evaluation();
        let full = self.session.eval_full(code);
        match (full.error, full.value) {
            (Some(message), _) => Err(message),
            (None, Some(value)) => self
                .session
                .heap
                .arena
                .retained_roots
                .replace(token, value)
                .then_some(())
                .ok_or_else(|| "stale or unknown retained handle".to_owned()),
            (None, None) => Err("evaluation produced no value".to_string()),
        }
    }

    /// Release a retained value — releasing twice is a harmless no-op
    /// exactly as the root table's generation discipline pins.
    pub fn remove_retained(&mut self, handle: u64) {
        if let Some(token) = self.retained.remove(&handle) {
            self.session.heap.arena.retained_roots.release(token);
        }
    }

    /// Evaluate `expr` and retain the result under a private host root,
    /// returning the opaque handle per the facade's define_handle
    /// contract. The value stays live across garbage collections until
    /// remove_handle releases it; R bindings never observe the root.
    pub fn define_handle(&mut self, expr: &str) -> Result<PureValueHandle, String> {
        self.begin_evaluation();
        let value = self.session.eval_value(expr).map_err(|e| format!("{e}"))?;
        let token = self.session.heap.arena.retained_roots.register(value);
        Ok(PureValueHandle {
            session_id: self.session_id,
            token_bits: token.to_bits(),
        })
    }

    fn validate_handle(
        &self,
        handle: &PureValueHandle,
    ) -> Result<crate::value::roots::RootToken, String> {
        if handle.session_id != self.session_id {
            return Err(format!(
                "value handle belongs to session {}, used on session {}",
                handle.session_id, self.session_id
            ));
        }
        let token = crate::value::roots::RootToken::from_bits(handle.token_bits);
        if self.session.heap.arena.retained_roots.get(token).is_none() {
            return Err("value handle refers to a released or stale slot".to_string());
        }
        Ok(token)
    }

    /// Materialize an owned typed snapshot of the handle's value. Reading
    /// never evaluates R code exactly as the facade's read contract —
    /// and because the snapshot is owned outright, no borrow guard
    /// constrains the session afterward.
    pub fn read_handle(&mut self, handle: &PureValueHandle) -> Result<RValue, String> {
        let token = self.validate_handle(handle)?;
        let value = self
            .session
            .heap
            .arena
            .retained_roots
            .get(token)
            .ok_or_else(|| "stale value handle".to_owned())?;
        bounded_snapshot(
            &self.session.heap,
            &self.session.interner,
            value,
            self.result_limit,
        )
    }

    /// Replace the slot's value with the result of evaluating `expr` in
    /// the global environment. On error the slot keeps its previous
    /// value exactly as the facade's write contract; the handle itself
    /// survives the write.
    pub fn set_handle(&mut self, handle: &PureValueHandle, expr: &str) -> Result<(), String> {
        let token = self.validate_handle(handle)?;
        self.begin_evaluation();
        let value = self.session.eval_value(expr).map_err(|e| format!("{e}"))?;
        self.session.heap.arena.retained_roots.replace(token, value);
        Ok(())
    }

    /// Evaluate `expr` with the slot's current value bound to `.` in a
    /// fresh private child frame of the global environment — the facade's
    /// update semantics exactly. Its successful result replaces the
    /// root; failed evaluation keeps the previous slot.
    pub fn update_handle(&mut self, handle: &PureValueHandle, expr: &str) -> Result<(), String> {
        let token = self.validate_handle(handle)?;
        let current = self
            .session
            .heap
            .arena
            .retained_roots
            .get(token)
            .ok_or_else(|| "stale value handle".to_owned())?;
        self.begin_evaluation();
        let global_env = self.session.global_env;
        let heap = &mut self.session.heap;
        let interner = &mut self.session.interner;
        let child = crate::value::env::new_environment(heap, global_env);
        let dot = interner.intern_symbol(".");
        crate::value::env::define(heap, child, dot, current).map_err(|e| format!("{e:?}"))?;
        let expressions = crate::value::parser::parse_native_expressions(expr, heap, interner)
            .map_err(|e| format!("{e}"))?;
        // Protect parsed batch roots just like the session drivers do —
        // a mid-loop collection inside the first expression must not free
        // the not-yet-evaluated tail this Rust loop alone still holds.
        let parsed_roots = heap.eval.eval_roots.frame();
        for expression in &expressions {
            parsed_roots.protect(*expression);
        }
        let mut last = crate::value::id::ValueId::NIL;
        for expression in &expressions {
            last = crate::value::eval::eval(heap, interner, *expression, child)
                .map_err(|e| format!("{e:?}"))?;
        }
        self.session.heap.arena.retained_roots.replace(token, last);
        Ok(())
    }

    /// Release the private owning root and invalidate the handle exactly
    /// as the facade's removal contract — later reads, writes and
    /// removals through the same handle fail validation.
    pub fn remove_handle(&mut self, handle: &PureValueHandle) -> Result<(), String> {
        let token = self.validate_handle(handle)?;
        self.session.heap.arena.retained_roots.release(token);
        Ok(())
    }
}
