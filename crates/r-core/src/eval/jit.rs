//! Session-owned threaded code for closure bodies and loop iterations. Calls keep
//! their original argument pairlists so R's promises, dispatch and condition
//! calls have the same inputs in both execution modes.
use std::collections::HashMap;
use std::rc::Rc;

use super::{EvalError, EvalResult, call, eval_checked, eval_node, eval_symbol, resolve_call_head};
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::{SymId, SymbolInterner};
use crate::object::RObject;
use crate::primitive_ids::{self as ids, PrimitiveId};

mod compiler;
pub use compiler::{compile_expression, compile_with_srcref};
mod imported;
mod leaf;
pub use leaf::{compile_leaf, eval_bytecode};
mod scalar;
pub use scalar::replacement::write_global_scalar;

pub(crate) use scalar::NumericCallback;

const CACHE_SLOTS: usize = 512;
const MAX_BLOCK: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Execution {
    Interpreted,
    Compiled,
    // GNU CALLSPECIAL retains the setter call for diagnostics but passes
    // its unevaluated operands to the interpreter.
    CompiledSetter,
}

#[derive(Debug)]
pub struct Jit {
    pub(super) execution: Execution,
    level: i32,
    compile_packages: i32,
    // Weak generational keys: all instruction operands are descendants of
    // the original body. Nothing here prolongs the life of R objects.
    cache: Vec<Option<Entry>>,
    explicit: HashMap<ValueId, Rc<Instruction>>,
    disable_bytecode: bool,
    base_dispatch: Option<crate::heap::PrimitiveDispatcher>,
}

/// Install the base dispatcher at session creation. A host changing the active
/// dispatcher afterwards must still observe every replacement call.
pub fn install_base_dispatch(heap: &mut Heap, dispatch: crate::heap::PrimitiveDispatcher) {
    heap.eval.primitive_dispatcher = Some(dispatch);
    heap.eval.jit.base_dispatch = Some(dispatch);
}

impl Jit {
    /// Whether the current expression originated in compiled code. A promise
    /// carries its own origin across the call that eventually forces it.
    pub fn is_active(&self) -> bool {
        self.execution != Execution::Interpreted
    }

    pub fn is_compiled_setter(&self) -> bool {
        self.execution == Execution::CompiledSetter
    }

    pub(super) fn compiled_operands(&self) -> bool {
        self.execution == Execution::Compiled
    }

    pub(super) fn compiles_loops(&self) -> bool {
        !self.disable_bytecode && self.level >= 3
    }

    fn uses_base_dispatch(&self, heap: &Heap) -> bool {
        self.base_dispatch
            .zip(heap.eval.primitive_dispatcher)
            .is_some_and(|(base, current)| std::ptr::fn_addr_eq(base, current))
    }

    /// GNU gives a missing formal loaded by GETVAR a distinct condition
    /// class. This query is only on the error path. Use closure identity,
    /// never the name in a call, since aliases and forwarding are common.
    pub(crate) fn uses_getvar(&self, heap: &Heap, closure: ValueId) -> bool {
        if self.disable_bytecode {
            return false;
        }
        let Some(&RObject::Closure { body, env, .. }) = heap.object(closure) else {
            return false;
        };
        if heap.compiled_body(closure).is_some()
            || self
                .explicit
                .get(&closure)
                .is_some_and(|code| code.source == body)
            || closure
                .slot_index()
                .and_then(|slot| self.cache.get(slot % CACHE_SLOTS))
                .and_then(Option::as_ref)
                .is_some_and(|e| {
                    e.key == closure && e.body == body && e.bytecode.is_none() && e.code.is_some()
                })
        {
            return true;
        }
        // Base's precompiled wrappers are also installed from pinned R
        // source on portable builds. A user closure sharing their lexical
        // environment does not inherit their compiled status.
        if Some(env) != heap.packages.base_namespace_id {
            return false;
        }
        let Some(RObject::Environment { frame, .. }) = heap.object(env) else {
            return false;
        };
        match frame {
            crate::object::EnvFrame::Hash(map) => map.entries().any(|(_, b)| b.value == closure),
            _ => frame
                .ordered_bindings()
                .is_some_and(|bindings| bindings.iter().any(|(_, b)| b.value == closure)),
        }
    }

