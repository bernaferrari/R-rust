#![forbid(unsafe_code)]
//! The `ValueId`-native evaluator core.
//!
//! Handles expression dispatch, symbol resolution with promise forcing,
//! closure application with lazy argument promises, control flow, and
//! primitive dispatch over the direct heap with `#![forbid(unsafe_code)]`.

mod call;
mod closure;
mod control;
mod dots;
pub mod jit;
mod limits;
mod match_call;
mod node;
mod traceback;

pub use call::{eval_replacement_setter, rewrite_call_head};
pub use closure::{
    apply_closure_dispatched, apply_closure_method_dispatch, apply_closure_public,
    apply_closure_with_bindings, apply_closure_with_id, finish_closure_activation,
};
use closure::{collect_args, collect_formals};
pub use control::{
    brace_form, for_form, if_form, repeat_form, sequence_elements, truthy, while_form,
};
pub use dots::{dots_cells, dots_cells_in, dots_elt, parse_dotdot_index};
pub use limits::{
    DEFAULT_EVAL_DEPTH, DEFAULT_EVAL_STACK_BUDGET, EVAL_STACK_RESERVE, EVAL_STACK_THREAD_MARGIN,
    protect_eval_result_payload, traversal_stack_remaining,
};
pub use match_call::{
    MATCH_CALL_FORMALS, match_fixed_arguments, match_raw_args_with_warnings, reconstruct_call,
};
pub use node::{
    eval, eval_dynamic, force_if_promise, new_promise, unnamed_missing_argument,
    unwrap_bytecode_expr,
};
pub use traceback::{ErrorTraceback, TraceFrame, set_error_call, set_error_call_with_frames};

pub(crate) use call::{call, lookup_callable};
pub(crate) use control::factor_as_character;
pub(crate) use limits::{
    effective_stack_budget, eval_entry_guard, maybe_collect_at_iteration_boundary,
    measure_thread_stack_into, stack_watermark,
};

use call::attribute_error_call;
pub(crate) use call::read_active_binding;
use closure::{apply_closure, collect_pairlist};
use control::{brace_form_at, condition_truth, eval_block, run_for, run_while};
use dots::{args_have_dots, splice_dots};
use limits::{
    collect_between_statements, control_args, eval_cancelled, eval_deadline_exceeded,
    eval_depth_ceiling, eval_stack_guard, with_evaluation,
};
pub(crate) use match_call::{expression as promise_expression, match_positions, match_primitive};
use node::{eval_checked, eval_node, eval_symbol, resolve_call_head};

use crate::env;
use crate::heap::{ContextFrame, Heap};
use crate::id::ValueId;
use crate::intern::{SymId, SymbolInterner};
use crate::object::RObject;

/// Defensive ceiling for bytecode argument-count checks shared with `jit::imported`.
const MAX_LIST_LENGTH: usize = 100_000;

