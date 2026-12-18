//! Bounded GNU v12 code generation. Plan the complete expression before
//! allocating bytecode. Limit nesting, total visited nodes (including
//! shared edges), and arguments per call independently. Unsupported or
//! cyclic trees keep the normal source evaluator.
use super::leaf::{finish, load_op};
use super::{EvalError, Heap, RObject, SymbolInterner, ValueId};
use crate::intern::SymId;
use crate::object::NA_INTEGER;
use crate::primitive_ids as ids;

struct Argument {
    value: ValueId,
    tag: ValueId,
    kind: Operand,
}

enum Operand {
    Missing,
    Dots,
    Leaf(i32),
    Call(Box<Plan>),
}

#[derive(Clone, Copy)]
enum Inline {
    Block,
    If,
    For,
    While,
    Repeat,
    Break,
    Next,
    Return,
    ShortAnd,
    ShortOr,
    Paren,
    GuardedUnary(i32),
    GuardedPred(i32),
    Opcode(i32),
}

struct Plan {
    source: ValueId,
    fun: ValueId,
    args: Vec<Argument>,
    op: Option<Inline>,
    optimize: i32,
}

struct Planner<'a> {
    heap: &'a Heap,
    names: &'a SymbolInterner,
    env: ValueId,
    scopes: Vec<ValueId>,
    remaining: usize,
    local: Vec<SymId>,
    inlined: Vec<SymId>,
    control: bool,
    dynamic: bool,
    loop_depth: usize,
    optimize: i32,
}

impl Planner<'_> {
    fn call(&mut self, source: ValueId, depth: usize) -> Option<Plan> {
        if depth >= 24 {
            return None;
        }
        let &RObject::Language {
            car: fun,
            cdr: mut cell,
            ..
        } = self.heap.object(source)?
        else {
            return None;
        };
        let &RObject::Symbol { name, .. } = self.heap.object(fun)? else {
            return None;
        };
        let label = self.names.symbol_name(name);
        if matches!(label, "browser" | "...") {
            return None;
        }
        if matches!(label, "break" | "next") && (self.loop_depth == 0 || self.optimize < 2) {
            return None;
        }
        if label == "repeat" && self.optimize < 2 {
            return None;
        }
        let binds = matches!(label, "<-" | "=" | "<<-" | "for");
        self.control |= matches!(label, "{" | "while" | "for" | "repeat" | "if");
        self.dynamic |= matches!(label, "eval" | "evalq" | "source");
        let closure = label == "function";
        let is_loop = matches!(label, "for" | "while" | "repeat");
        let max_args = if label == "{" { 32 } else { 8 };
        let mut args = Vec::new();
        while cell != ValueId::NIL {
            if args.len() == max_args {
                return None;
            }
            self.remaining = self.remaining.checked_sub(1)?;
            let &RObject::Pairlist {
                car: value,
                cdr,
                tag,
            } = self.heap.object(cell)?
            else {
                return None;
            };
            let entered_loop_body = (label == "for" && args.len() == 2)
                || (label == "while" && args.len() == 1)
                || (label == "repeat" && args.is_empty());
            let saved_loop_depth = self.loop_depth;
            if closure && args.len() == 1 {
                self.loop_depth = 0;
            } else if entered_loop_body && is_loop {
                self.loop_depth += 1;
            }
            let kind = if closure && args.is_empty() {
                self.scopes.push(value);
                if value == ValueId::NIL {
                    Operand::Leaf(17)
                } else if matches!(self.heap.object(value), Some(RObject::Pairlist { .. })) {
                    Operand::Leaf(16)
                } else {
                    self.loop_depth = saved_loop_depth;
                    return None;
                }
            } else if value == ValueId::MISSING {
                Operand::Missing
            } else if matches!(self.heap.object(value), Some(RObject::Symbol { name, .. }) if self.names.symbol_name(*name) == "...")
            {
                Operand::Dots
            } else if let Some(op) = load_op(self.heap, self.names, value) {
                Operand::Leaf(op)
            } else {
                let Some(sub) = self.call(value, depth + 1) else {
                    self.loop_depth = saved_loop_depth;
                    return None;
                };
                Operand::Call(Box::new(sub))
            };
            self.loop_depth = saved_loop_depth;
            args.push(Argument { value, tag, kind });
            cell = cdr;
        }
        if closure {
            self.scopes.pop();
            if args.len() != 3
                || (args[2].value != ValueId::NIL
                    && !matches!(self.heap.object(args[2].value), Some(RObject::Integer(_))))
            {
                return None;
            }
        }
        // DOMISSING and DODOTS only have meaning inside an argument frame.
        // In particular, never inline an assignment or arithmetic operator
        // on the assumption that ... contributes one stack operand.
        let frame_only = args
            .iter()
            .any(|arg| matches!(arg.kind, Operand::Missing | Operand::Dots));
        if frame_only
            && (closure
                || binds
                || matches!(
                    label,
                    "{" | "while" | "repeat" | "if" | "&&" | "||" | "(" | "return"
                ))
        {
            return None;
        }
        let op =
            if !frame_only && self.optimize > 0 && args.iter().all(|arg| arg.tag == ValueId::NIL) {
                operator(
                    self.heap,
                    self.env,
                    &self.scopes,
                    name,
                    args.len(),
                    self.optimize,
                )
                .filter(|op| {
                    !matches!(op, Inline::Opcode(22 | 95) | Inline::For)
                        || matches!(args[0].kind, Operand::Leaf(20))
                })
            } else {
                None
            };
        if op.is_some() {
            self.inlined.push(name);
        }
        if binds
            && let Some(arg) = args.first()
            && let Some(RObject::Symbol { name, .. }) = self.heap.object(arg.value)
        {
            self.local.push(*name);
        }
        Some(Plan {
            source,
            fun,
            args,
            op,
            optimize: self.optimize,
        })
    }
}

