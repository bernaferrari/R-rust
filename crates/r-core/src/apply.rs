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

use crate::eval::{EvalError, EvalResult, RSignal, apply_closure_public, eval, force_if_promise};
mod conditions;
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::RObject;
pub(crate) use conditions::signal_eval_error;
pub use conditions::{
    condition_call, has_condition_handlers, make_condition, make_condition_bytes,
    set_error_message_bytes, signal_condition,
};
use conditions::{invoke_handler, register_handlers};

// ---------------------------------------------------------------------------
// lapply
// ---------------------------------------------------------------------------

/// The element-extraction plan for one lapply input — GNU's lazy per-index
/// extraction arrangement exactly, replacing the registry port's eager
/// explosion. The plan is fixed upfront because input values are immutable
/// under copy-on-write: validating and measuring once, then extracting per
/// element, produces exactly the values the eager path produced while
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
    Pairlist {
        cursor: ValueId,
        remaining: usize,
    },
    /// Closure inputs iterate c(formals(x), list(body(x))) exactly as
    /// GNU's as.list coercion arranges — formals cars in order with the
    /// missing-default sentinel materializing as the empty-name symbol,
    /// then the body as the final element.
    ClosureFormals {
        cursor: ValueId,
        remaining: usize,
        body: ValueId,
    },
}

impl ElementPlan {
    /// Validate the input and measure its iteration length — the exact
    /// type rules of the registry's `apply_sequence_elements`, upfront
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
            let mut cycle = crate::prim::CycleGuard::new(cursor);
            while let Some(RObject::Pairlist { cdr, .. }) = heap.object(cursor) {
                count += 1;
                if *cdr == ValueId::NIL {
                    break;
                }
                cursor = *cdr;
                if let Some(unique_len) = cycle.advance(cursor, |id| match heap.object(id) {
                    Some(RObject::Pairlist { cdr, .. }) => Some(*cdr),
                    _ => None,
                }) {
                    count = unique_len;
                    break;
                }
            }
            // The body rides as the final element exactly as the eager
            // path's terminal push arranges.
            return Ok((
                ElementPlan::ClosureFormals {
                    cursor: formals,
                    remaining: count,
                    body,
                },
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
            Some(RObject::List(elements) | RObject::Expression(elements)) => {
                Ok((ElementPlan::ListPass(x), elements.len()))
            }
            Some(RObject::Pairlist { .. } | RObject::Language { .. }) => {
                let mut count = 0usize;
                let mut cursor = x;
                let mut cycle = crate::prim::CycleGuard::new(cursor);
                while let Some(RObject::Pairlist { cdr, .. } | RObject::Language { cdr, .. }) =
                    heap.object(cursor)
                {
                    count += 1;
                    if *cdr == ValueId::NIL {
                        break;
                    }
                    cursor = *cdr;
                    if let Some(unique_len) = cycle.advance(cursor, |id| match heap.object(id) {
                        Some(RObject::Pairlist { cdr, .. } | RObject::Language { cdr, .. }) => {
                            Some(*cdr)
                        }
                        _ => None,
                    }) {
                        count = unique_len;
                        break;
                    }
                }
                Ok((
                    ElementPlan::Pairlist {
                        cursor: x,
                        remaining: count,
                    },
                    count,
                ))
            }
            // GNU's NULL arrangement exactly — a NULL sequence iterates
            // zero times rather than erroring.
            Some(RObject::Nil) | None => Ok((ElementPlan::Empty, 0)),
            _ => Err(EvalError::TypeError("for sequence must be a vector").into()),
        }
    }

    /// Extract the element at zero-based `index` — the exact value the
    /// eager path would have produced for that position. Walk-driven
    /// plans advance their cursor, so callers must extract in index order.
    fn extract(&mut self, heap: &mut Heap, interner: &mut SymbolInterner, index: usize) -> ValueId {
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
                    Some(RObject::Integer(values)) => values
                        .get(index)
                        .copied()
                        .unwrap_or(crate::object::NA_INTEGER),
                    _ => crate::object::NA_INTEGER,
                };
                heap.alloc(RObject::Integer(vec![scalar]))
            }
            ElementPlan::AtomicLogical(source) => {
                let scalar = match heap.object(*source) {
                    Some(RObject::Logical(values)) => values
                        .get(index)
                        .copied()
                        .unwrap_or(crate::object::NA_INTEGER),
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
                    Some(RObject::Complex(values)) => {
                        values.get(index).copied().unwrap_or(fallback)
                    }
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
                Some(RObject::List(elements) | RObject::Expression(elements)) => {
                    elements.get(index).copied().unwrap_or(ValueId::NIL)
                }
                _ => ValueId::NIL,
            },
            ElementPlan::Pairlist { cursor, remaining } => {
                if *remaining == 0 {
                    return ValueId::NIL;
                }
                let (car, next) = match heap.object(*cursor) {
                    Some(
                        RObject::Pairlist { car, cdr, .. } | RObject::Language { car, cdr, .. },
                    ) => (*car, *cdr),
                    _ => (ValueId::NIL, ValueId::NIL),
                };
                *cursor = next;
                *remaining -= 1;
                car
            }
            ElementPlan::ClosureFormals {
                cursor,
                remaining,
                body,
            } => {
                if *remaining == 0 {
                    // Formals exhausted — the final element is the body
                    // exactly as the eager path's terminal push arranges.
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
                // once it leaves the pairlist representation exactly as
                // as.list.function arranges.
                if car == ValueId::MISSING {
                    let empty_name = interner.intern_symbol("");
                    heap.alloc(RObject::Symbol {
                        name: empty_name,
                        value: ValueId::NIL,
                        internal: ValueId::NIL,
                    })
                } else {
                    car
                }
            }
        }
    }
}

