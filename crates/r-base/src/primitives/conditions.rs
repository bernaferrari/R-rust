//! Condition signaling, warning/message/stop builtins, restarts, and `stopifnot`.

#[cfg(test)]
mod attribution_tests;
mod handlers;
mod restarts;
mod stop_message;
mod stopifnot;
mod warnings;

pub use r_core::apply::build_restart_object;

pub(super) use handlers::{add_calling_handlers, global_handlers};
pub use handlers::{
    fire_calling_handlers, fire_calling_handlers_classes, fire_calling_handlers_classes_nl,
    fire_calling_handlers_nl, with_calling_handlers_primitive,
};

pub(super) use restarts::abort_restart;
pub use restarts::{
    apply_closure_value, find_restart_primitive, invoke_restart_primitive, promise_args,
    restart_field_string, with_restarts_primitive,
};

pub(super) use stop_message::{condition_message_builtin, message_builtin, stop_builtin};

pub use stopifnot::stopifnot_primitive;

pub use warnings::{
    signal_deprecated_warning, signal_warning, signal_warning_conditional_newline,
    signal_warning_with_call,
};
pub(super) use warnings::{
    signal_warning_without_call, suppress_warnings_builtin, warning_builtin, warning_deparse1s,
};