// A formal shadows the operator even when it has a default. Never force
// a promise or invoke an active binding to decide whether to specialize.
fn operator(
    heap: &Heap,
    env: ValueId,
    scopes: &[ValueId],
    head: SymId,
    arity: usize,
    optimize: i32,
) -> Option<Inline> {
    for &scope in scopes {
        let mut formals = scope;
        for _ in 0..super::MAX_BLOCK {
            if formals == ValueId::NIL {
                break;
            }
            let &RObject::Pairlist { tag, cdr, .. } = heap.object(formals)? else {
                return None;
            };
            if matches!(heap.object(tag), Some(RObject::Symbol { name, .. }) if *name == head) {
                return None;
            }
            formals = cdr;
        }
        if formals != ValueId::NIL {
            return None;
        }
    }
    let (frame, binding) = crate::env::lookup(heap, env, head)?;
    if binding.active
        || (Some(frame) != heap.packages.base_env_id
            && Some(frame) != heap.packages.base_namespace_id)
    {
        return None;
    }
    let &RObject::Primitive(op) = heap.object(binding.value)? else {
        return None;
    };
    Some(Inline::Opcode(match (op, arity) {
        (ids::BRACE, _) => return Some(Inline::Block),
        (ids::IF, 2 | 3) => return Some(Inline::If),
        (ids::FOR, 3) => return Some(Inline::For),
        (ids::WHILE, 2) => return Some(Inline::While),
        (ids::REPEAT, 1) if optimize >= 2 => return Some(Inline::Repeat),
        (ids::BREAK, 0) if optimize >= 2 => return Some(Inline::Break),
        (ids::NEXT, 0) if optimize >= 2 => return Some(Inline::Next),
        (ids::RETURN, 0 | 1) if optimize >= 2 => return Some(Inline::Return),
        (ids::SHORT_AND, 2) => return Some(Inline::ShortAnd),
        (ids::SHORT_OR, 2) => return Some(Inline::ShortOr),
        (ids::PAREN, 1) => return Some(Inline::Paren),
        (ids::SQRT, 1) => return Some(Inline::GuardedUnary(49)),
        (ids::EXP, 1) => return Some(Inline::GuardedUnary(50)),
        (ids::SEQ_ALONG, 1) => return Some(Inline::GuardedUnary(121)),
        (ids::SEQ_LEN, 1) => return Some(Inline::GuardedUnary(122)),
        (ids::IS_NULL, 1) => return Some(Inline::GuardedPred(75)),
        (ids::IS_LOGICAL_FN, 1) => return Some(Inline::GuardedPred(76)),
        (ids::IS_INTEGER_FN, 1) => return Some(Inline::GuardedPred(77)),
        (ids::IS_DOUBLE_FN, 1) => return Some(Inline::GuardedPred(78)),
        (ids::IS_COMPLEX, 1) => return Some(Inline::GuardedPred(79)),
        (ids::IS_CHARACTER_FN, 1) => return Some(Inline::GuardedPred(80)),
        (ids::IS_SYMBOL, 1) => return Some(Inline::GuardedPred(81)),
        (ids::IS_OBJECT, 1) => return Some(Inline::GuardedPred(82)),
        (ids::COLON, 2) => 120,
        (ids::ASSIGN, 2) => 22,
        (ids::SUPERASSIGN, 2) => 95,
        (ids::FUNCTION, 3) => 41,
        (ids::SUB, 1) => 42,
        (ids::ADD, 1) => 43,
        (ids::ADD, 2) => 44,
        (ids::SUB, 2) => 45,
        (ids::MUL, 2) => 46,
        (ids::DIV, 2) => 47,
        (ids::POW, 2) => 48,
        (ids::EQ, 2) => 51,
        (ids::NE, 2) => 52,
        (ids::LT, 2) => 53,
        (ids::LE, 2) => 54,
        (ids::GE, 2) => 55,
        (ids::GT, 2) => 56,
        (ids::AND, 2) => 57,
        (ids::OR, 2) => 58,
        (ids::NOT, 1) => 59,
        _ => return None,
    }))
}