/// GNU's iteration-names rules exactly as the registry arranges it:
/// pairlist inputs contribute their tags (empty strings for untagged
/// cells), vector inputs contribute their names attribute, and character
/// inputs contribute their own values only when the use_char_values rule
/// applies — which lapply's never does (that arrangement is sapply's).
fn iteration_names_impl(
    heap: &Heap,
    interner: &SymbolInterner,
    x: ValueId,
    use_char_values: bool,
) -> Vec<String> {
    if matches!(
        heap.object(x),
        Some(RObject::Pairlist { .. } | RObject::Language { .. })
    ) {
        let mut out = Vec::new();
        let mut cursor = x;
        let mut cycle = crate::prim::CycleGuard::new(cursor);
        while let Some(RObject::Pairlist { cdr, tag, .. } | RObject::Language { cdr, tag, .. }) =
            heap.object(cursor)
        {
            match heap.object(*tag) {
                Some(RObject::Symbol { name, .. }) => {
                    out.push(interner.symbol_name(*name).to_string());
                }
                _ => out.push(String::new()),
            }
            if *cdr == ValueId::NIL {
                break;
            }
            cursor = *cdr;
            if let Some(unique_len) = cycle.advance(cursor, |id| match heap.object(id) {
                Some(RObject::Pairlist { cdr, .. } | RObject::Language { cdr, .. }) => Some(*cdr),
                _ => None,
            }) {
                out.truncate(unique_len);
                break;
            }
        }
        if out.iter().all(String::is_empty) {
            out.clear();
        }
        return out;
    }
    match crate::attrib::get_attrib(heap, interner, x, "names") {
        Some(n) => crate::attrib::string_vec(heap, interner, n),
        None => match heap.object(x) {
            Some(RObject::String(vals)) if use_char_values => vals
                .iter()
                .map(|v| interner.string_text(*v).to_string())
                .collect(),
            _ => Vec::new(),
        },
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
    let frame = heap.eval.eval_roots.frame();
    frame.protect(args);
    frame.protect(caller_env);
    frame.protect(call_expr);
    lapply_extent(heap, interner, args, caller_env, &frame)
}

/// Keep the local environment, expressions and suspended exit handlers
/// reachable so loops in the body can use the evaluator's GC safepoints.
pub fn local_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's base closure `local(envir = new.env(), ...)` in
    // special-form shape: the body expressions evaluate inside
    // the target environment — a fresh child of the calling
    // frame by default, the supplied envir otherwise — and the
    // last value answers with the inner visibility exactly as
    // eval does.
    let roots = heap.eval.eval_roots.frame();
    roots.protect_all(&[args, caller_env]);
    let mut target: Option<ValueId> = None;
    let mut body_exprs: Vec<ValueId> = Vec::new();
    let mut entries: Vec<(ValueId, bool)> = Vec::new();
    let mut cursor = args;
    let mut cycle = crate::prim::CycleGuard::new(cursor);
    while let Some(RObject::Pairlist { car, tag, cdr }) = heap.object(cursor) {
        let tag_is_envir = if *tag == ValueId::NIL {
            false
        } else {
            matches!(heap.object(*tag), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "envir")
        };
        entries.push((*car, tag_is_envir));
        if *cdr == ValueId::NIL {
            break;
        }
        cursor = *cdr;
        if let Some(unique_len) = cycle.advance(cursor, |id| match heap.object(id) {
            Some(RObject::Pairlist { cdr, .. }) => Some(*cdr),
            _ => None,
        }) {
            entries.truncate(unique_len);
            break;
        }
    }
    for (car, tag_is_envir) in entries {
        if tag_is_envir {
            let value = crate::eval::eval(heap, interner, car, caller_env)?;
            match heap.object(value) {
                Some(RObject::Environment { .. }) => {
                    roots.protect(value);
                    target = Some(value);
                }
                _ => {
                    return Err(EvalError::TypeError("'envir' must be an environment").into());
                }
            }
        } else {
            body_exprs.push(car);
        }
    }
    let target_env = match target {
        Some(env) => env,
        None => crate::env::new_environment(heap, caller_env),
    };
    // The evaluation has its own cleanup extent even if the caller's
    // environment is passed explicitly.
    roots.protect(target_env);
    for &expr in &body_exprs {
        roots.protect(expr);
    }
    let outer_handlers = heap.eval.exit_handlers.remove(&target_env);
    if let Some(handlers) = &outer_handlers {
        for &handler in handlers {
            roots.protect(handler);
        }
    }
    let result = body_exprs.into_iter().try_fold(ValueId::NIL, |_, expr| {
        crate::eval::eval(heap, interner, expr, target_env)
    });
    let result = crate::eval::finish_closure_activation(heap, interner, target_env, result);
    if let Some(handlers) = outer_handlers {
        heap.eval.exit_handlers.insert(target_env, handlers);
    }
    result
}

/// Resolve the callback in the calling environment, as match.fun does.
pub fn resolve_apply_function(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    match heap.object(value) {
        Some(RObject::Closure { .. } | RObject::Primitive(_)) => Ok(value),
        Some(RObject::String(names)) if names.len() == 1 => {
            let name = interner.string_text(names[0]).to_owned();
            let sym = interner.intern_symbol(&name);
            crate::eval::lookup_callable(heap, interner, caller_env, sym)?.ok_or_else(|| {
                EvalError::Condition(format!("object '{name}' of mode 'function' was not found"))
                    .into()
            })
        }
        _ => Err(EvalError::TypeError("argument not interpretable as function").into()),
    }
}

/// After as.list(), a classed list may still provide its own [[ method.
/// Iterate over the storage length, evaluating X[[i]] before each callback
/// so side effects and failures have the same order as in GNU apply.c.
pub struct ApplyElements {
    plan: ElementPlan,
    subscript: Option<(ValueId, ValueId, crate::intern::SymId)>,
}

impl ApplyElements {
    /// The caller keeps `roots` alive throughout iteration.
    pub fn prepare(
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        x: ValueId,
        roots: &crate::roots::RootFrame,
    ) -> Result<(Self, usize), RSignal> {
        let (plan, count) = ElementPlan::analyze(heap, x)?;
        roots.protect(x);
        let subscript = if crate::attrib::get_attrib(heap, interner, x, "class").is_some() {
            Some(Self::subscript_frame(heap, interner, x, roots)?)
        } else {
            None
        };
        Ok((Self { plan, subscript }, count))
    }

    fn subscript_frame(
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        x: ValueId,
        roots: &crate::roots::RootFrame,
    ) -> Result<(ValueId, ValueId, crate::intern::SymId), RSignal> {
        let base = heap
            .packages
            .base_namespace_id
            .or(heap.packages.base_env_id)
            .ok_or_else(|| EvalError::UnboundFunction("[[".into()))?;
        let env = roots.protect(crate::env::new_environment(heap, base));
        let name = interner.intern_symbol("X");
        let index = interner.intern_symbol("i");
        crate::env::define(heap, env, name, x)
            .map_err(|_| EvalError::UnboundVariable("X".into()))?;
        let call = roots.protect(Self::subscript_expr(heap, interner, name, index));
        Ok((call, env, index))
    }

    fn subscript_expr(
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        name: crate::intern::SymId,
        index: crate::intern::SymId,
    ) -> ValueId {
        let mut args = ValueId::NIL;
        for sym in [index, name] {
            let car = heap.install_symbol_object(sym, ValueId::NIL, ValueId::NIL);
            args = heap.alloc(RObject::Pairlist {
                car,
                cdr: args,
                tag: ValueId::NIL,
            });
        }
        let head =
            heap.install_symbol_object(interner.intern_symbol("[["), ValueId::NIL, ValueId::NIL);
        heap.alloc(RObject::Language {
            car: head,
            cdr: args,
            tag: ValueId::NIL,
        })
    }

    // A callback can retain i or replace its binding, so always bind a
    // fresh scalar. The loop counter itself stays outside the R frame.
    fn bind_index(
        heap: &mut Heap,
        env: ValueId,
        sym: crate::intern::SymId,
        index: usize,
    ) -> Result<(), RSignal> {
        let i = match i32::try_from(index + 1) {
            Ok(i) => heap.alloc(RObject::Integer(vec![i])),
            Err(_) => heap.alloc(RObject::Real(vec![(index + 1) as f64])),
        };
        crate::env::define(heap, env, sym, i)
            .map_err(|_| EvalError::UnboundVariable("i".into()))?;
        Ok(())
    }

    pub fn extract(
        &mut self,
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        index: usize,
    ) -> EvalResult {
        let Some((call, env, sym)) = self.subscript else {
            return Ok(self.plan.extract(heap, interner, index));
        };
        Self::bind_index(heap, env, sym, index)?;
        let value = eval(heap, interner, call, env)?;
        force_if_promise(heap, interner, value)
    }
}

/// Both apply wrappers run FUN(X[[i]], ...) in their own closure frame.
/// Keep the original length and naming input, but resolve the bindings anew:
/// user code can modify X or FUN through parent.frame() between iterations.
pub struct ApplyLoop {
    env: ValueId,
    source: ValueId,
    x_name: crate::intern::SymId,
    fun_name: crate::intern::SymId,
    dots_name: crate::intern::SymId,
    index_name: crate::intern::SymId,
    expr: ValueId,
    call: ValueId,
    plan: ElementPlan,
    direct: bool,
    numeric: Option<crate::eval::jit::NumericCallback>,
    shared_index: Option<ValueId>,
    count: usize,
}

