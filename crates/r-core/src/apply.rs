#![forbid(unsafe_code)]
//! Evaluator-transparent primitive forms: the apply family and assignment,
//! ported from the registry's opaque implementations with the rooting
//! discipline the loop-safepoint collector requires.
//!
//! The control forms (`{`, `if`, `while`, `repeat`, `for`) proved the
//! pattern: when the evaluator itself drives a form's recursion, every
//! live temporary is reachable from the root authorities at each iteration
//! boundary, so collection can fire mid-extent instead of vetoing for the
//! whole dynamic extent. The forms here extend that treatment to:
//!
//! - `lapply(X, FUN, ...)` — preallocates the result list
//!   in the heap (GNU's own arrangement), extracts elements lazily per
//!   iteration exactly as GNU's lapply does, and roots the entire extent's
//!   state in one scoped frame.
//! - `<-` / `=` / `<<-` with simple-symbol targets — the assignment half of
//!   `x <- lapply(...)`, `x <- while(...)`. Replacement targets and quoted
//!   string targets keep the opaque registry implementation: they carry
//!   the desugar path's own temporaries and are rare in iterative code.
//! - `tryCatch` / `withCallingHandlers` / `withRestarts` and
//!   `eval` / `substitute` — evaluator-recursive bodies rather than
//!   primitive-driven iteration. Their registrations, restart objects,
//!   conditions, evaluated operands, and data-mask frames ride the heap's
//!   intrinsic roots plus scoped frames while the body evaluates outside
//!   the opaque activation.
//!
//! Every line of user-visible behavior is ported byte-exactly from the
//! registry implementations these forms replace at dispatch time; the only
//! intentional differences are invisible to user code: element extraction
//! is lazy rather than explosively eager (GNU's arrangement, and strictly
//! less memory), and the result list materializes before iteration rather
//! than after it (never observable — the object cannot be referenced until
//! the form returns).

mod assign;
mod conditions;
mod eval;
mod handlers;
mod lapply;
mod substitute;

pub use assign::{assign_form, invoke_active_write, transparent_assign_target};
pub use conditions::{
    condition_call, has_condition_handlers, make_condition, make_condition_bytes,
    set_error_message_bytes, signal_condition,
};
pub use eval::{eval_environment, eval_form, local_form};
pub use handlers::{
    build_restart_object, trycatch_form, with_calling_handlers_form, with_restarts_form,
};
pub use lapply::{ApplyElements, ApplyLoop, lapply_form, resolve_apply_function};
pub use substitute::{substitute_form, substitute_in_tree};

pub(crate) use conditions::signal_eval_error;

use handlers::{condition_frame_call, promise_args};