// Folding must not call R code or move warnings from evaluation to
// compilation. Restrict it to unclassed finite scalar literals, and
// decline integer overflow rather than turning it into a constant NA.
#[derive(Clone, Copy)]
enum Number {
    Integer(i32),
    Real(f64),
}

impl Number {
    fn read(heap: &Heap, value: ValueId) -> Option<Self> {
        let slot = heap.get(value)?;
        if slot.attrib != ValueId::NIL || slot.flags.s4 {
            return None;
        }
        match &slot.body {
            RObject::Integer(x) if x.len() == 1 && x[0] != NA_INTEGER => Some(Self::Integer(x[0])),
            RObject::Real(x) if x.len() == 1 && x[0].is_finite() => Some(Self::Real(x[0])),
            _ => None,
        }
    }
    fn real(self) -> f64 {
        match self {
            Self::Integer(i) => f64::from(i),
            Self::Real(x) => x,
        }
    }
}

fn fold(heap: &Heap, op: i32, args: &[Argument]) -> Option<RObject> {
    use Number::Integer;
    let a = Number::read(heap, args.first()?.value)?;
    if matches!(op, 42 | 43) {
        let negative = op == 42;
        return Some(match a {
            Integer(x) => RObject::Integer(vec![if negative { -x } else { x }]),
            Number::Real(x) => RObject::Real(vec![if negative { -x } else { x }]),
        });
    }
    let b = Number::read(heap, args.get(1)?.value)?;
    if let (Integer(x), Integer(y), 44..=46) = (a, b, op) {
        let answer = match op {
            44 => x.checked_add(y),
            45 => x.checked_sub(y),
            _ => x.checked_mul(y),
        }?;
        return (answer != NA_INTEGER).then(|| RObject::Integer(vec![answer]));
    }
    let (x, y) = (a.real(), b.real());
    let value = match op {
        44 => x + y,
        45 => x - y,
        46 => x * y,
        47 => x / y,
        51..=56 => {
            let result = match op {
                51 => x == y,
                52 => x != y,
                53 => x < y,
                54 => x <= y,
                55 => x >= y,
                _ => x > y,
            };
            return Some(RObject::Logical(vec![i32::from(result)]));
        }
        _ => return None,
    };
    value.is_finite().then(|| RObject::Real(vec![value]))
}