/// Evaluation failures. Variants carrying `SymId`/`&'static str` describe
/// the failure the way the GNU error surface would; the migration replaces
/// this enum with structured `RSignal` values as control flow lands.
#[derive(Debug, Clone, PartialEq)]
pub enum EvalError {
    /// GNU: "object 'x' not found".
    UnboundVariable(String),
    /// GNU: "could not find function" / object is not callable.
    NotCallable,
    /// GNU: "could not find function \"name\"" — the call-head lookup
    /// skipping non-callable bindings found nothing applicable.
    UnboundFunction(String),
    /// GNU: "missing argument" when a required formal is absent.
    MissingArgument(String),
    /// GNU's classed missing-argument error raised through `get()` —
    /// same message as ordinary forcing, with the getMissingError
    /// subclass condition introspection depends on.
    GetMissingArgument(String),
    /// A promise whose forcing recurses into itself — GNU: circularity.
    RecursiveForcing,
    NodeStackOverflow,
    ExpressionStackOverflow,
    /// The form is outside the migrated subset; shrinks to zero as the
    /// migration completes.
    UnsupportedForm(&'static str),
    /// Operand types do not support the primitive — GNU: "non-numeric
    /// argument to binary operator" and friends.
    TypeError(&'static str),
    /// A user-raised condition through `stop()` — GNU's error objects
    /// carry messages; the migration slice carries the text.
    Condition(String),
    /// An error message owning bytes that are not necessarily valid UTF-8.
    /// GNU's `%s` diagnostics can carry the offending input verbatim; this
    /// variant keeps those bytes intact until condition construction.
    ByteCondition(Vec<u8>),
}

impl EvalError {
    pub(crate) fn dynamic_capacity(&self) -> usize {
        match self {
            Self::Condition(text)
            | Self::UnboundVariable(text)
            | Self::UnboundFunction(text)
            | Self::MissingArgument(text)
            | Self::GetMissingArgument(text) => text.capacity(),
            Self::ByteCondition(bytes) => bytes.capacity(),
            Self::NotCallable
            | Self::RecursiveForcing
            | Self::NodeStackOverflow
            | Self::ExpressionStackOverflow
            | Self::UnsupportedForm(_)
            | Self::TypeError(_) => 0,
        }
    }

    pub fn stack_overflow(&self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::NodeStackOverflow => Some(("nodeStackOverflowError", "node stack overflow")),
            Self::ExpressionStackOverflow => Some((
                "expressionStackOverflowError",
                "evaluation nested too deeply: infinite recursion / options(expressions=)?",
            )),
            _ => None,
        }
    }
}

/// Control-flow propagation — the pure-Rust replacement for GNU's longjmp
/// context system.
///
/// `return`, `break`, and `next` are not errors: they are control flow
/// values that unwind exactly one construct (the closure body, the loop)
/// and must never be swallowed by error handling. Errors ride the same
/// channel because both unwind evaluation, which is what makes
/// `Result<ValueId, RSignal>` the single evaluation result type the plan
/// specifies — no panics, no catch_unwind.
/// Payload for `invokeRestart` unwinding to the owning `withRestarts` frame.
#[derive(Debug, Clone, PartialEq)]
pub struct RestartInvoke {
    pub id: u64,
    pub args: Vec<(ValueId, ValueId)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RSignal {
    /// `return(value)` unwinding to the target closure/eval frame
    /// (`ValueId::NO_TARGET` means the immediately enclosing closure, e.g.
    /// `UseMethod`).
    Return(ValueId, ValueId),
    /// `Tailcall(FUN, ...)` unwinding directly to its target closure frame
    /// (bypassing `.Internal(eval())` frames, unlike `return()`).
    Tailcall(ValueId, ValueId),
    /// `break` unwinding to the innermost loop.
    Break(ValueId),
    /// `next` unwinding to the innermost loop iteration.
    Next(ValueId),
    /// GNU's built-in abort restart jumps to the session boundary.
    /// It runs cleanup but must bypass error and condition handlers.
    Abort,
    /// `q()` / `quit()` clean session termination with an exit status code.
    /// Unwinds out of evaluation and bypasses error/condition handlers.
    Quit(i32),
    /// An evaluation error condition (boxed so `RSignal` and `EvalResult` stay
    /// 24 bytes instead of 40 bytes on every `eval()` return).
    Error(Box<EvalError>),
    /// `invokeRestart` unwinding to the owning withRestarts frame (boxed to
    /// keep `RSignal` and `EvalResult` compact at 24 bytes).
    RestartInvoke(Box<RestartInvoke>),
}

impl RSignal {
    #[inline]
    pub fn error(error: EvalError) -> Self {
        Self::Error(Box::new(error))
    }

