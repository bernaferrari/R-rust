#![forbid(unsafe_code)]
//! Evaluator-transparent primitive forms: the apply family and assignment,
//! ported from the registry's opaque implementations with the rooting
//! discipline the loop-safepoint collector requires.
//!
//! The control forms (`{`, `if`, `while`, `repeat`, `for`) proved the
//! pattern: when the evaluator itself drives a form's recursion, every
//! live temporary is reachable from the root authorities at each iteration
//! boundary, so collection can fire mid-extent instead of vetoing for the
//! whole dynamic extent. The forms here extend that treatment to the two
//! pieces of the idiomatic iteration chain:
//!
//! - `lapply(X, FUN, ...)` — the idiomatic iteration primitive. The opaque
//!   registry implementation accumulates results and exploded elements in
//!   Rust locals no tracer can see; this port preallocates the result list
//!   in the heap (GNU's own arrangement), extracts elements lazily per
//!   iteration exactly as GNU's lapply does, and roots the entire extent's
//!   state in one scoped frame.
//! - `<-` / `=` / `<<-` with simple-symbol targets — the assignment half of
//!   `x <- lapply(...)`, `x <- while(...)`. Replacement targets and quoted
//!   string targets keep the opaque registry implementation: they carry
//!   the desugar lattice's own temporaries and are rare in iterative code.
//!
//! Every line of user-visible behavior is ported byte-exactly from the
//! registry implementations these forms replace at dispatch time; the only
//! intentional differences are invisible to user code: element extraction
//! is lazy rather than explosively eager (GNU's arrangement, and strictly
//! less memory), and the result list materializes before iteration rather
//! than after it (never observable — the object cannot be referenced until
//! the form returns).

use crate::eval::{EvalError, EvalResult, RSignal, apply_closure_public, eval, force_if_promise};
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::RObject;

/// Defensive ceiling for chain walking — the same bound the evaluator's
/// own pairlist walks use.
const MAX_LIST_LENGTH: usize = 100_000;

// ---------------------------------------------------------------------------
// lapply
// ---------------------------------------------------------------------------

/// The element-extraction plan for one lapply input — GNU's lazy per-index
/// extraction arrangement exactly, replacing the registry port's eager
/// explosion. The plan is fixed upfront because input values are immutable
/// under copy-on-write: validating and measuring once, then extracting per
/// element, produces exactly the values the eager lattice produced while
/// keeping the not-yet-iterated tail out of memory entirely.
enum ElementPlan {
    /// NULL or dangling input iterates zero times exactly as the
    /// registry's `sequence_elements` arranges.
    Empty,
    /// A primitive input iterates its single NULL body element — the
    /// registry allocates one fresh Nil object for it.
    PrimitiveBody,
    /// Atomic vectors box each element as a length-one vector of the same
    /// type — allocated per iteration exactly as GNU extracts them.
    AtomicReal(ValueId),
    AtomicInteger(ValueId),
    AtomicLogical(ValueId),
    AtomicString(ValueId),
    AtomicComplex(ValueId),
    AtomicRaw(ValueId),
    /// List elements pass through unboxed — the existing ValueId at each
    /// index, exactly the registry's clone of the element vector.
    ListPass(ValueId),
    /// Pairlist chains iterate their node cars in order.
    Pairlist { cursor: ValueId, remaining: usize },
    /// Closure inputs iterate c(formals(x), list(body(x))) exactly as
    /// GNU's as.list coercion arranges — formals cars in order with the
    /// missing-default sentinel materializing as the empty-name symbol,
    /// then the body as the final element.
    ClosureFormals { cursor: ValueId, remaining: usize, body: ValueId },
}