    /// Explicit compiler output remains distinguishable from automatic JIT entries.
    pub(crate) fn explicitly_compiled(&self, closure: ValueId, body: ValueId) -> bool {
        self.explicit
            .get(&closure)
            .is_some_and(|code| code.source == body)
    }
}

impl Jit {
    /// Construct JIT settings using a caller-supplied environment lookup
    /// (for example a session's `IoState::environment_value` overlay) instead
    /// of reading the host process environment directly.
    pub fn from_env_lookup(mut lookup: impl FnMut(&str) -> Option<String>) -> Self {
        let level = lookup("R_ENABLE_JIT")
            .and_then(|value| value.parse::<i32>().ok())
            .filter(|n| (0..=3).contains(n))
            .unwrap_or(3);
        let compile_packages = i32::from(
            lookup("_R_COMPILE_PKGS_")
                .and_then(|value| value.parse::<i32>().ok())
                .is_some_and(|v| v > 0),
        );
        let disable_bytecode = lookup("R_DISABLE_BYTECODE")
            .and_then(|v| v.parse::<i32>().ok())
            .is_some_and(|v| v > 0);
        Self {
            level,
            compile_packages,
            execution: Execution::Interpreted,
            base_dispatch: None,
            cache: Vec::new(),
            explicit: HashMap::new(),
            disable_bytecode,
        }
    }
}

impl Default for Jit {
    fn default() -> Self {
        // Host-process startup default fallback when no session env overlay is
        // supplied. Callers with an `IoState` can use `Jit::from_env_lookup`.
        Self::from_env_lookup(|name| std::env::var(name).ok())
    }
}

#[derive(Debug)]
struct Entry {
    key: ValueId,
    body: ValueId,
    bytecode: Option<ValueId>,
    code: Option<Rc<Instruction>>,
}

#[derive(Debug)]
pub(super) struct Instruction {
    source: ValueId,
    op: Op,
}

#[derive(Debug)]
enum Op {
    MakeClosure(Box<imported::closure::Closure>),
    Block(imported::switch::Block),
    Loop(Box<imported::loops::Loop>),
    Subassign2(Box<imported::subassign2::Assignment>),
    InvalidBytecode,
    PoolConstant,
    Constant,
    Variable(SymId),
    Call {
        name: SymId,
        args: ValueId,
        action: Action,
    },
    Interpret,
}

#[derive(Debug)]
enum Action {
    Promises(Box<[imported::calls::Actual]>),
    Dispatch,
    Block(Box<[Instruction]>),
    Assign(scalar::Assignment),
    Folded(Arithmetic, f64),
    Scalar(Arithmetic, Operand, Operand),
    ScalarResult(scalar::ResultExpression),
}

#[derive(Debug, Clone, Copy)]
enum Arithmetic {
    Add,
    Subtract,
    Multiply,
    Divide,
}