impl ApplyLoop {
    /// The wrapper has already matched the arguments, resolved FUN, and
    /// converted X with as.list. The supplied roots must outlive the loop.
    pub fn prepare(
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        input: ValueId,
        fun: ValueId,
        env: ValueId,
        roots: &crate::roots::RootFrame,
    ) -> Result<(Self, usize), RSignal> {
        let (
            Some(RObject::Symbol { name: x_name, .. }),
            Some(RObject::Symbol { name: fun_name, .. }),
        ) = (heap.object(input), heap.object(fun))
        else {
            return Err(EvalError::TypeError("invalid apply arguments").into());
        };
        let (x_name, fun_name) = (*x_name, *fun_name);
        roots.protect_all(&[input, fun, env]);
        let evaluated = eval(heap, interner, input, env)?;
        let source = roots.protect(force_if_promise(heap, interner, evaluated)?);
        crate::prim::materialize_operand(heap, source)?;
        let (plan, count) = ElementPlan::analyze(heap, source)?;
        let direct = crate::attrib::get_attrib(heap, interner, source, "class").is_none()
            && !matches!(
                plan,
                ElementPlan::Pairlist { .. }
                    | ElementPlan::ClosureFormals { .. }
                    | ElementPlan::PrimitiveBody
            );
        let index_name = interner.intern_symbol("i");
        let expr = roots.protect(ApplyElements::subscript_expr(
            heap, interner, x_name, index_name,
        ));
        let dots_name = interner.intern_symbol("...");
        let dots = heap.install_symbol_object(dots_name, ValueId::NIL, ValueId::NIL);
        let mut args = ValueId::NIL;
        for car in [dots, expr] {
            args = heap.alloc(RObject::Pairlist {
                car,
                cdr: args,
                tag: ValueId::NIL,
            });
        }
        let call = roots.protect(heap.alloc(RObject::Language {
            car: fun,
            cdr: args,
            tag: ValueId::NIL,
        }));
        Ok((
            Self {
                env,
                source,
                x_name,
                fun_name,
                dots_name,
                index_name,
                expr,
                call,
                plan,
                direct,
                numeric: None,
                shared_index: None,
                count,
            },
            count,
        ))
    }

    pub fn source(&self) -> ValueId {
        self.source
    }

    /// GNU vapply uses a dedicated scalar for i throughout the loop.
    /// Retaining it observes later increments. Replacing the binding
    /// detaches it: the new i is read by X[[i]] and must never be mutated.
    pub fn bind_vapply_index(
        &mut self,
        heap: &mut Heap,
        roots: &crate::roots::RootFrame,
    ) -> Result<(), RSignal> {
        let cell = roots.protect(if self.count <= i32::MAX as usize {
            heap.alloc(RObject::Integer(vec![0]))
        } else {
            heap.alloc(RObject::Real(vec![0.0]))
        });
        crate::env::define(heap, self.env, self.index_name, cell)
            .map_err(|e| EvalError::Condition(e.message("i")))?;
        self.shared_index = Some(cell);
        Ok(())
    }

    fn advance(&self, heap: &mut Heap, index: usize) -> Result<bool, RSignal> {
        if let Some(cell) = self.shared_index {
            match heap.object_mut(cell) {
                Some(RObject::Integer(n)) if n.len() == 1 => n[0] = (index + 1) as i32,
                Some(RObject::Real(n)) if n.len() == 1 => n[0] = (index + 1) as f64,
                _ => return Err(EvalError::TypeError("invalid vapply index").into()),
            }
            return Ok(crate::env::lookup_in_frame(heap, self.env, self.index_name)
                .is_some_and(|b| !b.active && b.value == cell));
        }
        if crate::env::binding_is_locked(heap, self.env, self.index_name) {
            return Err(
                EvalError::TypeError("cannot change value of locked binding for 'i'").into(),
            );
        }
        ApplyElements::bind_index(heap, self.env, self.index_name, index)?;
        Ok(true)
    }

    fn unchanged_input(&self, heap: &Heap) -> bool {
        let Some(binding) = crate::env::lookup_in_frame(heap, self.env, self.x_name) else {
            return false;
        };
        self.direct
            && !binding.active
            && (binding.value == self.source
                || matches!(heap.object(binding.value), Some(RObject::Promise { value, .. }) if *value == self.source))
    }

    pub fn apply(
        &mut self,
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        index: usize,
    ) -> EvalResult {
        // vapply retains only list results and first-result names between
        // calls. Atomic answers have already been copied into its buffer.
        if self.shared_index.is_some() && index != 0 {
            crate::eval::maybe_collect_at_iteration_boundary(heap, &Ok(ValueId::NIL));
        }
        heap.check_numerical_limits()?;
        // Successful numeric batches cannot invoke user code. If one falls
        // back, invalidate it before any further evaluation.
        if let Some(result) = self
            .numeric
            .as_ref()
            .and_then(|cb| cb.execute(heap, self.source, index))
        {
            // No callback can observe intermediate indices in this batch.
            // A retained frame must still report the final i.
            if index + 1 == self.count {
                self.advance(heap, index)?;
            }
            return Ok(result);
        }
        self.numeric = None;
        let direct_index = self.advance(heap, index)?;
        let step = heap.eval.eval_roots.frame();
        let Some(fun) = crate::eval::lookup_callable(heap, interner, self.env, self.fun_name)?
        else {
            return Err(
                EvalError::UnboundFunction(interner.symbol_name(self.fun_name).to_owned()).into(),
            );
        };
        step.protect(fun);
        // Specials inspect the actual syntax. Ordinary builtins can
        // share the same forced input and source call as closures.
        if matches!(heap.object(fun), Some(RObject::Primitive(id)) if id.is_special()) {
            // Re-evaluating the head here would fire an active FUN twice.
            let Some(&RObject::Language { cdr, .. }) = heap.object(self.call) else {
                return Err(EvalError::TypeError("invalid apply call").into());
            };
            return crate::eval::call(heap, interner, fun, cdr, self.env, self.call);
        }
        let tail = crate::env::lookup_in_frame(heap, self.env, self.dots_name)
            .filter(|b| matches!(heap.object(b.value), Some(RObject::Pairlist { .. })))
            .map_or(ValueId::NIL, |b| b.value);
        step.protect(tail);
        let element = if direct_index && self.unchanged_input(heap) {
            // Match the scalar fast path only after normal promise forcing.
            // Even a pure numeric closure may have been supplied by an
            // active binding that must be read again on the next iteration.
            if index == 1
                && crate::env::lookup_in_frame(heap, self.env, self.fun_name)
                    .is_some_and(|b| !b.active && b.value == fun)
                && matches!(
                    self.plan,
                    ElementPlan::AtomicInteger(_) | ElementPlan::AtomicReal(_)
                )
            {
                self.numeric =
                    crate::eval::jit::NumericCallback::prepare(heap, interner, fun, tail);
                if let Some(result) = self
                    .numeric
                    .as_ref()
                    .and_then(|cb| cb.execute(heap, self.source, index))
                {
                    return Ok(result);
                }
                self.numeric = None;
            }
            self.plan.extract(heap, interner, index)
        } else {
            let value = eval(heap, interner, self.expr, self.env)?;
            force_if_promise(heap, interner, value)?
        };
        // GNU forces the varying argument before entry, even if unused.
        // Its promise retains the original expression for substitute().
        let forced = heap.alloc(RObject::Promise {
            expr: self.expr,
            env: self.env,
            value: element,
        });
        let args = heap.alloc(RObject::Pairlist {
            car: forced,
            cdr: tail,
            tag: ValueId::NIL,
        });
        let applied = crate::eval::call(heap, interner, fun, args, self.env, self.call)?;
        force_if_promise(heap, interner, applied)
    }
}