struct LoopPatch {
    next_patches: Vec<usize>,
    break_patches: Vec<usize>,
}

struct Code {
    words: Vec<i32>,
    positions: Vec<i32>,
    constants: Vec<ValueId>,
    srcref: ValueId,
    srcrefs: Option<Vec<i32>>,
    loops: Vec<LoopPatch>,
    ended_with_return: bool,
}

impl Code {
    fn new(source: ValueId, srcref: ValueId) -> Self {
        Self {
            words: vec![crate::gnuser::GNU_BC_VERSION],
            positions: vec![NA_INTEGER],
            constants: vec![source],
            srcref,
            srcrefs: (srcref != ValueId::NIL).then(|| vec![NA_INTEGER]),
            loops: Vec::new(),
            ended_with_return: false,
        }
    }
    fn emit(&mut self, location: i32, words: &[i32]) {
        // putcode interns each statement's location after its operands.
        if let Some(refs) = self.srcrefs.as_mut() {
            let index = if let Some(i) = self.constants.iter().position(|&v| v == self.srcref) {
                i
            } else {
                self.constants.push(self.srcref);
                self.constants.len() - 1
            };
            refs.resize(self.words.len() + words.len(), index as i32);
        }
        self.words.extend_from_slice(words);
        self.positions.resize(self.words.len(), location);
    }
    fn put(&mut self, heap: &Heap, value: ValueId) -> i32 {
        let same = |&previous: &ValueId| {
            if previous == value {
                return true;
            }
            match (heap.object(previous), heap.object(value)) {
                (Some(RObject::Symbol { name: a, .. }), Some(RObject::Symbol { name: b, .. })) => {
                    a == b
                }
                _ => match (Number::read(heap, previous), Number::read(heap, value)) {
                    (Some(Number::Integer(x)), Some(Number::Integer(y))) => x == y,
                    (Some(Number::Real(x)), Some(Number::Real(y))) => x.to_bits() == y.to_bits(),
                    _ => false,
                },
            }
        };
        if let Some(index) = self.constants.iter().position(same) {
            return index as i32;
        }
        self.constants.push(value);
        self.constants.len() as i32 - 1
    }
    fn leaf(&mut self, heap: &Heap, value: ValueId, op: i32, location: ValueId) -> i32 {
        let index = self.put(heap, value);
        let loc = self.put(heap, location);
        if matches!(op, 16 | 20) {
            self.emit(loc, &[op, index]);
        } else {
            self.emit(loc, &[op]);
        }
        self.ended_with_return = false;
        loc
    }

    fn nested(
        &self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        arg: &Argument,
        parent: ValueId,
    ) -> Result<ValueId, EvalError> {
        let mut code = Self::new(arg.value, self.srcref);
        // A simple promise reports the enclosing call. A nested call
        // supplies its own location unless folded into a literal.
        let loc = match &arg.kind {
            Operand::Missing | Operand::Dots => {
                return Err(EvalError::TypeError("invalid promise operand"));
            }
            Operand::Leaf(op) => code.leaf(heap, arg.value, *op, parent),
            Operand::Call(plan) => code.expression(heap, names, plan, parent, true)?,
        };
        if !code.ended_with_return {
            code.emit(loc, &[1]);
        }
        finish(
            heap,
            names,
            code.words,
            code.positions,
            code.constants,
            code.srcrefs,
        )
    }

    fn operand(
        &mut self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        arg: &Argument,
        tail: bool,
    ) -> Result<i32, EvalError> {
        match &arg.kind {
            Operand::Missing | Operand::Dots => Err(EvalError::TypeError("invalid inline operand")),
            Operand::Leaf(load) => Ok(self.leaf(heap, arg.value, *load, arg.value)),
            Operand::Call(plan) => self.expression(heap, names, plan, arg.value, tail),
        }
    }