impl Arithmetic {
    fn primitive(self) -> PrimitiveId {
        match self {
            Self::Add => ids::ADD,
            Self::Subtract => ids::SUB,
            Self::Multiply => ids::MUL,
            Self::Divide => ids::DIV,
        }
    }
    fn apply(self, l: f64, r: f64) -> f64 {
        match self {
            Self::Add => l + r,
            Self::Subtract => l - r,
            Self::Multiply => l * r,
            Self::Divide => l / r,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Operand {
    Literal(f64),
    Variable(SymId),
}

impl Operand {
    fn lower(heap: &Heap, expr: ValueId) -> Option<Self> {
        match heap.object(expr)? {
            RObject::Symbol { name, .. } => Some(Self::Variable(*name)),
            _ => number(heap, expr).map(Self::Literal),
        }
    }

    // Inspect both operands before forcing either. If the fast path declines,
    // the ordinary call sees the original unevaluated arguments and tags.
    fn read(self, heap: &Heap, env: ValueId) -> Option<(f64, Option<ValueId>)> {
        let sym = match self {
            Self::Literal(v) => return Some((v, None)),
            Self::Variable(sym) => sym,
        };
        let (_, binding) = crate::env::lookup(heap, env, sym)?;
        if binding.active {
            return None;
        }
        match heap.object(binding.value)? {
            RObject::Promise { expr, value, .. } if *value == ValueId::UNBOUND => {
                Some((number(heap, *expr)?, Some(binding.value)))
            }
            RObject::Promise { value, .. } => Some((number(heap, *value)?, None)),
            _ => Some((number(heap, binding.value)?, None)),
        }
    }
}

fn number(heap: &Heap, expr: ValueId) -> Option<f64> {
    let slot = heap.get(expr)?;
    if slot.attrib != ValueId::NIL || slot.flags.s4() {
        return None;
    }
    match &slot.body {
        RObject::Real(v) if v.len() == 1 && v[0].is_finite() => Some(v[0]),
        _ => None,
    }
}

fn arithmetic(heap: &Heap, name: &str, args: ValueId) -> Option<Action> {
    let operator = match name {
        "+" => Arithmetic::Add,
        "-" => Arithmetic::Subtract,
        "*" => Arithmetic::Multiply,
        "/" => Arithmetic::Divide,
        _ => return None,
    };
    let cell = |id| match heap.object(id)? {
        RObject::Pairlist { car, cdr, tag } if *tag == ValueId::NIL => Some((*car, *cdr)),
        _ => None,
    };
    let (left, next) = cell(args)?;
    let (right, end) = cell(next)?;
    if end != ValueId::NIL {
        return None;
    }
    let (l, r) = (Operand::lower(heap, left)?, Operand::lower(heap, right)?);
    if let (Operand::Literal(l), Operand::Literal(r)) = (l, r) {
        let v = operator.apply(l, r);
        return v.is_finite().then_some(Action::Folded(operator, v));
    }
    Some(Action::Scalar(operator, l, r))
}

fn compile(heap: &Heap, names: &SymbolInterner, source: ValueId, block: bool) -> Instruction {
    let op = match heap.object(source) {
        Some(
            RObject::Logical(_)
            | RObject::Real(_)
            | RObject::Integer(_)
            | RObject::String(_)
            | RObject::Raw(_)
            | RObject::Complex(_),
        ) => Op::Constant,
        Some(RObject::Symbol { name, .. }) => Op::Variable(*name),
        Some(RObject::Language { car, cdr, .. }) => match heap.object(*car) {
            Some(RObject::Symbol { name, .. }) => {
                let (name, args) = (*name, *cdr);
                let label = names.symbol_name(name);
                let action = if block && label == "{" {
                    block_steps(heap, names, args).map(Action::Block)
                } else if label == "<-" {
                    scalar::Assignment::lower(heap, names, args).map(Action::Assign)
                } else {
                    arithmetic(heap, label, args).or_else(|| {
                        scalar::ResultExpression::lower(heap, names, source)
                            .map(Action::ScalarResult)
                    })
                };
                Op::Call {
                    name,
                    args,
                    action: action.unwrap_or(Action::Dispatch),
                }
            }
            _ => Op::Interpret,
        },
        _ => Op::Interpret,
    };
    Instruction { source, op }
}

fn block_steps(
    heap: &Heap,
    names: &SymbolInterner,
    mut args: ValueId,
) -> Option<Box<[Instruction]>> {
    let mut steps = Vec::new();
    while args != ValueId::NIL {
        let RObject::Pairlist { car, cdr, .. } = heap.object(args)? else {
            return None;
        };
        // A forwarded dots argument may expand to a different number of statements on each call.
        if steps.len() == MAX_BLOCK
            || matches!(heap.object(*car),Some(RObject::Symbol{name,..}) if names.symbol_name(*name)=="...")
        {
            return None;
        }
        steps.push(compile(heap, names, *car, false));
        args = *cdr;
    }
    Some(steps.into_boxed_slice())
}

pub(super) enum Trigger {
    Closure,
    Loop,
}

#[derive(Default)]
pub(super) struct LoopProgress {
    pub(super) completed: usize,
    pub(super) interrupt: Option<super::RSignal>,
}

pub(super) enum LoopValues<'a> {
    Integers(&'a [i32]),
    Reals(&'a [f64]),
}

pub(super) fn run_numeric_loop(
    instruction: &Instruction,
    heap: &mut Heap,
    names: &mut SymbolInterner,
    env: ValueId,
    counter: SymId,
    values: LoopValues<'_>,
) -> LoopProgress {
    let (instruction, brace) = match &instruction.op {
        Op::Call {
            name,
            action: Action::Block(steps),
            ..
        } => {
            let [step] = steps.as_ref() else {
                return LoopProgress::default();
            };
            (step, Some(*name))
        }
        _ => (instruction, None),
    };
    match &instruction.op {
        Op::Call {
            name,
            action: Action::Assign(assignment),
            ..
        } => scalar::integer_loop::run(assignment, heap, env, *name, brace, counter, values),
        Op::Call {
            action: Action::Dispatch,
            ..
        } => match values {
            LoopValues::Integers(v) => {
                scalar::replacement::run(instruction, heap, names, env, brace, counter, v)
            }
            LoopValues::Reals(_) => LoopProgress::default(),
        },
        _ => LoopProgress::default(),
    }
}

pub(super) fn program(
    heap: &mut Heap,
    names: &SymbolInterner,
    key: ValueId,
    body: ValueId,
    trigger: Trigger,
) -> Option<Rc<Instruction>> {
    let jit = &heap.eval.jit;
    if jit.disable_bytecode {
        return None;
    }
    // enableJIT(0) disables new compilation, not execution of imported code.
    // The enclosing activation roots key and its compiled-body association.
    if matches!(trigger, Trigger::Closure)
        && let Some(bytecode) = heap.compiled_body(key)
    {
        let index = key.slot_index().map(|slot| slot % CACHE_SLOTS);
        if let Some(code) = index
            .and_then(|i| jit.cache.get(i))
            .and_then(Option::as_ref)
            .filter(|e| e.key == key && e.body == body && e.bytecode == Some(bytecode))
            .and_then(|e| e.code.as_ref())
        {
            return Some(Rc::clone(code));
        }
        if let Some(code) = imported::lower(heap, bytecode, body) {
            let code = Rc::new(code);
            if let Some(i) = index {
                if heap.eval.jit.cache.is_empty() {
                    heap.eval.jit.cache.resize_with(CACHE_SLOTS, || None);
                }
                heap.eval.jit.cache[i] = Some(Entry {
                    key,
                    body,
                    bytecode: Some(bytecode),
                    code: Some(Rc::clone(&code)),
                });
            }
            return Some(code);
        }
    }
    let jit = &heap.eval.jit;
    if let Some(code) = jit.explicit.get(&key)
        && code.source == body
    {
        return Some(Rc::clone(code));
    }
    let index = key.slot_index()? % CACHE_SLOTS;
    let hit = jit
        .cache
        .get(index)
        .and_then(Option::as_ref)
        .filter(|e| e.key == key && e.body == body && e.bytecode.is_none());
    if let Some(code) = hit.and_then(|e| e.code.as_ref()) {
        return Some(Rc::clone(code));
    }
    let eager = match trigger {
        Trigger::Loop => {
            if !jit.compiles_loops() {
                return None;
            }
            true
        }
        Trigger::Closure => {
            if jit.level == 0 || (jit.level == 1 && hit.is_some()) {
                return None;
            }
            // Compile a large block at first use, small closures after reuse at levels 2 and 3.
            jit.level >= 2 && hit.is_some() || large_body(heap, names, body)
        }
    };
    let code = eager.then(|| Rc::new(compile(heap, names, body, true)));
    if heap.eval.jit.cache.is_empty() {
        heap.eval.jit.cache.resize_with(CACHE_SLOTS, || None)
    }
    heap.eval.jit.cache[index] = Some(Entry {
        key,
        body,
        bytecode: None,
        code: code.clone(),
    });
    code
}

// GNU eval.c's default JIT_score threshold. Saturating at the threshold
// bounds the first-call walk even for very long or deeply nested bodies.
fn large_body(heap: &Heap, names: &SymbolInterner, body: ValueId) -> bool {
    const THRESHOLD: usize = 50;
    fn score(
        heap: &Heap,
        names: &SymbolInterner,
        expr: ValueId,
        depth: usize,
        fuel: &mut usize,
    ) -> usize {
        if depth >= THRESHOLD || *fuel == 0 {
            return THRESHOLD;
        }
        *fuel -= 1;
        let Some(RObject::Language { car, cdr, .. }) = heap.object(expr) else {
            return 1;
        };
        let head = match heap.object(*car) {
            Some(RObject::Symbol { name, .. }) => names.symbol_name(*name),
            _ => "",
        };
        if matches!(head, "for" | "while" | "repeat") {
            return THRESHOLD;
        }
        let mut cursor = *cdr;
        let mut total = 1;
        if head == "if" {
            let mut branch_score = 1;
            for _ in 0..2 {
                let Some(RObject::Pairlist { car, cdr, .. }) = heap.object(cursor) else {
                    break;
                };
                branch_score = branch_score.max(score(heap, names, *car, depth + 1, fuel));
                cursor = *cdr;
            }
            return branch_score;
        }
        while total < THRESHOLD {
            let Some(RObject::Pairlist { car, cdr, .. }) = heap.object(cursor) else {
                break;
            };
            total += score(heap, names, *car, depth + 1, fuel);
            cursor = *cdr;
        }
        total.min(THRESHOLD)
    }
    let mut fuel = THRESHOLD * 4;
    score(heap, names, body, 0, &mut fuel) >= THRESHOLD
}

pub(super) fn execute(
    code: &Instruction,
    heap: &mut Heap,
    names: &mut SymbolInterner,
    env: ValueId,
) -> EvalResult {
    match &code.op {
        Op::MakeClosure(plan) => plan.execute(heap, names, env),
        Op::Loop(plan) => plan.execute(heap, names, env),
        Op::Block(block) => block.execute(heap, names, env, 1),
        Op::Subassign2(codelet) => codelet.execute(heap, names, env, code.source),
        Op::InvalidBytecode => {
            Err(EvalError::Condition("invalid byte code constant".into()).into())
        }
        Op::PoolConstant => {
            heap.eval.visible = true;
            heap.load_constant(names, code.source)
        }
        Op::Constant => {
            heap.eval.visible = true;
            Ok(code.source)
        }
        Op::Variable(name) => eval_symbol(heap, names, *name, env),
        Op::Interpret => eval_node(heap, names, code.source, env),
        Op::Call { name, args, action } => {
            let callee = resolve_call_head(heap, names, env, *name, code.source)?;
            let primitive = match heap.object(callee) {
                Some(RObject::Primitive(id)) => Some(*id),
                _ => None,
            };
            match action {
                Action::Promises(promises)
                    if !primitive.is_some_and(crate::primitive_ids::PrimitiveId::is_special) =>
                {
                    let roots = heap.eval.eval_roots.frame();
                    roots.protect(callee);
                    let actuals = imported::calls::arguments(
                        heap,
                        names,
                        env,
                        promises,
                        primitive.is_some_and(crate::primitive_ids::PrimitiveId::is_gnu_primitive),
                        code.source,
                    )?;
                    roots.protect(actuals);
                    call(heap, names, callee, actuals, env, code.source)
                }
                Action::Block(steps) if primitive == Some(ids::BRACE) => {
                    let roots = heap.eval.eval_roots.frame();
                    super::eval_block(
                        heap,
                        names,
                        code.source,
                        steps,
                        &roots,
                        |heap, names, step| eval_checked(heap, names, step.source, env, Some(step)),
                    )
                }
                Action::Folded(op, v) if Some(op.primitive()) == primitive => {
                    heap.eval.visible = true;
                    Ok(heap.alloc(RObject::Real(vec![*v])))
                }
                Action::Assign(assignment) if primitive == Some(ids::ASSIGN) => {
                    match assignment.execute(heap, env) {
                        Some(value) => Ok(value),
                        None => call(heap, names, callee, *args, env, code.source),
                    }
                }
                Action::Scalar(op, l, r)
                    if Some(op.primitive()) == primitive
                        && let (Some((lv, lp)), Some((rv, rp))) =
                            (l.read(heap, env), r.read(heap, env))
                        && let v = op.apply(lv, rv)
                        && v.is_finite() =>
                {
                    for promise in [lp, rp].into_iter().flatten() {
                        super::force_if_promise(heap, names, promise)?;
                    }
                    heap.eval.visible = true;
                    Ok(heap.alloc(RObject::Real(vec![v])))
                }
                Action::ScalarResult(expression) => match expression.execute(heap, env) {
                    Some(value) => Ok(value),
                    None => call(heap, names, callee, *args, env, code.source),
                },
                _ => call(heap, names, callee, *args, env, code.source),
            }
        }
    }
}

pub fn set_level(heap: &mut Heap, level: i32) -> i32 {
    let old = heap.eval.jit.level;
    if level >= 0 {
        heap.eval.jit.level = level
    }
    old
}

pub fn set_compile_packages(heap: &mut Heap, enabled: i32) -> i32 {
    std::mem::replace(&mut heap.eval.jit.compile_packages, enabled)
}

pub(crate) fn compile_packages(heap: &Heap) -> bool {
    heap.eval.jit.compile_packages != 0 && !heap.eval.jit.disable_bytecode
}

pub fn compile_function(heap: &mut Heap, names: &mut SymbolInterner, f: ValueId) -> EvalResult {
    compile_function_with_options(heap, names, f, 2)
}

pub fn compile_function_with_options(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    f: ValueId,
    optimize: i32,
) -> EvalResult {
    let Some(slot) = heap.get(f) else {
        return Err(EvalError::TypeError("first argument must be a function").into());
    };
    let RObject::Closure { formals, body, env } = slot.body else {
        return if matches!(slot.body, RObject::Primitive(_)) {
            Ok(f)
        } else {
            Err(EvalError::TypeError("first argument must be a function").into())
        };
    };
    let attrib = slot.attrib;
    let s4 = slot.flags.s4();
    let roots = heap.eval.eval_roots.frame();
    roots.protect(f);
    let copy = roots.protect(heap.alloc(RObject::Closure { formals, body, env }));
    if let Some(slot) = heap.get_mut(copy) {
        slot.attrib = attrib;
        slot.flags.set_s4(s4);
    }
    let srcref = compiler::source_reference(heap, names, f);
    if let Some(bytecode) = compile_with_srcref(heap, names, body, env, formals, optimize, srcref)?
    {
        heap.register_compiled_body(copy, bytecode);
    }
    let code = Rc::new(compile(heap, names, body, true));
    heap.eval.jit.explicit.insert(copy, code);
    Ok(copy)
}

// Dropping a compiled closure also releases its instruction storage. The
// program only borrows handles from its source, which the closure traces.
pub(crate) fn after_sweep(heap: &mut Heap) {
    let mut explicit = std::mem::take(&mut heap.eval.jit.explicit);
    explicit.retain(|id, _| heap.get(*id).is_some());
    heap.eval.jit.explicit = explicit;
    let mut cache = std::mem::take(&mut heap.eval.jit.cache);
    for slot in &mut cache {
        if slot.as_ref().is_some_and(|entry| {
            heap.get(entry.key).is_none()
                || entry
                    .bytecode
                    .is_some_and(|bc| heap.compiled_body(entry.key) != Some(bc))
        }) {
            *slot = None;
        }
    }
    heap.eval.jit.cache = cache;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{env, parser::parse_native_expressions};

    #[test]
    fn env_lookup_controls_jit_settings() {
        let defaults = Jit::from_env_lookup(|_| None);
        assert_eq!(defaults.level, 3);
        assert_eq!(defaults.compile_packages, 0);
        assert!(!defaults.disable_bytecode);

        let configured = Jit::from_env_lookup(|name| match name {
            "R_ENABLE_JIT" => Some("1".to_owned()),
            "_R_COMPILE_PKGS_" => Some("2".to_owned()),
            "R_DISABLE_BYTECODE" => Some("1".to_owned()),
            _ => None,
        });
        assert_eq!(configured.level, 1);
        assert_eq!(configured.compile_packages, 1);
        assert!(configured.disable_bytecode);

        let out_of_range = |name: &str| (name == "R_ENABLE_JIT").then(|| "9".to_owned());
        assert_eq!(Jit::from_env_lookup(out_of_range).level, 3);
    }

    #[test]
    fn automatic_compilation_respects_each_level() {
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        let exprs = parse_native_expressions(
            "1 + 2; for (i in 1:3) { i }; x * 2; x - 1",
            &mut heap,
            &mut names,
        )
        .unwrap();
        let [small, large, hot, iteration] = exprs[..] else {
            panic!("expected four expressions")
        };

        set_level(&mut heap, 0);
        assert!(program(&mut heap, &names, large, large, Trigger::Closure).is_none());
        set_level(&mut heap, 1);
        assert!(program(&mut heap, &names, large, large, Trigger::Closure).is_some());
        for _ in 0..2 {
            assert!(program(&mut heap, &names, small, small, Trigger::Closure).is_none());
        }
        set_level(&mut heap, 2);
        assert!(program(&mut heap, &names, hot, hot, Trigger::Closure).is_none());
        assert!(program(&mut heap, &names, hot, hot, Trigger::Closure).is_some());
        assert!(program(&mut heap, &names, iteration, iteration, Trigger::Loop).is_none());
        set_level(&mut heap, 3);
        assert!(program(&mut heap, &names, iteration, iteration, Trigger::Loop).is_some());
    }

    #[test]
    fn hot_scalar_code_evaluates_without_an_interpreter_primitive_dispatcher() {
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        let frame = env::new_environment(&mut heap, ValueId::EMPTY_ENV);
        let mul = heap.alloc(RObject::Primitive(ids::MUL));
        env::define(&mut heap, frame, names.intern_symbol("*"), mul).unwrap();
        let arg = heap.alloc(RObject::Real(vec![4.]));
        env::define(&mut heap, frame, names.intern_symbol("x"), arg).unwrap();
        let expr = parse_native_expressions("x * 2", &mut heap, &mut names).unwrap()[0];
        set_level(&mut heap, 2);
        assert!(program(&mut heap, &names, expr, expr, Trigger::Closure).is_none());
        let code = program(&mut heap, &names, expr, expr, Trigger::Closure).unwrap();
        assert!(matches!(
            code.op,
            Op::Call {
                action: Action::Scalar(..),
                ..
            }
        ));
        let answer = eval_checked(&mut heap, &mut names, expr, frame, Some(&code)).unwrap();
        assert_eq!(number(&heap, answer), Some(8.0));
        assert!(super::super::eval(&mut heap, &mut names, expr, frame).is_err());
    }

    #[test]
    fn nested_scalar_result_uses_compiled_arithmetic() {
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        let frame = env::new_environment(&mut heap, ValueId::EMPTY_ENV);
        for (name, id) in [("*", ids::MUL), ("+", ids::ADD)] {
            let function = heap.alloc(RObject::Primitive(id));
            env::define(&mut heap, frame, names.intern_symbol(name), function).unwrap();
        }
        let x = heap.alloc(RObject::Integer(vec![4]));
        let x = heap.alloc(RObject::Promise {
            expr: x,
            env: frame,
            value: x,
        });
        env::define(&mut heap, frame, names.intern_symbol("x"), x).unwrap();
        let expr = parse_native_expressions("x * x + 1L", &mut heap, &mut names).unwrap()[0];
        let code = compile(&heap, &names, expr, false);
        let answer = eval_checked(&mut heap, &mut names, expr, frame, Some(&code)).unwrap();
        assert!(matches!(heap.object(answer), Some(RObject::Integer(v)) if v == &[17]));
        assert!(heap.eval.visible);
    }

    #[test]
    fn compiled_scalar_assignment_evaluates_nested_arithmetic() {
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        let frame = env::new_environment(&mut heap, ValueId::EMPTY_ENV);
        for (name, id) in [
            ("<-", ids::ASSIGN),
            ("+", ids::ADD),
            ("(", ids::PAREN),
            ("%%", ids::MOD),
        ] {
            let function = heap.alloc(RObject::Primitive(id));
            env::define(&mut heap, frame, names.intern_symbol(name), function).unwrap();
        }
        let total = names.intern_symbol("total");
        let initial = heap.alloc(RObject::Real(vec![5.0]));
        env::define(&mut heap, frame, total, initial).unwrap();
        let i = heap.alloc(RObject::Integer(vec![29]));
        env::define(&mut heap, frame, names.intern_symbol("i"), i).unwrap();
        let expr = parse_native_expressions("total <- total + (i %% 13L)", &mut heap, &mut names)
            .unwrap()[0];

        let code = compile(&heap, &names, expr, false);
        let answer = eval_checked(&mut heap, &mut names, expr, frame, Some(&code)).unwrap();
        assert_eq!(number(&heap, answer), Some(8.0));
        assert_eq!(
            env::lookup_in_frame(&heap, frame, total).unwrap().value,
            answer
        );
        assert!(!heap.eval.visible);

        let counter = names.intern_symbol("i");
        let values = [29, 30, crate::object::NA_INTEGER, 31];
        let progress = run_numeric_loop(
            &code,
            &mut heap,
            &mut names,
            frame,
            counter,
            super::LoopValues::Integers(&values),
        );
        assert_eq!(progress.completed, 2);
        assert!(progress.interrupt.is_none());
        let counter_value = env::lookup_in_frame(&heap, frame, counter).unwrap().value;
        assert!(matches!(heap.object(counter_value), Some(RObject::Integer(v)) if v == &[30]));
        let answer = env::lookup_in_frame(&heap, frame, total).unwrap().value;
        assert_eq!(number(&heap, answer), Some(15.0));

        heap.limits.node_cap = Some(heap.live_count() + 2);
        assert_eq!(
            run_numeric_loop(
                &code,
                &mut heap,
                &mut names,
                frame,
                counter,
                super::LoopValues::Integers(&values)
            )
            .completed,
            0
        );
        heap.limits.node_cap = None;
        let cancellation = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        heap.limits.cancellation = Some(cancellation.clone());
        let progress = run_numeric_loop(
            &code,
            &mut heap,
            &mut names,
            frame,
            counter,
            super::LoopValues::Integers(&values),
        );
        cancellation.store(false, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(progress.completed, 0);
        assert!(matches!(
            progress.interrupt,
            Some(crate::eval::RSignal::Error(err))
                if matches!(err.as_ref(), EvalError::Condition(message) if message == "operation cancelled")
        ));

        // Four nested RHS nodes cannot run under a three-frame budget.
        // The fallback needs a dispatcher and must leave the binding alone.
        heap.limits.max_eval_depth = 3;
        assert!(eval_checked(&mut heap, &mut names, expr, frame, Some(&code)).is_err());
        assert_eq!(
            env::lookup_in_frame(&heap, frame, total).unwrap().value,
            answer
        );
    }
}