fn lapply_extent(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    frame: &crate::roots::RootFrame,
) -> EvalResult {
    let actuals = crate::prim::raw_args(heap, args);
    let [input, fun] = actuals.as_slice() else {
        return Err(EvalError::TypeError("invalid lapply arguments").into());
    };
    let (mut driver, count) = ApplyLoop::prepare(heap, interner, *input, *fun, caller_env, frame)?;
    let x = driver.source();
    heap.check_allocation(count, size_of::<ValueId>())?;
    let results_list = frame.protect(heap.alloc(RObject::List(vec![ValueId::NIL; count])));
    for index in 0..count {
        let applied = driver.apply(heap, interner, index)?;
        // The store lands before the safepoint exactly as the rooting
        // contract requires: after this write the result is heap-reachable
        // through the rooted list, so the iteration boundary carries no
        // unrooted payload — the outcome argument protects nothing the list
        // does not already hold, mirroring the loop forms' discipline.
        if let Some(RObject::List(items)) = heap.object_mut(results_list)
            && index < items.len()
        {
            items[index] = applied;
        }
        crate::eval::maybe_collect_at_iteration_boundary(heap, &Ok(applied));
    }
    // Iteration names ride the output exactly as GNU's apply family —
    // pairlist inputs contribute their tags, vector inputs their names
    // attribute; lapply never names by character values.
    let iter_names = iteration_names_impl(heap, interner, x, false);
    let result = if !iter_names.is_empty() {
        let interned: Vec<_> = iter_names
            .iter()
            .map(|n| interner.intern_string(n))
            .collect();
        let names_obj = heap.alloc(RObject::String(interned));
        crate::prim::copy_with_attrib(heap, interner, results_list, "names", names_obj)
            .map_err(RSignal::from)?
    } else {
        results_list
    };
    // The central visibility discipline exactly as the registry arranged:
    // lapply answers visibly regardless of what the final application left
    // in the flag.
    heap.eval.visible = true;
    Ok(result)
}

// ---------------------------------------------------------------------------
// condition-handling forms
// ---------------------------------------------------------------------------

type TaggedEntries = Vec<(Option<String>, ValueId)>;

/// Split GNU's condition-form arguments into the expression operand
/// and the handler entries. These primitives expose the same user-visible
/// matching shape as GNU's closures: exact or unique partial `expr` names
/// bind before positional matching, while unmatched named operands ride
/// `...` as handlers even when they precede the expression positionally.
fn split_condition_entries(
    entries: TaggedEntries,
    form: &str,
) -> Result<(ValueId, TaggedEntries), RSignal> {
    let is_expr_tag = |tag: &Option<String>| {
        tag.as_deref().is_some_and(|name| {
            !name.is_empty() && "expr".starts_with(name) && name.len() <= "expr".len()
        })
    };
    let expr_index = entries
        .iter()
        .position(|(tag, _)| is_expr_tag(tag))
        .or_else(|| entries.iter().position(|(tag, _)| tag.is_none()))
        .ok_or_else(|| EvalError::Condition(format!("{form} requires an expression")))?;
    let expr = entries[expr_index].1;
    let mut handlers = entries;
    handlers.remove(expr_index);
    // GNU's list(...) names rules exactly: when every handler is
    // positional the names object is NULL and the public error fires. A
    // mixture instead receives empty-string names; empty classes register
    // no handler and are silently inert.
    if !handlers.is_empty()
        && handlers
            .iter()
            .all(|(tag, _)| tag.as_deref().unwrap_or("").is_empty())
    {
        return Err(EvalError::Condition(
            "condition handlers must be specified with a condition class".to_string(),
        )
        .into());
    }
    Ok((expr, handlers))
}

/// Collect a call's operands as (optional tag, unevaluated expression)
/// entries — the exact raw form the condition forms consume. Every
/// ValueId in the result remains reachable through the operand pairlist;
/// callers root that pairlist for the whole transparent extent.
fn tagged_entries(heap: &Heap, interner: &SymbolInterner, args: ValueId) -> TaggedEntries {
    let mut entries = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = crate::prim::pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        entries.push((tag_name, car));
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    entries
}

/// Wrap values as pre-forced promise arguments exactly as the registry's
/// application helper arranges — the receiver's formals bind directly.
fn promise_args(heap: &mut Heap, values: &[(ValueId, ValueId)], env: ValueId) -> ValueId {
    let mut head = ValueId::NIL;
    for &(value, tag) in values.iter().rev() {
        let forced = heap.alloc(RObject::Promise {
            expr: value,
            env,
            value,
        });
        head = heap.alloc(RObject::Pairlist {
            car: forced,
            cdr: head,
            tag,
        });
    }
    head
}

/// Apply a closure value to already-computed argument values exactly as
/// the registry helper arranges. Restart handlers are closures in the
/// current user-visible model; non-closures keep the same NotCallable
/// answer rather than gaining a new dispatch path here.
fn apply_closure_value(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    fun: ValueId,
    values: &[(ValueId, ValueId)],
    caller_env: ValueId,
) -> EvalResult {
    match heap.object(fun).cloned() {
        Some(RObject::Closure { formals, body, env }) => {
            let arg_node = promise_args(heap, values, caller_env);
            apply_closure_public(heap, interner, formals, body, env, arg_node, caller_env)
        }
        _ => Err(EvalError::NotCallable.into()),
    }
}

/// Build GNU's restart record exactly as the registry implementation:
/// the six-field list carrying name, exit, handler, description, test,
/// interactive in exactly that order, classed as a restart.
pub fn build_restart_object(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    name: &str,
    handler: ValueId,
) -> ValueId {
    let name_obj = heap.alloc(RObject::String(vec![interner.intern_string(name)]));
    let desc_obj = heap.alloc(RObject::String(vec![interner.intern_string("")]));
    let false_obj = heap.alloc(RObject::Logical(vec![0]));
    // GNU identifies a restart by its exit environment, which remains
    // identical through shallow copies. NULL is reserved for top level.
    let exit = crate::env::new_environment(heap, ValueId::EMPTY_ENV);
    let fields = vec![name_obj, exit, handler, desc_obj, false_obj, false_obj];
    let object = heap.alloc(RObject::List(fields));
    let names: Vec<_> = [
        "name",
        "exit",
        "handler",
        "description",
        "test",
        "interactive",
    ]
    .iter()
    .map(|n| interner.intern_string(n))
    .collect();
    let names_obj = heap.alloc(RObject::String(names));
    let with_names =
        crate::prim::copy_with_attrib(heap, interner, object, "names", names_obj).unwrap_or(object);
    let class_obj = heap.alloc(RObject::String(vec![interner.intern_string("restart")]));
    crate::prim::copy_with_attrib(heap, interner, with_names, "class", class_obj)
        .unwrap_or(with_names)
}

