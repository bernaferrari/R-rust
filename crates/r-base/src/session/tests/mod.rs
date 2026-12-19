use super::*;

mod bootstrap_and_dispatch;
mod core_regressions;
mod io_and_oracle_regressions;
mod models_and_finalizers;
mod printing_and_diagnostics;
mod projected_error_tests;
mod stats_native;

// Pinned Linux x86-64 GNU R rounds products before adding in LINPACK.
// The arm64 oracle contracts the same operations. Keep both exact
// fixtures in sync with r_stats's reference BLAS rounding policy.
const SEPARATE_BLAS: bool = cfg!(all(
    target_os = "linux",
    target_arch = "x86_64",
    target_env = "gnu"
));

/// Install the named closure as a weakref finalizer over a fresh dead
/// key, run one collection, and append the outcome exactly as the
/// loop/statement safepoints do. This is the Rust-level construction
/// surface used until reg.finalizer itself lands in the primitive table.
fn queue_dead_key_finalizer(
    session: &mut Session,
    finalizer_name: &str,
) -> (r_core::ValueId, r_core::ValueId) {
    let sym = session.interner.intern_symbol(finalizer_name);
    let finalizer = r_core::env::lookup(&session.heap, session.global_env, sym)
        .expect("finalizer binding")
        .1
        .value;
    let key = r_core::env::new_environment(&mut session.heap, session.global_env);
    let weakref = session.heap.alloc(r_core::object::RObject::WeakRef {
        key,
        value: r_core::ValueId::NIL,
        finalizer,
        on_exit: false,
    });
    let stack = r_core::roots::RootStack::new();
    let table = r_core::roots::RootTable::new();
    let outcome = r_core::gc::collect(
        &mut session.heap,
        &r_core::gc::RootSet {
            stack: &stack,
            table: &table,
            extra: &[],
        },
    );
    assert_eq!(outcome.pending_finalizers, vec![(weakref, finalizer)]);
    session
        .heap
        .arena
        .pending_finalizers
        .extend(outcome.pending_finalizers);
    (weakref, key)
}