    fn block(
        &mut self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        plan: &Plan,
        tail: bool,
    ) -> Result<i32, EvalError> {
        if plan.args.is_empty() {
            return Ok(self.leaf(heap, ValueId::NIL, 17, ValueId::NIL));
        }
        let mut loc = 0;
        for (index, arg) in plan.args.iter().enumerate() {
            let last = index + 1 == plan.args.len();
            if self.srcrefs.is_some() {
                // The first block reference belongs to the opening brace.
                self.srcref = reference_at(heap, names, plan.source, index + 1);
            }
            loc = self.operand(heap, names, arg, last && tail)?;
            if !last {
                // cmp.R restores the surrounding statement before POP.
                // A nested block can have a different last expression.
                let stmt = self.put(heap, arg.value);
                self.emit(stmt, &[4]);
                self.ended_with_return = false;
            }
        }
        Ok(loc)
    }

    fn if_body(
        &mut self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        plan: &Plan,
        tail: bool,
    ) -> Result<i32, EvalError> {
        self.operand(heap, names, &plan.args[0], false)?;
        let loc = self.put(heap, plan.source);
        self.emit(loc, &[3, loc, 0]); // BRIFNOT
        let else_patch = self.words.len() - 1;
        let then_loc = self.operand(heap, names, &plan.args[1], tail)?;
        if tail {
            if !self.ended_with_return {
                self.emit(then_loc, &[1]); // RETURN
            }
            self.words[else_patch] = self.words.len() as i32;
            self.ended_with_return = false;
            if let Some(else_arg) = plan.args.get(2) {
                let else_loc = self.operand(heap, names, else_arg, true)?;
                if !self.ended_with_return {
                    self.emit(else_loc, &[1]); // RETURN
                }
            } else {
                self.emit(loc, &[17, 15, 1]); // LDNULL, INVISIBLE, RETURN
            }
            self.ended_with_return = true;
            return Ok(loc);
        }
        self.emit(loc, &[2, 0]); // GOTO end
        let end_patch = self.words.len() - 1;
        self.words[else_patch] = self.words.len() as i32;
        self.ended_with_return = false;
        if let Some(else_arg) = plan.args.get(2) {
            self.operand(heap, names, else_arg, false)?;
        } else {
            self.emit(loc, &[17]); // LDNULL
        }
        self.words[end_patch] = self.words.len() as i32;
        self.ended_with_return = false;
        Ok(loc)
    }

    fn loop_body(
        &mut self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        plan: &Plan,
        tail: bool,
    ) -> Result<i32, EvalError> {
        let loc = match plan.op {
            Some(Inline::For) => {
                self.operand(heap, names, &plan.args[1], false)?;
                let counter = self.put(heap, plan.args[0].value);
                let loc = self.put(heap, plan.source);
                self.emit(loc, &[11, loc, counter, 0]); // STARTFOR jumps to STEPFOR.
                let body = self.words.len();
                self.loops.push(LoopPatch {
                    next_patches: Vec::new(),
                    break_patches: Vec::new(),
                });
                self.operand(heap, names, &plan.args[2], false)?;
                let patch = self.loops.pop().unwrap();
                self.emit(loc, &[4]);
                let step_pc = self.words.len() as i32;
                self.words[body - 1] = step_pc;
                self.emit(loc, &[12, body as i32, 13]); // STEPFOR, ENDFOR
                let endfor_pc = step_pc + 2;
                for idx in patch.next_patches {
                    self.words[idx] = step_pc;
                }
                for idx in patch.break_patches {
                    self.words[idx] = endfor_pc;
                }
                loc
            }
            Some(Inline::While) => {
                let test = self.words.len();
                self.operand(heap, names, &plan.args[0], false)?;
                let loc = self.put(heap, plan.source);
                self.emit(loc, &[3, loc, 0]); // BRIFNOT skips the back edge.
                let exit = self.words.len() - 1;
                self.loops.push(LoopPatch {
                    next_patches: Vec::new(),
                    break_patches: Vec::new(),
                });
                self.operand(heap, names, &plan.args[1], false)?;
                let patch = self.loops.pop().unwrap();
                self.emit(loc, &[4, 2, test as i32]); // POP, GOTO
                let exit_pc = self.words.len() as i32;
                self.words[exit] = exit_pc;
                for idx in patch.next_patches {
                    self.words[idx] = test as i32;
                }
                for idx in patch.break_patches {
                    self.words[idx] = exit_pc;
                }
                self.emit(loc, &[17]); // LDNULL
                loc
            }
            _ => {
                let start = self.words.len();
                let loc = self.put(heap, plan.source);
                self.loops.push(LoopPatch {
                    next_patches: Vec::new(),
                    break_patches: Vec::new(),
                });
                self.operand(heap, names, &plan.args[0], false)?;
                let patch = self.loops.pop().unwrap();
                self.emit(loc, &[4, 2, start as i32]); // POP, GOTO start
                let exit_pc = self.words.len() as i32;
                for idx in patch.next_patches {
                    self.words[idx] = start as i32;
                }
                for idx in patch.break_patches {
                    self.words[idx] = exit_pc;
                }
                self.emit(loc, &[17]); // LDNULL
                loc
            }
        };
        if tail {
            self.emit(loc, &[15]);
        } // INVISIBLE
        self.ended_with_return = false;
        Ok(loc)
    }