/// Reconstruct the GNU implementation frame for a condition raised
/// inside an evaluator-transparent tryCatch or withRestarts.
fn condition_frame_call(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    head: &str,
    trailing: &[&str],
) -> ValueId {
    let sym = |heap: &mut Heap, interner: &mut SymbolInterner, text: &str| {
        let id = interner.intern_symbol(text);
        heap.alloc(RObject::Symbol {
            name: id,
            value: ValueId::NIL,
            internal: ValueId::NIL,
        })
    };
    let do_sym = sym(heap, interner, head);
    let return_sym = sym(heap, interner, "return");
    let expr_sym = sym(heap, interner, "expr");
    let return_tail = heap.alloc(RObject::Pairlist {
        car: expr_sym,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    let return_call = heap.alloc(RObject::Language {
        car: return_sym,
        cdr: return_tail,
        tag: ValueId::NIL,
    });
    let mut tail = ValueId::NIL;
    for name in trailing.iter().rev() {
        let car = sym(heap, interner, name);
        tail = heap.alloc(RObject::Pairlist {
            car,
            cdr: tail,
            tag: ValueId::NIL,
        });
    }
    let a1 = heap.alloc(RObject::Pairlist {
        car: return_call,
        cdr: tail,
        tag: ValueId::NIL,
    });
    heap.alloc(RObject::Language {
        car: do_sym,
        cdr: a1,
        tag: ValueId::NIL,
    })
}

/// `tryCatch(expr, error = handler)` — the evaluator-transparent port of
/// the registry implementation. The guarded expression evaluates through
/// the evaluator without an opaque primitive guard, while the scoped frame
/// covers the operand pairlist and every condition/handler object that must
/// survive collections reachable from the body or handler evaluations.
pub fn trycatch_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    call_expr: ValueId,
) -> EvalResult {
    let frame = heap.eval.eval_roots.frame();
    frame.protect(args);
    frame.protect(caller_env);
    frame.protect(call_expr);
    let saved_call = heap.eval.primitive_call;
    heap.eval.primitive_call = call_expr;
    let result = trycatch_extent(heap, interner, args, caller_env, call_expr, &frame);
    heap.eval.primitive_call = saved_call;
    result
}

/// The tryCatch extent proper — byte-exact registry semantics with the
/// rooting obligations spelled out at every nested-evaluation boundary.
fn trycatch_extent(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    call_expr: ValueId,
    frame: &crate::roots::RootFrame,
) -> EvalResult {
    let entries = tagged_entries(heap, interner, args);
    let (expr, handler_entries) = split_condition_entries(entries, "tryCatch")?;
    let handlers = register_handlers(
        heap,
        interner,
        &handler_entries,
        caller_env,
        frame,
        true,
        call_expr,
    )?;
    let depth = heap.conditions.calling_handlers.len();
    heap.conditions
        .calling_handlers
        .extend_from_slice(&handlers);
    let result = eval(heap, interner, expr, caller_env);
    heap.conditions.calling_handlers.truncate(depth);
    let mut outcome = match result {
        Err(RSignal::RestartInvoke { id, args })
            if handlers.iter().any(|entry| entry.exit == Some(id)) =>
        {
            heap.conditions.error_call = ValueId::NIL;
            heap.conditions.error_traceback = Default::default();
            heap.conditions.error_before_entry = false;
            let handler = handlers
                .iter()
                .find(|entry| entry.exit == Some(id))
                .unwrap()
                .handler;
            invoke_handler(heap, interner, handler, args[0].0, caller_env)
        }
        other => other,
    };
    if let Some((_, cleanup)) = handler_entries
        .iter()
        .find(|(name, _)| name.as_deref() == Some("finally"))
    {
        crate::eval::protect_eval_result_payload(frame, &outcome);
        let _pending = heap.hold_pending_error(&mut outcome);
        let visible = heap.eval.visible;
        eval(heap, interner, *cleanup, caller_env)?;
        heap.eval.visible = visible;
    }
    outcome
}

/// `withCallingHandlers(expr, ...)` — register condition-class handlers
/// for the transparent dynamic extent. Registration order and error
/// propagation are byte-exact with the registry implementation; the body
/// itself evaluates without the opaque veto while the heap-owned handler
/// chain remains an intrinsic root authority.
pub fn with_calling_handlers_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    call_expr: ValueId,
) -> EvalResult {
    let frame = heap.eval.eval_roots.frame();
    frame.protect(args);
    frame.protect(caller_env);
    frame.protect(call_expr);
    let saved_call = heap.eval.primitive_call;
    heap.eval.primitive_call = call_expr;
    // Keep one traceback entry per dynamic invocation, independent of
    // the number of registered classes. As in eval_form, the expression
    // still evaluates in the caller and the form owns no closure frame.
    let nargs = crate::prim::raw_args(heap, args).len();
    heap.eval.contexts.push(crate::heap::ContextFrame {
        frame: ValueId::NIL,
        call: call_expr,
        closure: ValueId::NIL,
        nargs,
        callenv: caller_env,
        supplied: ValueId::NIL,
        srcref: heap.eval.current_srcref,
    });
    let result = with_calling_handlers_extent(heap, interner, args, caller_env, call_expr, &frame);
    heap.eval.contexts.pop();
    heap.eval.primitive_call = saved_call;
    result
}

fn with_calling_handlers_extent(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    call_expr: ValueId,
    frame: &crate::roots::RootFrame,
) -> EvalResult {
    let entries = tagged_entries(heap, interner, args);
    let (expr, handler_entries) = split_condition_entries(entries, "withCallingHandlers")?;
    let handlers = register_handlers(
        heap,
        interner,
        &handler_entries,
        caller_env,
        frame,
        false,
        call_expr,
    )?;
    let depth = heap.conditions.calling_handlers.len();
    heap.conditions.calling_handlers.extend(handlers);
    let result = eval(heap, interner, expr, caller_env);
    heap.conditions.calling_handlers.truncate(depth);
    result
}

/// `withRestarts(expr, ...)` — register tagged restart handlers for the
/// transparent dynamic extent. The restart objects and handlers already
/// ride the heap's intrinsic roots while registered; the scoped frame
/// additionally covers the popped frame entries and invocation payload
/// across the handler application itself.
pub fn with_restarts_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    call_expr: ValueId,
) -> EvalResult {
    let frame = heap.eval.eval_roots.frame();
    frame.protect(args);
    frame.protect(caller_env);
    frame.protect(call_expr);
    let saved_call = heap.eval.primitive_call;
    heap.eval.primitive_call = call_expr;
    let result = with_restarts_extent(heap, interner, args, caller_env, &frame);
    heap.eval.primitive_call = saved_call;
    result
}

fn with_restarts_extent(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    frame: &crate::roots::RootFrame,
) -> EvalResult {
    let entries = tagged_entries(heap, interner, args);
    if entries.is_empty() {
        return Err(EvalError::TypeError("withRestarts requires an expression").into());
    }
    let expr_index = entries
        .iter()
        .position(|(tag, _)| {
            tag.as_deref().is_some_and(|name| {
                !name.is_empty() && "expr".starts_with(name) && name.len() <= "expr".len()
            })
        })
        .or_else(|| entries.iter().position(|(tag, _)| tag.is_none()))
        .unwrap_or(0);
    let expr = entries[expr_index].1;
    let depth_before = heap.conditions.restart_stack.len();
    // Evaluate specifications in source order before installing any
    // restart. A later failing specification must not leak earlier ones.
    let mut pending = Vec::new();
    for (tag, car) in entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| (index != expr_index).then_some(entry))
    {
        let Some(name) = tag else { continue };
        let handler_evaluated = eval(heap, interner, *car, caller_env)?;
        let handler = force_if_promise(heap, interner, handler_evaluated)?;
        frame.protect(handler);
        let object = build_restart_object(heap, interner, name, handler);
        frame.protect(object);
        let id = heap.conditions.next_restart_id.max(1);
        heap.conditions.next_restart_id = id + 1;
        pending.push(crate::heap::RestartEntry {
            id,
            handler,
            object,
        });
    }
    let call = if pending.is_empty() {
        heap.eval.primitive_call
    } else {
        frame.protect(condition_frame_call(
            heap,
            interner,
            "doWithOneRestart",
            &["restart"],
        ))
    };
    let context = crate::heap::RestartContext {
        context_depth: heap.eval.contexts.len(),
        handler_depth: heap.conditions.calling_handlers.len(),
        call,
    };
    let previous = heap.conditions.restart_context.replace(context);
    // withRestartList wraps the last specification around the first.
    heap.conditions
        .restart_stack
        .extend(pending.into_iter().rev());
    let mut result = eval(heap, interner, expr, caller_env);
    // Remove each extent before running its handler. Later siblings
    // are still in scope if an earlier handler invokes another restart.
    // Do not propagate errors until all entries and metadata are removed.
    while heap.conditions.restart_stack.len() > depth_before {
        let entry = heap
            .conditions
            .restart_stack
            .pop()
            .expect("non-empty restart stack");
        if let Err(RSignal::RestartInvoke { id, args }) = &result
            && *id == entry.id
        {
            crate::eval::protect_eval_result_payload(frame, &result);
            result = apply_closure_value(heap, interner, entry.handler, args, caller_env);
        }
    }
    heap.conditions.restart_context = previous;
    let value = frame.protect(result?);
    force_if_promise(heap, interner, value)
}