impl ElementPlan {
    /// Validate the input and measure its iteration length — the exact
    /// type lattice of the registry's `apply_sequence_elements`, upfront
    /// error included: non-vector inputs fail before any application runs,
    /// byte-identically to the eager arrangement.
    fn analyze(heap: &Heap, x: ValueId) -> Result<(ElementPlan, usize), RSignal> {
        // GNU's as.list coercion for the apply family exactly — functions
        // iterate as c(formals(x), list(body(x))); primitives carry NULL
        // bodies so they iterate the single body element.
        if let Some(RObject::Closure { formals, body, .. }) = heap.object(x) {
            let (formals, body) = (*formals, *body);
            let mut count = 0usize;
            let mut cursor = formals;
            for _ in 0..MAX_LIST_LENGTH {
                match heap.object(cursor) {
                    Some(RObject::Pairlist { cdr, .. }) => {
                        count += 1;
                        if *cdr == ValueId::NIL {
                            break;
                        }
                        cursor = *cdr;
                    }
                    _ => break,
                }
            }
            // The body rides as the final element exactly as the eager
            // lattice's terminal push arranges.
            return Ok((
                ElementPlan::ClosureFormals { cursor: formals, remaining: count, body },
                count + 1,
            ));
        }
        if matches!(heap.object(x), Some(RObject::Primitive(_))) {
            return Ok((ElementPlan::PrimitiveBody, 1));
        }
        match heap.object(x) {
            Some(RObject::Real(values)) => Ok((ElementPlan::AtomicReal(x), values.len())),
            Some(RObject::Integer(values)) => Ok((ElementPlan::AtomicInteger(x), values.len())),
            Some(RObject::Logical(values)) => Ok((ElementPlan::AtomicLogical(x), values.len())),
            Some(RObject::String(values)) => Ok((ElementPlan::AtomicString(x), values.len())),
            Some(RObject::Complex(values)) => Ok((ElementPlan::AtomicComplex(x), values.len())),
            Some(RObject::Raw(values)) => Ok((ElementPlan::AtomicRaw(x), values.len())),
            Some(RObject::List(elements)) => Ok((ElementPlan::ListPass(x), elements.len())),
            Some(RObject::Pairlist { .. }) => {
                let mut count = 0usize;
                let mut cursor = x;
                for _ in 0..MAX_LIST_LENGTH {
                    match heap.object(cursor) {
                        Some(RObject::Pairlist { cdr, .. }) => {
                            count += 1;
                            if *cdr == ValueId::NIL {
                                break;
                            }
                            cursor = *cdr;
                        }
                        _ => break,
                    }
                }
                Ok((ElementPlan::Pairlist { cursor: x, remaining: count }, count))
            }
            // GNU's NULL arrangement exactly — a NULL sequence iterates
            // zero times rather than erroring.
            Some(RObject::Nil) | None => Ok((ElementPlan::Empty, 0)),
            _ => Err(EvalError::TypeError("for sequence must be a vector").into()),
        }
    }