    fn expression(
        &mut self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        plan: &Plan,
        location: ValueId,
        tail: bool,
    ) -> Result<i32, EvalError> {
        // GNU cmpCall uses the call's own location (including the opening
        // brace) for call instructions and the return after a BASEGUARD.
        // Preserve the surrounding statement for POP or further operands.
        let outer = self.srcref;
        if self.srcrefs.is_some() {
            let first = source_reference(heap, names, plan.source);
            if first != ValueId::NIL {
                self.srcref = first;
            }
        }
        let call_ref = self.srcref;
        let loc = self.emit_expression(heap, names, plan, location, tail)?;
        if !tail {
            self.srcref = outer;
        } else if plan.optimize == 1 && plan.op.is_some() {
            self.srcref = call_ref;
        }
        Ok(loc)
    }

    fn emit_expression(
        &mut self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        plan: &Plan,
        location: ValueId,
        tail: bool,
    ) -> Result<i32, EvalError> {
        let Some(op) = plan.op else {
            return self.call(heap, names, plan);
        };
        if plan.optimize >= 2
            && let Inline::Opcode(op) = op
            && let Some(result) = fold(heap, op, &plan.args)
        {
            if let RObject::Logical(value) = result {
                let loc = self.put(heap, location);
                self.emit(loc, &[if value[0] == 1 { 18 } else { 19 }]);
                self.ended_with_return = false;
                return Ok(loc);
            }
            let folded = heap.alloc(result);
            return Ok(self.leaf(heap, folded, 16, location));
        }
        if plan.optimize >= 2
            && matches!(op, Inline::Opcode(120))
            && let Some(seq) = short_range(heap, &plan.args)
        {
            let range = heap.alloc_integer_sequence(seq)?;
            return Ok(self.leaf(heap, range, 16, location));
        }
        let needs_guard = plan.optimize == 1
            || (plan.optimize == 2
                && matches!(op, Inline::GuardedUnary(_) | Inline::GuardedPred(_)));
        let guard = if needs_guard {
            let loc = self.put(heap, plan.source);
            self.emit(loc, &[123, loc, 0]); // BASEGUARD jumps past this expression.
            Some((self.words.len() - 1, loc))
        } else {
            None
        };
        let tail = tail && guard.is_none();
        let loc = match op {
            Inline::Block => self.block(heap, names, plan, tail)?,
            Inline::If => self.if_body(heap, names, plan, tail)?,
            Inline::For | Inline::While | Inline::Repeat => {
                self.loop_body(heap, names, plan, tail)?
            }
            Inline::Break => {
                let loc = self.put(heap, plan.source);
                self.emit(loc, &[2, 0]); // GOTO break
                let patch_idx = self.words.len() - 1;
                if let Some(current) = self.loops.last_mut() {
                    current.break_patches.push(patch_idx);
                }
                self.ended_with_return = false;
                loc
            }
            Inline::Next => {
                let loc = self.put(heap, plan.source);
                self.emit(loc, &[2, 0]); // GOTO next
                let patch_idx = self.words.len() - 1;
                if let Some(current) = self.loops.last_mut() {
                    current.next_patches.push(patch_idx);
                }
                self.ended_with_return = false;
                loc
            }
            Inline::Return => {
                if let Some(arg) = plan.args.first() {
                    self.operand(heap, names, arg, false)?;
                } else {
                    let loc = self.put(heap, plan.source);
                    self.emit(loc, &[17]); // LDNULL
                }
                let loc = self.put(heap, plan.source);
                self.emit(loc, &[1]); // RETURN
                self.ended_with_return = true;
                loc
            }
            Inline::ShortAnd | Inline::ShortOr => {
                let (op1, op2) = if matches!(op, Inline::ShortAnd) {
                    (88, 89)
                } else {
                    (90, 91)
                };
                self.operand(heap, names, &plan.args[0], false)?;
                let loc = self.put(heap, plan.source);
                self.emit(loc, &[op1, loc, 0]); // AND1ST / OR1ST
                let skip_patch = self.words.len() - 1;
                self.operand(heap, names, &plan.args[1], false)?;
                self.emit(loc, &[op2, loc]); // AND2ND / OR2ND
                self.words[skip_patch] = self.words.len() as i32;
                self.ended_with_return = false;
                loc
            }
            Inline::Paren => {
                self.operand(heap, names, &plan.args[0], false)?;
                let loc = self.put(heap, plan.source);
                if tail {
                    self.emit(loc, &[94]); // VISIBLE
                }
                self.ended_with_return = false;
                loc
            }
            Inline::GuardedUnary(opcode) => {
                self.operand(heap, names, &plan.args[0], false)?;
                let loc = self.put(heap, plan.source);
                self.emit(loc, &[opcode, loc]);
                self.ended_with_return = false;
                loc
            }
            Inline::GuardedPred(opcode) => {
                self.operand(heap, names, &plan.args[0], false)?;
                let loc = self.put(heap, plan.source);
                self.emit(loc, &[opcode]);
                self.ended_with_return = false;
                loc
            }
            Inline::Opcode(41) => {
                let body = self.nested(heap, names, &plan.args[1], plan.source)?;
                let parts = heap.alloc(RObject::List(vec![
                    plan.args[0].value,
                    body,
                    plan.args[2].value,
                ]));
                let index = self.put(heap, parts);
                let loc = self.put(heap, plan.source);
                self.emit(loc, &[41, index]); // MAKECLOSURE
                self.ended_with_return = false;
                loc
            }
            Inline::Opcode(op) => {
                let assign = matches!(op, 22 | 95);
                for arg in &plan.args[usize::from(assign)..] {
                    self.operand(heap, names, arg, false)?;
                }
                let target = assign.then(|| self.put(heap, plan.args[0].value));
                let loc = self.put(heap, plan.source);
                self.emit(loc, &[op, target.unwrap_or(loc)]);
                if assign && tail {
                    self.emit(loc, &[15]); // INVISIBLE
                }
                self.ended_with_return = false;
                loc
            }
        };
        if let Some((index, guard_loc)) = guard {
            self.words[index] = self.words.len() as i32;
            self.ended_with_return = false;
            return Ok(guard_loc);
        }
        Ok(loc)
    }