// ---------------------------------------------------------------------------
// eval and substitute
// ---------------------------------------------------------------------------

/// `eval(expr, envir, enclos)` — the evaluator-transparent port of the
/// registry implementation. The evaluated expression already reaches this
/// evaluator recursively; the port's only semantic-work beyond the registry
/// implementation is rooting the evaluated operands and the data-mask frame so
/// loop safepoints inside that recursion cannot sweep them.
pub fn eval_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    call_expr: ValueId,
) -> EvalResult {
    let frame = heap.eval.eval_roots.frame();
    frame.protect(args);
    frame.protect(caller_env);
    frame.protect(call_expr);
    let saved_call = heap.eval.primitive_call;
    heap.eval.primitive_call = call_expr;
    // The wrapper forces its operands in the caller. Only the second,
    // payload context owns the environment selected by envir/enclos.
    let nargs = crate::prim::raw_args(heap, args).len();
    heap.eval.contexts.push(crate::heap::ContextFrame {
        frame: ValueId::NIL,
        call: call_expr,
        closure: ValueId::NIL,
        nargs,
        callenv: caller_env,
        supplied: ValueId::NIL,
        srcref: heap.eval.current_srcref,
    });
    let result = eval_extent(heap, interner, args, caller_env, &frame);
    heap.eval.contexts.pop();
    heap.eval.primitive_call = saved_call;
    result
}

/// Resolve the data mask shared by direct eval and the registry path.
/// A pairlist binds its tagged cars without forcing them. The fresh frame
/// shadows the enclosure and keeps assignments local to this evaluation.
pub fn eval_environment(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    operands: &[ValueId],
    caller_env: ValueId,
) -> EvalResult {
    let Some(&source) = operands.get(1) else {
        return Ok(caller_env);
    };
    let environment = |id| {
        id == ValueId::EMPTY_ENV || matches!(heap.object(id), Some(RObject::Environment { .. }))
    };
    let enclos = match operands.get(2).copied() {
        None => caller_env,
        Some(ValueId::NIL) => heap.packages.base_env_id.unwrap_or(ValueId::EMPTY_ENV),
        Some(id) if environment(id) => id,
        // GNU passes a failed simple_as_environment result to R_typeToChar.
        Some(_) => {
            return Err(EvalError::TypeError("invalid 'enclos' argument of type 'NULL'").into());
        }
    };
    if source == ValueId::NIL {
        return Ok(enclos);
    }
    if environment(source) {
        return Ok(source);
    }
    let kind = crate::prim::type_name(heap, source);
    let invalid = || EvalError::Condition(format!("invalid 'envir' argument of type '{kind}'"));
    let pairs = match kind {
        "list" => false,
        "pairlist" => true,
        "integer" | "double" => {
            if crate::prim::vector_length(heap, source) != Some(1) {
                return Err(EvalError::TypeError("numeric 'envir' arg not of length one").into());
            }
            let value = crate::prim::first_real(heap, source).map_err(|_| invalid())?;
            if !value.is_finite() || value <= f64::from(i32::MIN) || value >= -f64::from(i32::MIN) {
                return Err(invalid().into());
            }
            // R_sysframe counts back from the eval wrapper. Zero is .GlobalEnv.
            let which = value as i32;
            let index = if which < 0 {
                heap.eval
                    .contexts
                    .len()
                    .checked_sub(which.unsigned_abs() as usize)
            } else {
                Some(which as usize)
            }
            .ok_or(EvalError::TypeError("not that many frames on the stack"))?;
            if index == 0 {
                return Ok(heap.packages.global_env_id.unwrap_or(ValueId::GLOBAL_ENV));
            }
            let ctx = heap
                .eval
                .contexts
                .get(index - 1)
                .ok_or(EvalError::TypeError("not that many frames on the stack"))?;
            if ctx.frame != ValueId::NIL {
                return Ok(ctx.frame);
            }
            // This evaluator represents the public eval wrapper as a synthetic
            // context. Give explicit references to it a private argument frame.
            let parent = heap
                .packages
                .base_namespace_id
                .or(heap.packages.base_env_id)
                .unwrap_or(ValueId::EMPTY_ENV);
            let wrapper = crate::env::new_environment(heap, parent);
            for (name, value) in [
                ("expr", operands[0]),
                ("envir", source),
                (
                    "enclos",
                    operands
                        .get(2)
                        .copied()
                        .unwrap_or_else(|| heap.packages.base_env_id.unwrap_or(ValueId::EMPTY_ENV)),
                ),
            ] {
                crate::env::define(heap, wrapper, interner.intern_symbol(name), value)
                    .map_err(|_| EvalError::TypeError("invalid evaluation environment"))?;
            }
            return Ok(wrapper);
        }
        _ => return Err(invalid().into()),
    };
    let mask = crate::env::new_environment(heap, enclos);
    let bind = |heap: &mut Heap, sym, value| -> Result<(), EvalError> {
        // R resolves repeated tags at their first occurrence.
        if crate::env::lookup_in_frame(heap, mask, sym).is_none() {
            crate::env::define(heap, mask, sym, value)
                .map_err(|_| EvalError::TypeError("invalid evaluation environment"))?;
        }
        Ok(())
    };
    if pairs {
        let mut tail = source;
        let mut remaining = heap.live_count();
        while tail != ValueId::NIL {
            if remaining == 0 {
                return Err(EvalError::TypeError("cyclic pairlist").into());
            }
            remaining -= 1;
            let (car, cdr, tag) = crate::prim::pairlist_parts(heap, tail)
                .ok_or(EvalError::TypeError("invalid pairlist"))?;
            if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
                let sym = *name;
                bind(heap, sym, car)?;
            }
            tail = cdr;
        }
    } else if let Some(names) = crate::attrib::get_attrib(heap, interner, source, "names") {
        let mut i = 0;
        while let (Some(RObject::String(tags)), Some(RObject::List(items))) =
            (heap.object(names), heap.object(source))
        {
            let (Some(&tag), Some(&item)) = (tags.get(i), items.get(i)) else {
                break;
            };
            let name = interner.string_text(tag);
            if !name.is_empty() {
                let owned = name.to_owned();
                let sym = interner.intern_symbol(&owned);
                bind(heap, sym, item)?;
            }
            i += 1;
        }
    }
    Ok(mask)
}