    #[inline]
    pub fn restart_invoke(id: u64, args: Vec<(ValueId, ValueId)>) -> Self {
        Self::RestartInvoke(Box::new(RestartInvoke { id, args }))
    }
}

/// The single evaluation result type.
pub type EvalResult = Result<ValueId, RSignal>;

impl std::fmt::Display for EvalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnboundVariable(name) => write!(f, "object '{name}' not found"),
            Self::UnboundFunction(name) => write!(f, "could not find function \"{name}\""),
            Self::NotCallable => f.write_str("attempt to apply non-function"),
            Self::MissingArgument(name) | Self::GetMissingArgument(name) => {
                write!(f, "argument \"{name}\" is missing, with no default")
            }
            Self::RecursiveForcing => {
                f.write_str("promise already under evaluation: recursive default argument reference or earlier problems?")
            }
            Self::NodeStackOverflow => f.write_str("node stack overflow"),
            Self::ExpressionStackOverflow => f.write_str(
                "evaluation nested too deeply: infinite recursion / options(expressions=)?",
            ),
            Self::UnsupportedForm(form) => write!(f, "unsupported form: {form}"),
            Self::TypeError(message) => f.write_str(message),
            Self::Condition(message) => f.write_str(message),
            Self::ByteCondition(bytes) => f.write_str(&String::from_utf8_lossy(bytes)),
        }
    }
}

impl std::error::Error for EvalError {}

impl From<EvalError> for RSignal {
    fn from(error: EvalError) -> RSignal {
        RSignal::error(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::altrep::CompactSeq;
    use crate::object::AltrepProvider;
    use std::rc::Rc;

    #[test]
    fn lookup_errors_admit_the_source_symbol_before_copying() {
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        let label = "名".repeat(128);
        let sym = names.intern_symbol(&label);
        let env = env::new_environment(&mut heap, ValueId::EMPTY_ENV);
        let denied = Err(RSignal::error(EvalError::TypeError(
            "memory limit exceeded",
        )));
        heap.limits.memory_cap_bytes = Some(heap.payload_bytes() + label.len() - 1);
        assert_eq!(eval_symbol(&mut heap, &mut names, sym, env), denied);
        assert_eq!(
            resolve_call_head(&mut heap, &mut names, env, sym, ValueId::NO_CALL),
            denied
        );
        heap.limits.memory_cap_bytes = None;
        env::define(&mut heap, env, sym, ValueId::MISSING).unwrap();
        heap.limits.memory_cap_bytes = Some(heap.payload_bytes() + label.len() - 1);
        assert_eq!(eval_symbol(&mut heap, &mut names, sym, env), denied);
        assert!(!heap.limits.memory_cap_tripped);
        heap.limits.memory_cap_bytes = Some(heap.payload_bytes() + label.len());
        assert_eq!(
            eval_symbol(&mut heap, &mut names, sym, env),
            Err(RSignal::error(EvalError::MissingArgument(label)))
        );
    }

    #[test]
    fn expression_limit_respects_both_session_and_embedder() {
        let mut heap = Heap::new();
        let limit = heap.alloc(RObject::Integer(vec![40]));
        heap.eval.options.push(("expressions".into(), limit));
        for (host, expected) in [(0, 40), (1000, 40), (25, 25)] {
            heap.limits.max_eval_depth = host;
            assert_eq!(eval_depth_ceiling(&heap), expected);
        }
    }

    #[test]
    fn altrep_vectors_self_evaluate_like_dense_vectors() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let provider: Rc<dyn AltrepProvider> =
            Rc::new(CompactSeq::int_range(1, 3).expect("valid test sequence"));
        let id = heap.alloc(RObject::Altrep(provider));
        heap.eval.visible = false;

        assert_eq!(eval(&mut heap, &mut interner, id, ValueId::NIL), Ok(id));

        assert!(
            heap.eval.visible,
            "self-evaluating atoms are visible exactly as dense vectors"
        );
        assert!(
            matches!(heap.object(id), Some(RObject::Altrep(_))),
            "evaluation returns the representation object; it must not force expansion"
        );
    }
}