    fn call(
        &mut self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        plan: &Plan,
    ) -> Result<i32, EvalError> {
        let fun = self.put(heap, plan.fun);
        let loc = self.put(heap, plan.source);
        self.emit(loc, &[23, fun]); // GETFUN
        let mut promises = Vec::new();
        for arg in &plan.args {
            match &arg.kind {
                Operand::Missing => self.emit(loc, &[30]), // DOMISSING
                Operand::Dots => {
                    // The forwarded cells carry their own names. A source
                    // tag on the ... expression never replaces those names.
                    self.emit(loc, &[32]); // DODOTS
                    continue;
                }
                Operand::Leaf(load @ 17..=19) => self.emit(loc, &[*load + 18]),
                Operand::Leaf(16) => {
                    let index = self.put(heap, arg.value);
                    self.emit(loc, &[34, index]); // PUSHCONSTARG
                }
                _ => {
                    let symbol = match heap.object(arg.value) {
                        Some(RObject::Symbol { name, .. }) => Some(*name),
                        _ => None,
                    };
                    let existing =
                        symbol.and_then(|key| promises.iter().find(|(id, _)| *id == key));
                    let index = if let Some(&(_, index)) = existing {
                        index
                    } else {
                        let promise = self.nested(heap, names, arg, plan.source)?;
                        let index = self.put(heap, promise);
                        if let Some(key) = symbol {
                            promises.push((key, index));
                        }
                        index
                    };
                    self.emit(loc, &[29, index]); // MAKEPROM
                }
            }
            if arg.tag != ValueId::NIL {
                let tag = self.put(heap, arg.tag);
                self.emit(loc, &[31, tag]);
            }
        }
        self.emit(loc, &[38, loc]); // CALL
        self.ended_with_return = false;
        Ok(loc)
    }
}