fn eval_extent(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    frame: &crate::roots::RootFrame,
) -> EvalResult {
    let operands = crate::prim::eval_args_up_to_rooted(heap, interner, args, caller_env, 3, frame)?;
    if operands.is_empty() {
        return Err(EvalError::TypeError("eval requires an expression").into());
    }
    let eval_env = eval_environment(heap, interner, &operands, caller_env)?;
    frame.protect(eval_env);
    let wrapper = *heap
        .eval
        .contexts
        .last()
        .ok_or(EvalError::TypeError("missing eval context"))?;
    heap.eval.contexts.push(crate::heap::ContextFrame {
        frame: eval_env,
        ..wrapper
    });
    // do_eval uses the expression vector's own source references. The
    // original call site is rooted by the wrapper context until restoration.
    heap.eval.current_srcref = ValueId::NIL;
    let outcome = match heap.object(operands[0]) {
        Some(RObject::Bytecode(_)) => {
            crate::eval::jit::eval_bytecode(heap, interner, operands[0], eval_env)
        }
        Some(RObject::Expression(items)) => {
            // The clone is only the walking cursor: every item remains
            // reachable through operands[0], which eval_args_up_to_rooted
            // protected as soon as it was produced.
            let items = items.clone();
            let refs = crate::attrib::get_attrib_public(heap, interner, operands[0], "srcref");
            if let Some(refs) = refs {
                frame.protect(refs);
            }
            let mut res = Ok(ValueId::NIL);
            for (i, item) in items.into_iter().enumerate() {
                heap.eval.current_srcref = match refs.and_then(|id| heap.object(id)) {
                    Some(RObject::List(entries)) => entries.get(i).copied().unwrap_or(ValueId::NIL),
                    _ => ValueId::NIL,
                };
                match eval(heap, interner, item, eval_env) {
                    Ok(v) => {
                        res = Ok(v);
                    }
                    Err(sig) => {
                        res = Err(sig);
                        break;
                    }
                }
            }
            res
        }
        _ if operands[0] == ValueId::MISSING => Err(crate::eval::unnamed_missing_argument(
            heap, interner, eval_env,
        )),
        _ => eval(heap, interner, operands[0], eval_env),
    };
    heap.eval.current_srcref = wrapper.srcref;
    heap.eval.contexts.pop();
    match outcome {
        Err(RSignal::Return(value, Some(target))) if target == eval_env => Ok(value),
        other => other,
    }
}

/// `substitute(expr, env)` — the evaluator-transparent port of the
/// registry's matchArgs logic and tree substitution. Only the env
/// operand evaluates; the expression itself remains unevaluated exactly
/// as GNU. Rooted coverage protects the unevaluated actuals and the
/// evaluated environment across that one evaluation window.
pub fn substitute_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    call_expr: ValueId,
) -> EvalResult {
    let frame = heap.eval.eval_roots.frame();
    frame.protect(args);
    frame.protect(caller_env);
    frame.protect(call_expr);
    let saved_call = heap.eval.primitive_call;
    heap.eval.primitive_call = call_expr;
    let result = substitute_extent(heap, interner, args, caller_env, &frame);
    heap.eval.primitive_call = saved_call;
    if result.is_ok() {
        // The registry's central visibility discipline marks substitute
        // visible after a successful call; interception must not inherit
        // whatever the env operand's evaluation left in the flag.
        heap.eval.visible = true;
    }
    result
}

fn substitute_extent(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    frame: &crate::roots::RootFrame,
) -> EvalResult {
    struct Actual {
        car: ValueId,
        tag: Option<String>,
        index: usize,
    }
    let mut actuals = Vec::new();
    let mut cursor = args;
    let mut index = 0usize;
    let mut cycle = crate::prim::CycleGuard::new(cursor);
    while cursor != ValueId::NIL {
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        actuals.push(Actual {
            car,
            tag: tag_name,
            index,
        });
        index += 1;
        if next == ValueId::NIL {
            break;
        }
        cursor = next;
        if let Some(unique_len) = cycle.advance(cursor, |id| match heap.object(id) {
            Some(RObject::Pairlist { cdr, .. }) => Some(*cdr),
            _ => None,
        }) {
            actuals.truncate(unique_len);
            break;
        }
    }
    let formals = ["expr", "env"];
    let mut bound: [Option<ValueId>; 2] = [None, None];
    let mut exact_taken = [false; 2];
    let mut partial_taken = [false; 2];
    let mut used = vec![false; actuals.len()];
    // Pass 1: exact names.
    for (ai, actual) in actuals.iter().enumerate() {
        if let Some(tag) = &actual.tag
            && let Some(fi) = formals.iter().position(|f| *f == tag)
        {
            if exact_taken[fi] || partial_taken[fi] || bound[fi].is_some() {
                return Err(EvalError::Condition(format!(
                    "formal argument \"{}\" matched by multiple actual arguments",
                    formals[fi]
                ))
                .into());
            }
            bound[fi] = Some(actual.car);
            exact_taken[fi] = true;
            used[ai] = true;
        }
    }
    // Pass 2: partial matching among non-exact-bound formals.
    for (ai, actual) in actuals.iter().enumerate() {
        if used[ai] {
            continue;
        }
        if let Some(tag) = &actual.tag {
            if tag.is_empty() {
                continue;
            }
            let matches: Vec<usize> = (0..2)
                .filter(|&fi| !exact_taken[fi] && formals[fi].starts_with(tag.as_str()))
                .collect();
            if matches.len() > 1 {
                return Err(EvalError::Condition(format!(
                    "argument {} matches multiple formal arguments",
                    actual.index + 1
                ))
                .into());
            }
            if matches.len() == 1 {
                let fi = matches[0];
                if partial_taken[fi] {
                    return Err(EvalError::Condition(format!(
                        "formal argument \"{}\" matched by multiple actual arguments",
                        formals[fi]
                    ))
                    .into());
                }
                bound[fi] = Some(actual.car);
                partial_taken[fi] = true;
                used[ai] = true;
            }
        }
    }
    // Pass 3: untagged actuals fill unbound formals in order.
    for (ai, actual) in actuals.iter().enumerate() {
        if used[ai] || actual.tag.is_some() {
            continue;
        }
        if let Some(fi) = (0..2).find(|&fi| bound[fi].is_none()) {
            bound[fi] = Some(actual.car);
            used[ai] = true;
        }
    }
    // Leftovers error with their deparsed actuals exactly as GNU.
    for (ai, actual) in actuals.iter().enumerate() {
        if used[ai] {
            continue;
        }
        let rendered = crate::print::deparse(heap, interner, actual.car);
        let detail = match &actual.tag {
            Some(tag) => format!("{tag} = {rendered}"),
            None => rendered,
        };
        return Err(EvalError::Condition(format!("unused argument ({detail})")).into());
    }
    let expr = bound[0].unwrap_or(ValueId::NIL);
    if let Some(expr) = bound[0] {
        frame.protect(expr);
    }
    // The environment argument evaluates exactly as any argument does.
    let env_value = match bound[1] {
        Some(env_expr) => {
            let evaluated = eval(heap, interner, env_expr, caller_env)?;
            let forced = force_if_promise(heap, interner, evaluated)?;
            frame.protect(forced);
            forced
        }
        None => caller_env,
    };
    frame.protect(env_value);
    // GNU substitutes the expression as a one-cell list and returns
    // its CAR. Bare dots contribute the first unevaluated expression.
    if let Some(RObject::Symbol { name, .. }) = heap.object(expr)
        && interner.symbol_name(*name) == "..."
        && matches!(heap.object(env_value), Some(RObject::Environment { .. }))
        && let Some(binding) = crate::env::lookup_in_frame(heap, env_value, *name)
    {
        let mut value = match heap.object(binding.value) {
            Some(RObject::Pairlist { car, .. }) => *car,
            _ => return Ok(ValueId::NIL),
        };
        while let Some(RObject::Promise { expr, .. }) = heap.object(value) {
            value = crate::eval::unwrap_bytecode_expr(heap, *expr);
        }
        return Ok(value);
    }
    Ok(substitute_in_tree(heap, interner, expr, env_value))
}

