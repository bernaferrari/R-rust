use crate::eval::{EvalError, EvalResult, RSignal, eval, force_if_promise};
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::RObject;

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

    /// Once the ordinary calls have established a pure numeric callback,
    /// write scalar results directly to vapply's double buffer. Leave the
    /// first exceptional input to apply() for warnings and dispatch.
    pub fn append_reals(&self, heap: &mut Heap, out: &mut Vec<f64>) -> Result<(), RSignal> {
        let Some(callback) = &self.numeric else {
            return Ok(());
        };
        for i in out.len()..self.count {
            heap.check_numerical_limits()?;
            let Some(value) = callback.real_at(heap, self.source, i) else {
                break;
            };
            out.push(value);
            heap.eval.visible = true;
            if i + 1 == self.count {
                self.advance(heap, i)?;
            }
        }
        Ok(())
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