fn short_range(heap: &Heap, args: &[Argument]) -> Option<crate::altrep::CompactSeq> {
    // GNU's compiler limits folded constants to ten elements. Do not
    // materialize a sequence just to check whether it fits.
    let x = Number::read(heap, args.first()?.value)?.real();
    let y = Number::read(heap, args.get(1)?.value)?.real();
    if [x, y]
        .into_iter()
        .any(|n| n.fract() != 0.0 || n <= f64::from(i32::MIN) || n > f64::from(i32::MAX))
        || (x - y).abs() > 9.0
    {
        return None;
    }
    crate::altrep::CompactSeq::new(
        (x - y).abs() as usize + 1,
        x as i32,
        if x <= y { 1 } else { -1 },
    )
}

pub(super) fn source_reference(heap: &Heap, names: &SymbolInterner, obj: ValueId) -> ValueId {
    reference_at(heap, names, obj, 0)
}
fn reference_at(heap: &Heap, names: &SymbolInterner, obj: ValueId, index: usize) -> ValueId {
    let Some(id) = crate::attrib::get_attrib(heap, names, obj, "srcref") else {
        return ValueId::NIL;
    };
    match heap.object(id) {
        Some(RObject::List(refs)) => refs.get(index).copied().unwrap_or(ValueId::NIL),
        Some(RObject::Integer(v)) if v.len() >= 6 => id,
        _ => ValueId::NIL,
    }
}

pub fn compile_expression(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    source: ValueId,
    env: ValueId,
    formals: ValueId,
    optimize: i32,
) -> Result<Option<ValueId>, EvalError> {
    compile_with_srcref(heap, names, source, env, formals, optimize, ValueId::NIL)
}

pub fn compile_with_srcref(
    heap: &mut Heap,
    names: &mut SymbolInterner,
    source: ValueId,
    env: ValueId,
    formals: ValueId,
    optimize: i32,
    srcref: ValueId,
) -> Result<Option<ValueId>, EvalError> {
    let srcref = if srcref == ValueId::NIL {
        source_reference(heap, names, source)
    } else {
        srcref
    };
    let mut code = Code::new(source, srcref);
    let loc = if let Some(op) = load_op(heap, names, source) {
        code.leaf(heap, source, op, source)
    } else {
        let mut planner = Planner {
            heap,
            names,
            env,
            scopes: vec![formals],
            remaining: 512,
            local: Vec::new(),
            inlined: Vec::new(),
            control: false,
            dynamic: false,
            loop_depth: 0,
            optimize,
        };
        let Some(plan) = planner.call(source, 0) else {
            return Ok(None);
        };
        // A prior assignment (or loop counter) may mask a base operator.
        // eval/source through a loop needs a separate unwind context.
        if planner.control
            && (planner.dynamic
                || planner
                    .local
                    .iter()
                    .any(|name| planner.inlined.contains(name)))
        {
            return Ok(None);
        }
        code.expression(heap, names, &plan, source, true)?
    };
    if !code.ended_with_return {
        code.emit(loc, &[1]);
    }
    finish(
        heap,
        names,
        code.words,
        code.positions,
        code.constants,
        code.srcrefs,
    )
    .map(Some)
}