/// Recursive symbol substitution through a language tree — symbols named
/// in the environment list replace with their values exactly as GNU's
/// substitute; everything else rebuilds structurally. This is byte-exact
/// with the registry implementation, including dots promise splicing.
fn substitute_in_tree(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    env: ValueId,
) -> ValueId {
    if let Some(RObject::Symbol { name, .. }) = heap.object(expr) {
        let text = interner.symbol_name(*name).to_string();
        if let Some(RObject::List(items)) = heap.object(env) {
            let names = crate::attrib::get_attrib(heap, interner, env, "names")
                .map(|id| crate::attrib::string_vec(heap, interner, id))
                .unwrap_or_default();
            for (i, item) in items.clone().iter().enumerate() {
                if names.get(i).map(|n| n == &text).unwrap_or(false) {
                    return *item;
                }
            }
        }
        // GNU's frame semantics (coerce.c): in R_GlobalEnv symbols are left
        // untouched; in any other environment a promise substitutes its
        // unevaluated expression, and any other bound value substitutes
        // directly.
        if matches!(heap.object(env), Some(RObject::Environment { .. }))
            && Some(env) != heap.packages.global_env_id
        {
            let sym = interner.intern_symbol(&text);
            if let Some(binding) = crate::env::lookup_in_frame(heap, env, sym) {
                if let Some(RObject::Promise {
                    expr: promise_expr, ..
                }) = heap.object(binding.value)
                {
                    return crate::eval::unwrap_bytecode_expr(heap, *promise_expr);
                } else if binding.value != ValueId::UNBOUND {
                    // A missing formal binds R_MissingArg, which GNU's
                    // substitute returns as-is: the empty symbol.
                    return binding.value;
                }
            }
        }
        return expr;
    }
    if let Some(RObject::Language { car, cdr, tag }) = heap.object(expr).cloned() {
        if cdr == ValueId::NIL
            && matches!(heap.object(car), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "...")
            && crate::eval::dots_cells(heap, interner, env).is_some()
        {
            let dots = heap.alloc(RObject::Pairlist { car, cdr, tag });
            return substitute_in_tree(heap, interner, dots, env);
        }
        let new_car = substitute_in_tree(heap, interner, car, env);
        let new_cdr = substitute_in_tree(heap, interner, cdr, env);
        return heap.alloc(RObject::Language {
            car: new_car,
            cdr: new_cdr,
            tag,
        });
    }
    if let Some(RObject::Pairlist { car, cdr, tag, .. }) = heap.object(expr).cloned() {
        // substitute() splices a bare ... cell into the surrounding
        // pairlist exactly as GNU's dots capture arranges. Promise cells
        // contribute their unevaluated expressions.
        let is_dots = matches!(heap.object(car), Some(RObject::Symbol { name, .. })
            if interner.symbol_name(*name) == "...");
        if is_dots
            && matches!(heap.object(env), Some(RObject::Environment { .. }))
            && let Some(cells) = crate::eval::dots_cells(heap, interner, env)
        {
            let new_cdr = substitute_in_tree(heap, interner, cdr, env);
            let mut expanded: Vec<(ValueId, ValueId)> = Vec::new();
            for (dot_car, dot_tag) in cells {
                // GNU's substituteList(h, R_NilValue) (`coerce.c:2866`):
                // splice each dot promise's unevaluated expression directly
                // without re-substituting in `env` (which would recurse
                // infinitely when a dot expression itself contains `...`).
                let mut value = dot_car;
                while let Some(RObject::Promise {
                    expr: promise_expr, ..
                }) = heap.object(value)
                {
                    if *promise_expr == ValueId::MISSING {
                        break;
                    }
                    value = crate::eval::unwrap_bytecode_expr(heap, *promise_expr);
                }
                expanded.push((value, dot_tag));
            }
            let mut tail = new_cdr;
            for (expanded_car, expanded_tag) in expanded.iter().rev() {
                tail = heap.alloc(RObject::Pairlist {
                    car: *expanded_car,
                    cdr: tail,
                    tag: *expanded_tag,
                });
            }
            return tail;
        }
        let new_car = substitute_in_tree(heap, interner, car, env);
        let new_cdr = substitute_in_tree(heap, interner, cdr, env);
        return heap.alloc(RObject::Pairlist {
            car: new_car,
            cdr: new_cdr,
            tag,
        });
    }
    expr
}

// ---------------------------------------------------------------------------
// assignment
// ---------------------------------------------------------------------------

/// Whether the transparent assignment port applies to this call: exactly
/// simple-symbol targets. Replacement targets (`x[i] <- v`, `x$name <- v`
/// desugars) carry the registry's assign_replacement temporaries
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
/// port of the registry's `assign_form` simple-target path, byte-exact in
/// every user-visible arrangement.
///
/// The rooting analysis is the small end of the family: across the RHS
/// evaluation — the only window user code can reach safepoints in — the
/// frame's live temporaries are the operand pairlist (protected here), the
/// caller environment (protected here), and the target symbol (a SymId —
/// no heap object at all). Once the RHS returns, the value rides a scoped
/// protect through the forcing and binding path: active-binding writes
/// wrap it into the application promise the closure machinery roots, and
/// no evaluation happens anywhere else before the define.
pub fn assign_form(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    super_assign: bool,
) -> EvalResult {
    let frame = heap.eval.eval_roots.frame();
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
        // path exactly either way.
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
            crate::env::lookup_in_frame(heap, caller_env, sym).map(|b| (caller_env, b))
        };
        if let Some((_, binding)) = found {
            if binding.locked {
                return Err(EvalError::Condition(format!(
                    "cannot change value of locked binding for '{}'",
                    interner.symbol_name(sym)
                ))
                .into());
            }
            if binding.active {
                invoke_active_write(heap, interner, binding.value, value, caller_env)?;
                heap.eval.visible = false;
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
                            let mut cycle = crate::prim::CycleGuard::new(cursor);
                            while let Some(next) = crate::env::enclosure_of(heap, cursor) {
                                if next == cursor || next.is_sentinel() || cycle.step_is_cycle(next)
                                {
                                    break;
                                }
                                cursor = next;
                            }
                            cursor
                        }
                    }
                };
                crate::env::define(heap, global, sym, value).map_err(|error| match error {
                    crate::env::EnvError::LockedEnvironment => {
                        RSignal::Error(EvalError::Condition(
                            "cannot add bindings to a locked environment".to_string(),
                        ))
                    }
                    crate::env::EnvError::LockedBinding => {
                        RSignal::Error(EvalError::Condition(format!(
                            "cannot change value of locked binding for '{}'",
                            interner.symbol_name(sym)
                        )))
                    }
                    crate::env::EnvError::NotAnEnvironment => {
                        RSignal::Error(EvalError::TypeError("invalid assignment environment"))
                    }
                })?;
            }
            Err(crate::env::EnvError::LockedEnvironment) => {
                return Err(EvalError::Condition(
                    "cannot add bindings to a locked environment".to_string(),
                )
                .into());
            }
            Err(crate::env::EnvError::LockedBinding) => {
                return Err(EvalError::Condition(format!(
                    "cannot change value of locked binding for '{}'",
                    interner.symbol_name(sym)
                ))
                .into());
            }
            Err(crate::env::EnvError::NotAnEnvironment) => {
                return Err(EvalError::TypeError("invalid assignment environment").into());
            }
        }
    } else {
        crate::env::define(heap, caller_env, sym, value).map_err(|error| match error {
            crate::env::EnvError::LockedEnvironment => RSignal::Error(EvalError::Condition(
                "cannot add bindings to a locked environment".to_string(),
            )),
            crate::env::EnvError::LockedBinding => RSignal::Error(EvalError::Condition(format!(
                "cannot change value of locked binding for '{}'",
                interner.symbol_name(sym)
            ))),
            crate::env::EnvError::NotAnEnvironment => {
                RSignal::Error(EvalError::TypeError("invalid assignment environment"))
            }
        })?;
    }
    // GNU's invisibility exactly as the registry's central discipline
    // arranged: assignment answers its value invisibly on every path.
    heap.eval.visible = false;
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
    let forced = heap.alloc(RObject::Promise {
        expr: value,
        env: caller_env,
        value,
    });
    let arg_node = heap.alloc(RObject::Pairlist {
        car: forced,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    match heap.object(fun).cloned() {
        Some(RObject::Closure { formals, body, env }) => {
            apply_closure_public(heap, interner, formals, body, env, arg_node, caller_env)
        }
        _ => Err(EvalError::NotCallable.into()),
    }
}
