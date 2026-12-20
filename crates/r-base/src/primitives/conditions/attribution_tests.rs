use super::super::*;
use super::stop_message::stop_condition;
use super::warnings::signal_warning_with_call;
use r_core::gc::{RootSet, collect};
use r_core::roots::{RootStack, RootTable};

#[test]
fn stop_condition_copies_only_for_unhandled_errors_after_admission() {
    let mut heap = Heap::new();
    let mut names = SymbolInterner::new();
    let bytes = vec![0xff; 4096];
    let condition = r_core::apply::make_condition_bytes(
        &mut heap,
        &mut names,
        &bytes,
        ValueId::NIL,
        &["error", "condition"],
        None,
    )
    .unwrap();
    heap.conditions
        .calling_handlers
        .push(r_core::heap::CallingHandlerEntry {
            exit: Some(7),
            context_depth: 0,
            call: ValueId::NIL,
            class_name: names.intern_string("error"),
            handler: ValueId::NIL,
        });
    let base = heap.payload_bytes();
    heap.limits.memory_cap_bytes = Some(base);
    assert!(matches!(
        stop_condition(&mut heap, &mut names, condition, ValueId::NIL),
        Err(RSignal::RestartInvoke(invoke))
            if invoke.id == 7 && invoke.args == [(condition, ValueId::NIL)]
    ));
    heap.conditions.calling_handlers.clear();
    heap.limits.memory_cap_bytes = Some(base + bytes.len() - 1);
    assert!(matches!(
        stop_condition(&mut heap, &mut names, condition, ValueId::NIL),
        Err(RSignal::Error(err))
            if matches!(err.as_ref(), EvalError::TypeError("memory limit exceeded"))
    ));
    assert_eq!(heap.payload_bytes(), base);
    assert!(!heap.limits.memory_cap_tripped);
    heap.limits.memory_cap_bytes = Some(base + bytes.len());
    let mut result = stop_condition(&mut heap, &mut names, condition, ValueId::NIL);
    let charge = heap.hold_pending_error(&mut result).unwrap();
    assert_eq!(heap.payload_bytes(), base + bytes.len());
    assert!(matches!(
        result,
        Err(RSignal::Error(err))
            if matches!(err.as_ref(), EvalError::ByteCondition(raw) if *raw == bytes)
    ));
    drop(charge);
    assert_eq!(heap.payload_bytes(), base);
}

#[test]
fn math_warning_batch_checks_workspace_and_drains_even_on_denial() {
    let mut heap = Heap::new();
    let mut names = SymbolInterner::new();
    for text in ["first\n", "second\n"] {
        r_math::error::warn_message_to(text, &mut heap.math.warnings);
    }
    let before = heap.payload_bytes();
    let depth = heap.eval.eval_roots.frame_depth();
    heap.limits.memory_cap_bytes = Some(before + 12);
    let result = call_primitive(&mut heap, &mut names, GLOBALENV, ValueId::NIL, ValueId::NIL);
    assert!(matches!(
        result,
        Err(RSignal::Error(err))
            if matches!(err.as_ref(), EvalError::TypeError("memory limit exceeded"))
    ));
    assert_eq!(heap.payload_bytes(), before);
    assert_eq!(heap.eval.eval_roots.frame_depth(), depth);
    assert!(heap.conditions.pending_warnings.is_empty());
    heap.limits.memory_cap_bytes = None;
    r_math::error::warn_message_to("fresh\n", &mut heap.math.warnings);
    call_primitive(&mut heap, &mut names, GLOBALENV, ValueId::NIL, ValueId::NIL).unwrap();
    assert_eq!(
        heap.conditions.pending_warnings,
        [(b"fresh".to_vec(), None)]
    );
    assert_eq!(heap.payload_bytes(), before);
}

#[test]
fn warning_render_denial_releases_workspace_and_skips_output() {
    for level in [0, 1, 2] {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let warn = heap.alloc(RObject::Integer(vec![level]));
        heap.eval.options.push(("warn".to_string(), warn));
        let before = heap.payload_bytes();
        let depth = heap.eval.eval_roots.frame_depth();
        heap.limits.memory_cap_bytes = Some(before + 3);
        let result = signal_warning_with_call(
            &mut heap,
            &mut interner,
            "warning text",
            ValueId::NIL,
            ValueId::NIL,
        );
        assert!(matches!(
            result,
            Err(RSignal::Error(err))
                if matches!(err.as_ref(), EvalError::TypeError("memory limit exceeded"))
        ));
        assert_eq!(heap.payload_bytes(), before);
        assert_eq!(heap.eval.eval_roots.frame_depth(), depth);
        assert!(heap.conditions.pending_warnings.is_empty());
        assert_eq!(heap.conditions.error_call, ValueId::NIL);
    }
}

#[test]
fn warning_snapshot_is_owned_and_releases_call() {
    let mut heap = Heap::new();
    let mut interner = SymbolInterner::new();
    let call =
        r_core::parser::parse_native_expressions("sqrt(-1)", &mut heap, &mut interner).unwrap()[0];
    let depth = heap.eval.eval_roots.frame_depth();
    signal_warning_with_call(&mut heap, &mut interner, "domain", ValueId::NIL, call).unwrap();
    assert_eq!(heap.eval.eval_roots.frame_depth(), depth);
    collect(
        &mut heap,
        &RootSet {
            stack: &RootStack::new(),
            table: &RootTable::new(),
            extra: &[],
        },
    );
    assert!(heap.object(call).is_none());
    assert_eq!(
        heap.conditions.pending_warnings,
        [(b"domain".to_vec(), Some("sqrt(-1)".to_owned()))]
    );
    let other = Heap::new();
    assert!(other.conditions.pending_warnings.is_empty());
}