    /// Extract the element at zero-based `index` — the exact value the
    /// eager lattice would have produced for that position. Walk-driven
    /// plans advance their cursor, so callers must extract in index order.
    fn extract(
        &mut self,
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        index: usize,
    ) -> ValueId {
        match self {
            ElementPlan::Empty => ValueId::NIL,
            ElementPlan::PrimitiveBody => heap.alloc(RObject::Nil),
            ElementPlan::AtomicReal(source) => {
                let scalar = match heap.object(*source) {
                    Some(RObject::Real(values)) => values.get(index).copied().unwrap_or(f64::NAN),
                    _ => f64::NAN,
                };
                heap.alloc(RObject::Real(vec![scalar]))
            }
            ElementPlan::AtomicInteger(source) => {
                let scalar = match heap.object(*source) {
                    Some(RObject::Integer(values)) => values.get(index).copied().unwrap_or(crate::object::NA_INTEGER),
                    _ => crate::object::NA_INTEGER,
                };
                heap.alloc(RObject::Integer(vec![scalar]))
            }
            ElementPlan::AtomicLogical(source) => {
                let scalar = match heap.object(*source) {
                    Some(RObject::Logical(values)) => values.get(index).copied().unwrap_or(crate::object::NA_INTEGER),
                    _ => crate::object::NA_INTEGER,
                };
                heap.alloc(RObject::Logical(vec![scalar]))
            }
            ElementPlan::AtomicString(source) => {
                let scalar = match heap.object(*source) {
                    Some(RObject::String(values)) => values.get(index).copied(),
                    _ => None,
                };
                match scalar {
                    Some(text) => heap.alloc(RObject::String(vec![text])),
                    None => heap.alloc(RObject::String(Vec::new())),
                }
            }
            ElementPlan::AtomicComplex(source) => {
                let fallback = crate::object::RComplex { r: 0.0, i: 0.0 };
                let scalar = match heap.object(*source) {
                    Some(RObject::Complex(values)) => values.get(index).copied().unwrap_or(fallback),
                    _ => fallback,
                };
                heap.alloc(RObject::Complex(vec![scalar]))
            }
            ElementPlan::AtomicRaw(source) => {
                let scalar = match heap.object(*source) {
                    Some(RObject::Raw(values)) => values.get(index).copied().unwrap_or(0),
                    _ => 0,
                };
                heap.alloc(RObject::Raw(vec![scalar]))
            }
            ElementPlan::ListPass(source) => match heap.object(*source) {
                Some(RObject::List(elements)) => elements.get(index).copied().unwrap_or(ValueId::NIL),
                _ => ValueId::NIL,
            },
            ElementPlan::Pairlist { cursor, remaining } => {
                if *remaining == 0 {
                    return ValueId::NIL;
                }
                let (car, next) = match heap.object(*cursor) {
                    Some(RObject::Pairlist { car, cdr, .. }) => (*car, *cdr),
                    _ => (ValueId::NIL, ValueId::NIL),
                };
                *cursor = next;
                *remaining -= 1;
                car
            }
            ElementPlan::ClosureFormals { cursor, remaining, body } => {
                if *remaining == 0 {
                    // Formals exhausted — the final element is the body
                    // exactly as the eager lattice's terminal push arranges.
                    return *body;
                }
                let (car, next) = match heap.object(*cursor) {
                    Some(RObject::Pairlist { car, cdr, .. }) => (*car, *cdr),
                    _ => (ValueId::NIL, ValueId::NIL),
                };
                *cursor = next;
                *remaining -= 1;
                // GNU's c(formals(x)) materialization exactly — the
                // missing-default sentinel reads as the empty-name symbol
                // once it leaves the pairlist lattice exactly as
                // as.list.function arranges.
                if car == ValueId::MISSING {
                    let empty_name = interner.intern_symbol("");
                    heap.alloc(RObject::Symbol { name: empty_name, value: ValueId::NIL, internal: ValueId::NIL })
                } else {
                    car
                }
            }
        }
    }
}

/// GNU's iteration-names lattice exactly as the registry arranges it:
/// pairlist inputs contribute their tags (empty strings for untagged
/// cells), vector inputs contribute their names attribute, and character
/// inputs contribute their own values only when the use_char_values rule
/// applies — which lapply's never does (that arrangement is sapply's).
fn iteration_names_impl(heap: &Heap, interner: &SymbolInterner, x: ValueId, use_char_values: bool) -> Vec<String> {
    if matches!(heap.object(x), Some(RObject::Pairlist { .. })) {
        let mut out = Vec::new();
        let mut cursor = x;
        for _ in 0..MAX_LIST_LENGTH {
            let (cdr, tag) = match heap.object(cursor) {
                Some(RObject::Pairlist { cdr, tag, .. }) => (*cdr, *tag),
                _ => break,
            };
            match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => {
                    out.push(interner.symbol_name(*name).to_string());
                }
                _ => out.push(String::new()),
            }
            if cdr == ValueId::NIL {
                break;
            }
            cursor = cdr;
        }
        return out;
    }
    match crate::attrib::get_attrib(heap, interner, x, "names") {
        Some(n) => crate::attrib::string_vec(heap, interner, n),
        None => match heap.object(x) {
            Some(RObject::String(vals)) if use_char_values => {
                vals.iter().map(|v| interner.string_text(*v).to_string()).collect()
            }
            _ => Vec::new(),
        },
    }
}

/// Apply one element to a non-closure FUN exactly as the registry's
/// `apply_fun_to_extra` arranges: the element rides as a pre-forced
/// promise, extras follow promise-wrapped behind it with their tags
/// preserved, and primitive functions dispatch through the central
/// dispatcher. The primitive application is itself an opaque extent —
/// arbitrary registry temporaries — so it enters the guard exactly as the
/// evaluator's own primitive dispatch does; the enclosing lapply extent
/// stays transparent either way.
fn apply_fun_to_extra(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    fun: ValueId,
    arg: ValueId,
    extras: &[(ValueId, ValueId)],
    caller_env: ValueId,
) -> EvalResult {
    let forced = heap.alloc(RObject::Promise {
        expr: arg,
        env: caller_env,
        value: arg,
    });
    let arg_node = heap.alloc(RObject::Pairlist {
        car: forced,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    for (value, tag) in extras {
        // Lazy extras arrive as unforced promises and ride into the call
        // untouched exactly as GNU's ... forwarding; plain values get the
        // pre-forced wrapper.
        let forced_extra = if matches!(heap.object(*value), Some(RObject::Promise { .. })) {
            *value
        } else {
            heap.alloc(RObject::Promise {
                expr: *value,
                env: caller_env,
                value: *value,
            })
        };
        let node = heap.alloc(RObject::Pairlist {
            car: forced_extra,
            cdr: ValueId::NIL,
            tag: *tag,
        });
        // append at the end of the chain
        let mut cursor = arg_node;
        for _ in 0..MAX_LIST_LENGTH {
            let next = match heap.object(cursor) {
                Some(RObject::Pairlist { cdr, .. }) => *cdr,
                _ => break,
            };
            if next == ValueId::NIL {
                break;
            }
            cursor = next;
        }
        if let Some(RObject::Pairlist { cdr, .. }) = heap.object_mut(cursor) {
            *cdr = node;
        }
    }
    match heap.object(fun).cloned() {
        Some(RObject::Closure { formals, body, env }) => {
            let applied = apply_closure_public(
                heap, interner, formals, body, env, arg_node, caller_env,
            )?;
            force_if_promise(heap, interner, applied)
        }
        Some(RObject::Primitive(builtin)) => {
            let opaque = heap.enter_opaque_primitive();
            let dispatched = match heap.primitive_dispatcher {
                Some(dispatch) => dispatch(heap, interner, builtin, arg_node, caller_env),
                None => Err(RSignal::Error(EvalError::TypeError(
                    "primitive dispatcher not installed",
                ))),
            };
            drop(opaque);
            dispatched
        }
        _ => Err(EvalError::NotCallable.into()),
    }
}

/// `lapply(X, FUN, ...)` — the evaluator-transparent port of the registry's
/// apply-family driver, byte-exact in every user-visible arrangement and
/// transparent to the loop-safepoint collector throughout its extent.
///
/// The rooting discipline, mirrored from the control forms' proven
/// pattern: one scoped frame covers the whole extent holding the operand
/// pairlist, the caller environment, the evaluated input and function, the
/// evaluated extras, and the preallocated result list. Collection can only
/// fire inside evaluated user code — the per-element applications, promise
/// forcings, and argument evaluations — and at each of those points every
/// live temporary of this frame is reachable:
///
/// - accumulated results sit in the heap-allocated result list the moment
///   each application returns (GNU's own arrangement — the result vector
///   exists before iteration begins and fills slot by slot), rooted once
///   through the frame;
/// - the not-yet-iterated input is the input object itself, rooted once —
///   extraction is lazy per element exactly as GNU's lapply, so no
///   exploded element vector ever exists;
/// - the per-element promise/pairlist application state is consumed by
///   closure application, which roots its own inputs before any user code
///   can run — and no evaluation happens between its construction and the
///   application entry, so no safepoint can observe it unrooted;
/// - each application result is stored into the rooted list before the
///   iteration-boundary safepoint runs, so the boundary itself carries no
///   unrooted payload.
pub fn lapply_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    call_expr: ValueId,
) -> EvalResult {
    let frame = heap.eval_roots.frame();
    frame.protect(args);
    frame.protect(caller_env);
    frame.protect(call_expr);
    // The mathlib warning attribution contract exactly as the opaque
    // dispatch arranged it: while lapply's extent runs, primitive_call is
    // the user's own lapply invocation — per-element primitive applications
    // (lapply(x, sqrt)) attribute through it byte-identically. Replace and
    // restore across the form exactly as the dispatch lattice does.
    let saved_call = heap.primitive_call;
    heap.primitive_call = call_expr;
    let result = lapply_extent(heap, interner, args, caller_env, &frame);
    heap.primitive_call = saved_call;
    result
}

/// The lapply extent proper — outlined from the attribution wrapper so the
/// restore discipline reads exactly as the dispatch lattice's own.
fn lapply_extent(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    frame: &crate::roots::RootFrame,
) -> EvalResult {
    // The rooted argument evaluation exactly as the transparency contract
    // requires: while the function operand's expression evaluates — user
    // code that can itself loop and collect — the input operand already
    // sits in the accumulator, so each operand enters the frame the moment
    // it is produced rather than after the pair completes.
    let operands = crate::prim::eval_args_rooted(heap, interner, args, caller_env, 2, frame)?;
    let x = operands[0];
    let fun = operands[1];
    frame.protect(x);
    frame.protect(fun);
    // GNU's variadic forwarding exactly — the trailing operands ride every
    // application behind the element exactly as lapply's ... arranges,
    // their tags carrying the named matching lattice. lapply consumes no
    // trailing formals of its own: the simplify/USE.NAMES tag lattice is
    // sapply's alone, so every trailing operand evaluates and forwards.
    let mut extra_nodes: Vec<(ValueId, ValueId)> = Vec::new();
    {
        let mut cursor = args;
        let mut position = 0usize;
        for _ in 0..MAX_LIST_LENGTH {
            if cursor == ValueId::NIL {
                break;
            }
            let (car, tag, next) = match heap.object(cursor) {
                Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
                _ => break,
            };
            position += 1;
            if position > 2 {
                let evaluated = eval(heap, interner, car, caller_env)?;
                let evaluated = force_if_promise(heap, interner, evaluated)?;
                frame.protect(evaluated);
                extra_nodes.push((evaluated, tag));
            }
            cursor = next;
        }
    }
    // Validate and measure the input upfront — the type error fires before
    // any application exactly as the eager lattice arranged — then extract
    // lazily per element.
    let (mut plan, count) = ElementPlan::analyze(heap, x)?;
    // Primitives and closures both apply through the shared value passing
    // machinery exactly as GNU's lapplyFUN dispatches.
    let closure_parts = match heap.object(fun) {
        Some(RObject::Closure { formals, body, env }) => Some((*formals, *body, *env)),
        _ => None,
    };
    if let Some((formals, body, closure_env)) = closure_parts {
        frame.protect(formals);
        frame.protect(body);
        frame.protect(closure_env);
    }
    // GNU's arrangement exactly: the result list exists before iteration
    // and fills slot by slot, so accumulated results are heap-reachable
    // through the rooted head from the moment each application returns.
    let results_list = heap.alloc(RObject::List(vec![ValueId::NIL; count]));
    frame.protect(results_list);
    for index in 0..count {
        let element = plan.extract(heap, interner, index);
        let applied = if let Some((formals, body, closure_env)) = closure_parts {
            let forced = heap.alloc(RObject::Promise {
                expr: element,
                env: caller_env,
                value: element,
            });
            let mut tail = ValueId::NIL;
            for (extra, etag) in extra_nodes.iter().rev() {
                tail = heap.alloc(RObject::Pairlist {
                    car: *extra,
                    cdr: tail,
                    tag: *etag,
                });
            }
            let arg_node = heap.alloc(RObject::Pairlist {
                car: forced,
                cdr: tail,
                tag: ValueId::NIL,
            });
            let applied = apply_closure_public(
                heap, interner, formals, body, closure_env, arg_node, caller_env,
            )?;
            force_if_promise(heap, interner, applied)?
        } else {
            apply_fun_to_extra(heap, interner, fun, element, &extra_nodes, caller_env)?
        };
        // The store lands before the safepoint exactly as the rooting
        // contract requires: after this write the result is heap-reachable
        // through the rooted list, so the iteration boundary carries no
        // unrooted payload — the outcome argument protects nothing the list
        // does not already hold, mirroring the loop forms' discipline.
        if let Some(RObject::List(items)) = heap.object_mut(results_list)
            && index < items.len() {
                items[index] = applied;
            }
        crate::eval::maybe_collect_at_iteration_boundary(heap, &Ok(applied));
    }
    // Iteration names ride the output exactly as GNU's apply family —
    // pairlist inputs contribute their tags, vector inputs their names
    // attribute; lapply never names by character values.
    let iter_names = iteration_names_impl(heap, interner, x, false);
    let result = if !iter_names.is_empty() {
        let interned: Vec<_> = iter_names.iter().map(|n| interner.intern_string(n)).collect();
        let names_obj = heap.alloc(RObject::String(interned));
        crate::prim::copy_with_attrib(heap, interner, results_list, "names", names_obj)
            .map_err(RSignal::from)?
    } else {
        results_list
    };
    // The central visibility discipline exactly as the registry arranged:
    // lapply answers visibly regardless of what the final application left
    // in the flag.
    heap.visible = true;
    Ok(result)
}

// ---------------------------------------------------------------------------
// assignment
// ---------------------------------------------------------------------------

/// Whether the transparent assignment port applies to this call: exactly
/// simple-symbol targets. Replacement targets (`x[i] <- v`, `x$name <- v`
/// desugars) carry the registry's assign_replacement lattice temporaries
/// and quoted-string targets are vanishingly rare in iterative code — both
/// keep the conservative opaque dispatch, correct but vetoed.
pub fn transparent_assign_target(heap: &Heap, args: ValueId) -> bool {
    match heap.object(args) {
        Some(RObject::Pairlist { car, .. }) => {
            matches!(heap.object(*car), Some(RObject::Symbol { .. }))
        }
        _ => false,
    }
}

/// `<-` / `=` / `<<-` with a simple-symbol target — the evaluator-transparent
/// port of the registry's `assign_form` simple-target lattice, byte-exact in
/// every user-visible arrangement.
///
/// The rooting analysis is the small end of the family: across the RHS
/// evaluation — the only window user code can reach safepoints in — the
/// frame's live temporaries are the operand pairlist (protected here), the
/// caller environment (protected here), and the target symbol (a SymId —
/// no heap object at all). Once the RHS returns, the value rides a scoped
/// protect through the forcing and binding lattice: active-binding writes
/// wrap it into the application promise the closure machinery roots, and
/// no evaluation happens anywhere else before the define.
pub fn assign_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    super_assign: bool,
) -> EvalResult {
    let frame = heap.eval_roots.frame();
    frame.protect(args);
    frame.protect(caller_env);
    let parts = crate::prim::raw_args(heap, args);
    if parts.len() != 2 {
        return Err(EvalError::UnsupportedForm("assignment arity").into());
    }
    let sym = match heap.object(parts[0]) {
        Some(RObject::Symbol { name, .. }) => *name,
        // The interception guard admits only symbol targets, so this arm
        // is unreachable in practice; the error text mirrors the registry
        // lattice exactly either way.
        _ => {
            return Err(EvalError::TypeError("assignment target must be a symbol").into());
        }
    };
    let value = eval(heap, interner, parts[1], caller_env)?;
    frame.protect(value);
    let value = force_if_promise(heap, interner, value)?;
    frame.protect(value);
    // Active-binding write interception — GNU fires the binding's closure
    // with the assigned value instead of replacing the binding, in both
    // the frame-local and chain-walking forms. Binding locks fire first.
    {
        let found = if super_assign {
            crate::env::lookup(heap, caller_env, sym)
        } else {
            crate::env::lookup_in_frame(heap, caller_env, sym)
                .map(|b| (caller_env, b))
        };
        if let Some((_, binding)) = found {
            if binding.locked {
                return Err(EvalError::Condition(format!(
                    "cannot change value of locked binding for '{}'",
                    interner.symbol_name(sym)
                )).into());
            }
            if binding.active {
                invoke_active_write(heap, interner, binding.value, value, caller_env)?;
                heap.visible = false;
                return Ok(value);
            }
        }
    }
    if super_assign {
        // GNU's <<- discipline exactly as eval.c's applydefine: the search
        // walks the ENCLOSING environments — the current activation frame
        // never eligible, so a shadowing parameter or local binding is
        // never the rewrite target — and a fruitless search falls back to
        // defining in the global environment rather than the frame.
        let search_start = crate::env::enclosure_of(heap, caller_env).unwrap_or(caller_env);
        match crate::env::assign(heap, search_start, sym, value) {
            Ok(crate::env::AssignOutcome::Assigned)
            | Ok(crate::env::AssignOutcome::ReplacedActiveBinding) => {}
            Ok(crate::env::AssignOutcome::NoExistingBinding) => {
                // GNU's fallback exactly — the binding defining in the
                // global environment exactly as the arrangement arranges,
                // the .GlobalEnv indirection resolving exactly as the
                // session bootstrap arranges.
                let global = {
                    let marker = interner.intern_symbol(".GlobalEnv");
                    match crate::env::lookup(heap, caller_env, marker) {
                        Some((_, binding)) => binding.value,
                        None => {
                            // The chain terminal exactly — the deepest
                            // environment before the empty sentinel.
                            let mut cursor = caller_env;
                            for _ in 0..1000 {
                                match crate::env::enclosure_of(heap, cursor) {
                                    Some(next) if next != cursor && !next.is_sentinel() => cursor = next,
                                    _ => break,
                                }
                            }
                            cursor
                        }
                    }
                };
                crate::env::define(heap, global, sym, value)
                    .map_err(|_| RSignal::Error(EvalError::UnsupportedForm("superassign define")))?;
            }
            Err(_) => {
                return Err(EvalError::TypeError("cannot change value of locked binding").into());
            }
        }
    } else {
        crate::env::define(heap, caller_env, sym, value)
            .map_err(|_| RSignal::Error(EvalError::UnsupportedForm("assign define")))?;
    }
    // GNU's invisibility exactly as the registry's central discipline
    // arranged: assignment answers its value invisibly on every path.
    heap.visible = false;
    Ok(value)
}

/// Fire an active binding's write closure with the assigned value exactly
/// as the registry's `invoke_active_write` arranges: the value rides as a
/// pre-forced promise the application machinery itself roots.
fn invoke_active_write(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    fun: ValueId,
    value: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let forced = heap.alloc(RObject::Promise { expr: value, env: caller_env, value });
    let arg_node = heap.alloc(RObject::Pairlist { car: forced, cdr: ValueId::NIL, tag: ValueId::NIL });
    match heap.object(fun).cloned() {
        Some(RObject::Closure { formals, body, env }) => {
            apply_closure_public(heap, interner, formals, body, env, arg_node, caller_env)
        }
        _ => Err(EvalError::NotCallable.into()),
    }
}
