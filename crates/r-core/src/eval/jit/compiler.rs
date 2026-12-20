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

/// One step in a complex assignment chain (`x[i] <- v`, `x$a$b <- v`,
/// `names(x[[1]]) <- v`, `names(dimnames(x)) <- v`).
enum AssignLink {
    Subset {
        is_extract: bool,
        source: ValueId,
        indices: Vec<Argument>,
    },
    Dollar {
        source: ValueId,
        field: ValueId,
    },
    GetterSetter {
        getter_sym: ValueId,
        setter_name: String,
        source: ValueId,
        extra_args: Vec<Argument>,
    },
}

struct ComplexAssign {
    is_super: bool,
    root_sym: ValueId,
    /// Ordered outermost-to-innermost (the last entry wraps `root_sym`).
    chain: Vec<AssignLink>,
    rhs: Argument,
}

#[derive(Clone, Copy)]
enum Inline {
    Block,
    If,
    Switch,
    For,
    While,
    Repeat,
    Break,
    Next,
    Return,
    ShortAnd,
    ShortOr,
    Paren,
    Dollar,
    Subset(bool), // true => `[[`, false => `[`
    GuardedUnary(i32),
    GuardedBinary(i32),
    GuardedMath1(i32),
    GuardedPred(i32),
    GuardedBuiltin,
    Opcode(i32),
}

struct Plan {
    source: ValueId,
    fun: ValueId,
    fun_plan: Option<Box<Plan>>,
    args: Vec<Argument>,
    op: Option<Inline>,
    complex_assign: Option<Box<ComplexAssign>>,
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
    fn operand(&mut self, value: ValueId, depth: usize) -> Option<Operand> {
        if value == ValueId::MISSING {
            return Some(Operand::Missing);
        }
        if matches!(self.heap.object(value), Some(RObject::Symbol { name, .. }) if self.names.symbol_name(*name) == "...")
        {
            return Some(Operand::Dots);
        }
        if let Some(op) = load_op(self.heap, self.names, value) {
            return Some(Operand::Leaf(op));
        }
        let sub = self.call(value, depth + 1)?;
        Some(Operand::Call(Box::new(sub)))
    }

    fn plan_complex_assign(
        &mut self,
        source: ValueId,
        fun: ValueId,
        lhs_expr: ValueId,
        rhs_expr: ValueId,
        is_super: bool,
        depth: usize,
    ) -> Option<Plan> {
        if self.optimize < 2 || depth >= 16 {
            return None;
        }
        // Walk from outermost LHS call down to the root symbol.
        let mut chain = Vec::new();
        let mut cursor = lhs_expr;
        for _ in 0..8 {
            let Some(&RObject::Language {
                car: head,
                cdr: args_cell,
                ..
            }) = self.heap.object(cursor)
            else {
                break;
            };
            let &RObject::Symbol { name: head_sym, .. } = self.heap.object(head)? else {
                return None;
            };
            let head_label = self.names.symbol_name(head_sym);
            let Some(&RObject::Pairlist {
                car: inner_lhs,
                cdr: mut rest_cell,
                tag: first_tag,
            }) = self.heap.object(args_cell)
            else {
                return None;
            };
            if first_tag != ValueId::NIL {
                return None;
            }
            if head_label == "$" {
                let &RObject::Pairlist {
                    car: field_val,
                    cdr: ValueId::NIL,
                    tag: ValueId::NIL,
                } = self.heap.object(rest_cell)?
                else {
                    return None;
                };
                if !matches!(self.heap.object(field_val), Some(RObject::Symbol { .. })) {
                    return None;
                }
                chain.push(AssignLink::Dollar {
                    source: cursor,
                    field: field_val,
                });
            } else if matches!(head_label, "[" | "[[") {
                let mut indices = Vec::new();
                while rest_cell != ValueId::NIL {
                    if indices.len() >= 8 {
                        return None;
                    }
                    self.remaining = self.remaining.checked_sub(1)?;
                    let &RObject::Pairlist { car, cdr, tag } = self.heap.object(rest_cell)? else {
                        return None;
                    };
                    let kind = self.operand(car, depth + 1)?;
                    indices.push(Argument {
                        value: car,
                        tag,
                        kind,
                    });
                    rest_cell = cdr;
                }
                if indices.is_empty() && head_label == "[[" {
                    return None;
                }
                chain.push(AssignLink::Subset {
                    is_extract: head_label == "[[",
                    source: cursor,
                    indices,
                });
            } else {
                if matches!(
                    head_label,
                    "@" | "::" | ":::" | "<-" | "=" | "<<-" | "function" | "{" | "("
                ) {
                    return None;
                }
                let mut extra_args = Vec::new();
                while rest_cell != ValueId::NIL {
                    if extra_args.len() >= 6 {
                        return None;
                    }
                    self.remaining = self.remaining.checked_sub(1)?;
                    let &RObject::Pairlist { car, cdr, tag } = self.heap.object(rest_cell)? else {
                        return None;
                    };
                    let kind = self.operand(car, depth + 1)?;
                    extra_args.push(Argument {
                        value: car,
                        tag,
                        kind,
                    });
                    rest_cell = cdr;
                }
                chain.push(AssignLink::GetterSetter {
                    getter_sym: head,
                    setter_name: format!("{head_label}<-"),
                    source: cursor,
                    extra_args,
                });
            }
            cursor = inner_lhs;
        }
        if chain.is_empty() {
            return None;
        }
        let &RObject::Symbol {
            name: root_name, ..
        } = self.heap.object(cursor)?
        else {
            return None;
        };
        if self.names.symbol_name(root_name) == "..." {
            return None;
        }
        let rhs_kind = self.operand(rhs_expr, depth + 1)?;
        if matches!(rhs_kind, Operand::Missing | Operand::Dots) {
            return None;
        }
        self.local.push(root_name);
        let assign_sym = match self.heap.object(fun) {
            Some(RObject::Symbol { name, .. }) => *name,
            _ => return None,
        };
        // Verify the assignment operator itself isn't shadowed.
        operator(
            self.heap,
            self.env,
            &self.scopes,
            assign_sym,
            2,
            self.optimize,
        )?;
        self.inlined.push(assign_sym);
        Some(Plan {
            source,
            fun,
            fun_plan: None,
            args: Vec::new(),
            op: None,
            complex_assign: Some(Box::new(ComplexAssign {
                is_super,
                root_sym: cursor,
                chain,
                rhs: Argument {
                    value: rhs_expr,
                    tag: ValueId::NIL,
                    kind: rhs_kind,
                },
            })),
            optimize: self.optimize,
        })
    }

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
        // Support non-symbol call heads like `base::length(x)` or `f(x)(y)` via CHECKFUN.
        let (name, fun_plan) = match self.heap.object(fun)? {
            &RObject::Symbol { name, .. } => (Some(name), None),
            RObject::Language { .. } => {
                let fp = self.call(fun, depth + 1)?;
                (None, Some(Box::new(fp)))
            }
            _ => return None,
        };
        let label = name.map(|n| self.names.symbol_name(n)).unwrap_or("");
        if matches!(label, "browser" | "...") {
            return None;
        }
        if matches!(label, "break" | "next") && (self.loop_depth == 0 || self.optimize < 2) {
            return None;
        }
        if label == "repeat" && self.optimize < 2 {
            return None;
        }
        // Check for complex assignment (`x[i] <- v`, `x$a <- v`, `names(x) <- v`, etc.).
        if matches!(label, "<-" | "=" | "<<-")
            && let Some(&RObject::Pairlist {
                car: lhs_val,
                cdr: rhs_cell,
                tag: ValueId::NIL,
            }) = self.heap.object(cell)
            && matches!(self.heap.object(lhs_val), Some(RObject::Language { .. }))
            && let Some(&RObject::Pairlist {
                car: rhs_val,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            }) = self.heap.object(rhs_cell)
            && let Some(complex) =
                self.plan_complex_assign(source, fun, lhs_val, rhs_val, label == "<<-", depth)
        {
            return Some(complex);
        }

        let binds = matches!(label, "<-" | "=" | "<<-" | "for");
        self.control |= matches!(label, "{" | "while" | "for" | "repeat" | "if" | "switch");
        self.dynamic |= matches!(label, "eval" | "evalq" | "source");
        let closure = label == "function";
        let is_loop = matches!(label, "for" | "while" | "repeat");
        let max_args = if matches!(label, "{" | "switch" | "c" | "list") {
            64
        } else {
            16
        };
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
        let op = if let Some(name) = name
            && self.optimize > 0
        {
            let all_untagged = args.iter().all(|arg| arg.tag == ValueId::NIL);
            if label == "switch" {
                // `switch` allows named alternatives and empty fallthrough arms.
                let has_dots = args.iter().any(|a| matches!(a.kind, Operand::Dots));
                let first_ok = args
                    .first()
                    .is_some_and(|a| !matches!(a.kind, Operand::Missing | Operand::Dots));
                if self.optimize >= 2 && !has_dots && first_ok && args.len() >= 2 {
                    operator(
                        self.heap,
                        self.env,
                        &self.scopes,
                        name,
                        args.len(),
                        self.optimize,
                    )
                } else {
                    None
                }
            } else if matches!(label, "[" | "[[") {
                // Subsetting supports missing indices (`m[, j]`), named args (`drop = FALSE`), and `...`.
                let first_ok = args.first().is_some_and(|a| {
                    a.tag == ValueId::NIL && !matches!(a.kind, Operand::Missing | Operand::Dots)
                });
                if self.optimize >= 2 && first_ok && args.len() >= 2 {
                    operator(
                        self.heap,
                        self.env,
                        &self.scopes,
                        name,
                        args.len(),
                        self.optimize,
                    )
                } else {
                    None
                }
            } else if !frame_only && all_untagged {
                operator(
                    self.heap,
                    self.env,
                    &self.scopes,
                    name,
                    args.len(),
                    self.optimize,
                )
                .filter(|op| match op {
                    Inline::Opcode(22 | 95) | Inline::For => {
                        matches!(args[0].kind, Operand::Leaf(20))
                    }
                    Inline::Dollar => {
                        matches!(
                            self.heap.object(args[1].value),
                            Some(RObject::Symbol { .. })
                        )
                    }
                    _ => true,
                })
            } else {
                None
            }
        } else {
            None
        };
        if let (Some(name), Some(_)) = (name, op) {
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
            fun_plan,
            args,
            op,
            complex_assign: None,
            optimize: self.optimize,
        })
    }
}

fn math1_index(op: ids::PrimitiveId) -> Option<i32> {
    Some(match op {
        ids::FLOOR => 0,
        ids::CEILING => 1,
        ids::SIGN => 2,
        ids::EXPM1 => 3,
        ids::LOG1P => 4,
        ids::COS => 5,
        ids::SIN => 6,
        ids::TAN => 7,
        ids::ACOS => 8,
        ids::ASIN => 9,
        ids::ATAN => 10,
        ids::COSH => 11,
        ids::SINH => 12,
        ids::TANH_F => 13,
        ids::ACOSH => 14,
        ids::ASINH => 15,
        ids::ATANH => 16,
        ids::LGAMMAFN => 17,
        ids::GAMMAFN => 18,
        ids::DIGAMMA => 19,
        ids::TRIGAMMA => 20,
        ids::COSPI => 21,
        ids::SINPI => 22,
        ids::TANPI => 23,
        _ => return None,
    })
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
    if optimize >= 2
        && arity == 1
        && let Some(idx) = math1_index(op)
    {
        return Some(Inline::GuardedMath1(idx));
    }
    Some(Inline::Opcode(match (op, arity) {
        (ids::BRACE, _) => return Some(Inline::Block),
        (ids::IF, 2 | 3) => return Some(Inline::If),
        (ids::SWITCH, n) if optimize >= 2 && n >= 2 => return Some(Inline::Switch),
        (ids::FOR, 3) => return Some(Inline::For),
        (ids::WHILE, 2) => return Some(Inline::While),
        (ids::REPEAT, 1) if optimize >= 2 => return Some(Inline::Repeat),
        (ids::BREAK, 0) if optimize >= 2 => return Some(Inline::Break),
        (ids::NEXT, 0) if optimize >= 2 => return Some(Inline::Next),
        (ids::RETURN, 0 | 1) if optimize >= 2 => return Some(Inline::Return),
        (ids::SHORT_AND, 2) => return Some(Inline::ShortAnd),
        (ids::SHORT_OR, 2) => return Some(Inline::ShortOr),
        (ids::PAREN, 1) => return Some(Inline::Paren),
        (ids::DOLLAR, 2) if optimize >= 2 => return Some(Inline::Dollar),
        (ids::SUBSET, n) if optimize >= 2 && n >= 2 => return Some(Inline::Subset(false)),
        (ids::EXTRACT, n) if optimize >= 2 && n >= 2 => return Some(Inline::Subset(true)),
        (ids::SQRT, 1) => return Some(Inline::GuardedUnary(49)),
        (ids::EXP, 1) => return Some(Inline::GuardedUnary(50)),
        (ids::LOG, 1) if optimize >= 2 => return Some(Inline::GuardedUnary(116)),
        (ids::LOG, 2) if optimize >= 2 => return Some(Inline::GuardedBinary(117)),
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
        (ids::ABS | ids::LOG10 | ids::LOG2 | ids::TRUNC | ids::IS_NUMERIC_FN | ids::LENGTH, 1)
            if optimize >= 2 =>
        {
            return Some(Inline::GuardedBuiltin);
        }
        (ids::CONCAT, n) if optimize >= 2 && n >= 1 => return Some(Inline::GuardedBuiltin),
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
        if slot.attrib != ValueId::NIL || slot.flags.s4() {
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
    fn put_fresh(&mut self, value: ValueId) -> i32 {
        self.constants.push(value);
        self.constants.len() as i32 - 1
    }
    fn leaf(&mut self, heap: &Heap, value: ValueId, op: i32, location: ValueId) -> i32 {
        let index = self.put(heap, value);
        let loc = self.put(heap, location);
        if matches!(op, 16 | 20 | 92) {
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

    fn operand_missok(
        &mut self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        arg: &Argument,
    ) -> Result<i32, EvalError> {
        match &arg.kind {
            Operand::Leaf(20) => Ok(self.leaf(heap, arg.value, 92, arg.value)), // GETVAR_MISSOK
            _ => self.operand(heap, names, arg, false),
        }
    }

    fn emit_builtin_args(
        &mut self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        args: &[Argument],
        loc: i32,
        missok: bool,
    ) -> Result<(), EvalError> {
        for arg in args {
            match &arg.kind {
                Operand::Missing => self.emit(loc, &[30]), // DOMISSING
                Operand::Dots => {
                    self.emit(loc, &[32]); // DODOTS
                    continue;
                }
                Operand::Leaf(load @ 17..=19) => self.emit(loc, &[*load + 18]),
                Operand::Leaf(16) => {
                    let index = self.put(heap, arg.value);
                    self.emit(loc, &[34, index]); // PUSHCONSTARG
                }
                _ => {
                    if missok {
                        self.operand_missok(heap, names, arg)?;
                    } else {
                        self.operand(heap, names, arg, false)?;
                    }
                    self.emit(loc, &[33]); // PUSHARG
                }
            }
            if arg.tag != ValueId::NIL {
                let tag = self.put(heap, arg.tag);
                self.emit(loc, &[31, tag]); // SETTAG
            }
        }
        Ok(())
    }

    fn emit_promise_args(
        &mut self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        args: &[Argument],
        parent_source: ValueId,
        loc: i32,
    ) -> Result<(), EvalError> {
        let mut promises = Vec::new();
        for arg in args {
            match &arg.kind {
                Operand::Missing => self.emit(loc, &[30]), // DOMISSING
                Operand::Dots => {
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
                        let promise = self.nested(heap, names, arg, parent_source)?;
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
                self.emit(loc, &[31, tag]); // SETTAG
            }
        }
        Ok(())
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

    fn switch_body(
        &mut self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        plan: &Plan,
        tail: bool,
    ) -> Result<i32, EvalError> {
        let arms = &plan.args[1..];
        let loc = self.put(heap, plan.source);
        let has_names = arms.iter().any(|a| a.tag != ValueId::NIL);
        // Count unnamed defaults when named arms exist; GNU R delegates
        // multiple unnamed defaults to CALLSPECIAL for exact diagnostics.
        if has_names {
            let unnamed_count = arms.iter().filter(|a| a.tag == ValueId::NIL).count();
            if unnamed_count > 1 {
                self.emit(loc, &[40, loc]); // CALLSPECIAL
                self.ended_with_return = false;
                return Ok(loc);
            }
            // Reject trailing empty alternative in named switch -> CALLSPECIAL.
            if arms
                .last()
                .is_some_and(|a| matches!(a.kind, Operand::Missing))
            {
                self.emit(loc, &[40, loc]); // CALLSPECIAL
                self.ended_with_return = false;
                return Ok(loc);
            }
        } else if arms.iter().any(|a| matches!(a.kind, Operand::Missing)) {
            self.emit(loc, &[40, loc]); // CALLSPECIAL
            self.ended_with_return = false;
            return Ok(loc);
        }

        // Evaluate EXPR first.
        self.operand(heap, names, &plan.args[0], false)?;

        // Allocate constant-pool slots for names, chroff, and numoff.
        let names_idx = if has_names {
            let mut arm_names = Vec::with_capacity(arms.len() + 1);
            let mut has_default = false;
            for a in arms {
                if a.tag == ValueId::NIL {
                    has_default = true;
                    arm_names.push(names.intern_string(""));
                } else if let Some(RObject::Symbol { name, .. }) = heap.object(a.tag) {
                    let text = names.symbol_name(*name).to_owned();
                    arm_names.push(names.intern_string(&text));
                } else {
                    arm_names.push(names.intern_string(""));
                }
            }
            if !has_default {
                arm_names.push(names.intern_string(""));
            }
            let val = heap.alloc(RObject::String(arm_names));
            self.put_fresh(val)
        } else {
            self.put(heap, ValueId::NIL)
        };

        // Placeholders for chroff and numoff (patched once arm PCs are known).
        let chroff_slot = if has_names {
            Some(self.put_fresh(ValueId::NIL))
        } else {
            None
        };
        let numoff_slot = self.put_fresh(ValueId::NIL);

        self.emit(
            loc,
            &[
                102,
                loc,
                names_idx,
                chroff_slot.unwrap_or(names_idx),
                numoff_slot,
            ],
        );

        let mut end_patches = Vec::new();
        // Optional empty-alternative numeric-switch error handler.
        let has_empty_arm = arms.iter().any(|a| matches!(a.kind, Operand::Missing));
        let empty_err_pc = if has_empty_arm {
            let pc = self.words.len() as i32;
            let stop_sym = {
                let s = names.intern_symbol("stop");
                heap.install_symbol_object(s, ValueId::UNBOUND, ValueId::NIL)
            };
            let msg_str = {
                let s = names.intern_string("empty alternative in numeric switch");
                heap.alloc(RObject::String(vec![s]))
            };
            let stop_call = {
                let cdr = heap.alloc(RObject::Pairlist {
                    car: msg_str,
                    cdr: ValueId::NIL,
                    tag: ValueId::NIL,
                });
                heap.alloc(RObject::Language {
                    car: stop_sym,
                    cdr,
                    tag: ValueId::NIL,
                })
            };
            let stop_idx = self.put(heap, stop_sym);
            let msg_idx = self.put(heap, msg_str);
            let call_idx = self.put(heap, stop_call);
            self.emit(call_idx, &[23, stop_idx, 34, msg_idx, 38, call_idx]);
            if tail {
                self.emit(call_idx, &[1]);
            } else {
                self.emit(call_idx, &[2, 0]);
                end_patches.push(self.words.len() - 1);
            }
            pc
        } else {
            0
        };

        // Fallback (out-of-range / no-match) arm: LDNULL; INVISIBLE; RETURN (or GOTO end).
        let fallback_pc = self.words.len() as i32;
        if tail {
            self.emit(loc, &[17, 15, 1]);
        } else {
            self.emit(loc, &[17, 15, 2, 0]);
            end_patches.push(self.words.len() - 1);
        }

        // Emit each non-empty arm and record its PC.
        let mut arm_pcs: Vec<Option<i32>> = vec![None; arms.len()];
        for (i, arm) in arms.iter().enumerate() {
            if matches!(arm.kind, Operand::Missing) {
                continue;
            }
            arm_pcs[i] = Some(self.words.len() as i32);
            self.ended_with_return = false;
            let arm_loc = self.operand(heap, names, arm, tail)?;
            if tail {
                if !self.ended_with_return {
                    self.emit(arm_loc, &[1]);
                }
            } else {
                self.emit(loc, &[2, 0]);
                end_patches.push(self.words.len() - 1);
            }
        }

        // Patch non-tail GOTO end targets.
        let end_pc = self.words.len() as i32;
        for patch in end_patches {
            self.words[patch] = end_pc;
        }

        // Build `numoff` table: empty arms point to `empty_err_pc`, others to `arm_pcs[i]`,
        // plus trailing `fallback_pc` for out-of-range indices.
        let mut num_table = Vec::with_capacity(arms.len() + 1);
        for pc_opt in &arm_pcs {
            num_table.push(pc_opt.unwrap_or(empty_err_pc));
        }
        num_table.push(fallback_pc);
        self.constants[numoff_slot as usize] = heap.alloc(RObject::Integer(num_table));

        // Build `chroff` table when named: empty arms fall through to the next non-empty arm.
        if let Some(slot) = chroff_slot {
            let mut char_table = Vec::with_capacity(arms.len() + 1);
            let mut has_default = false;
            for (i, arm) in arms.iter().enumerate() {
                if arm.tag == ValueId::NIL {
                    has_default = true;
                }
                let target = arm_pcs[i..].iter().find_map(|&p| p).unwrap_or(fallback_pc);
                char_table.push(target);
            }
            if !has_default {
                char_table.push(fallback_pc);
            }
            self.constants[slot as usize] = heap.alloc(RObject::Integer(char_table));
        }

        self.ended_with_return = tail;
        Ok(loc)
    }

    fn subset_body(
        &mut self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        source: ValueId,
        is_extract: bool,
        indices: &[Argument],
    ) -> Result<i32, EvalError> {
        let loc = self.put(heap, source);
        let fast_positional = !indices.is_empty()
            && indices.iter().all(|a| {
                a.tag == ValueId::NIL && !matches!(a.kind, Operand::Missing | Operand::Dots)
            });
        if fast_positional {
            let start_op = if is_extract { 110 } else { 104 }; // STARTSUBSET2_N / STARTSUBSET_N
            self.emit(loc, &[start_op, loc, 0]);
            let end_patch = self.words.len() - 1;
            for idx in indices {
                self.operand_missok(heap, names, idx)?;
            }
            match (is_extract, indices.len()) {
                (false, 1) => self.emit(loc, &[84, loc]), // VECSUBSET
                (false, 2) => self.emit(loc, &[85, loc]), // MATSUBSET
                (false, n) => self.emit(loc, &[112, loc, n as i32]), // SUBSET_N
                (true, 1) => self.emit(loc, &[106, loc]), // VECSUBSET2
                (true, 2) => self.emit(loc, &[107, loc]), // MATSUBSET2
                (true, n) => self.emit(loc, &[113, loc, n as i32]), // SUBSET2_N
            }
            self.words[end_patch] = self.words.len() as i32;
        } else {
            let start_op = if is_extract { 69 } else { 63 }; // STARTSUBSET2 / STARTSUBSET
            let dflt_op = if is_extract { 70 } else { 64 }; // DFLTSUBSET2 / DFLTSUBSET
            self.emit(loc, &[start_op, loc, 0]);
            let end_patch = self.words.len() - 1;
            self.emit_builtin_args(heap, names, indices, loc, true)?;
            self.emit(loc, &[dflt_op]);
            self.words[end_patch] = self.words.len() as i32;
        }
        self.ended_with_return = false;
        Ok(loc)
    }

    fn subassign_body(
        &mut self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        is_extract: bool,
        indices: &[Argument],
        rhs_expr: ValueId,
    ) -> Result<i32, EvalError> {
        // Synthesize GNU R's `[<-`(`*tmp*`, idx..., value = rhs) call for S3/S4 dispatch.
        let tmp_sym = {
            let s = names.intern_symbol("*tmp*");
            heap.install_symbol_object(s, ValueId::UNBOUND, ValueId::NIL)
        };
        let value_sym = {
            let s = names.intern_symbol("value");
            heap.install_symbol_object(s, ValueId::UNBOUND, ValueId::NIL)
        };
        let prim_sym = {
            let s = names.intern_symbol(if is_extract { "[[<-" } else { "[<-" });
            heap.install_symbol_object(s, ValueId::UNBOUND, ValueId::NIL)
        };
        let mut cdr = heap.alloc(RObject::Pairlist {
            car: rhs_expr,
            cdr: ValueId::NIL,
            tag: value_sym,
        });
        for idx in indices.iter().rev() {
            cdr = heap.alloc(RObject::Pairlist {
                car: idx.value,
                cdr,
                tag: idx.tag,
            });
        }
        cdr = heap.alloc(RObject::Pairlist {
            car: tmp_sym,
            cdr,
            tag: ValueId::NIL,
        });
        let tmp_call = heap.alloc(RObject::Language {
            car: prim_sym,
            cdr,
            tag: ValueId::NIL,
        });
        let loc = self.put(heap, tmp_call);
        let fast_positional = !indices.is_empty()
            && indices.iter().all(|a| {
                a.tag == ValueId::NIL && !matches!(a.kind, Operand::Missing | Operand::Dots)
            });
        if fast_positional {
            let start_op = if is_extract { 111 } else { 105 }; // STARTSUBASSIGN2_N / STARTSUBASSIGN_N
            self.emit(loc, &[start_op, loc, 0]);
            let end_patch = self.words.len() - 1;
            for idx in indices {
                self.operand_missok(heap, names, idx)?;
            }
            match (is_extract, indices.len()) {
                (false, 1) => self.emit(loc, &[86, loc]), // VECSUBASSIGN
                (false, 2) => self.emit(loc, &[87, loc]), // MATSUBASSIGN
                (false, n) => self.emit(loc, &[114, loc, n as i32]), // SUBASSIGN_N
                (true, 1) => self.emit(loc, &[108, loc]), // VECSUBASSIGN2
                (true, 2) => self.emit(loc, &[109, loc]), // MATSUBASSIGN2
                (true, n) => self.emit(loc, &[115, loc, n as i32]), // SUBASSIGN2_N
            }
            self.words[end_patch] = self.words.len() as i32;
        } else {
            let start_op = if is_extract { 71 } else { 65 }; // STARTSUBASSIGN2 / STARTSUBASSIGN
            let dflt_op = if is_extract { 72 } else { 66 }; // DFLTSUBASSIGN2 / DFLTSUBASSIGN
            self.emit(loc, &[start_op, loc, 0]);
            let end_patch = self.words.len() - 1;
            self.emit_builtin_args(heap, names, indices, loc, true)?;
            self.emit(loc, &[dflt_op]);
            self.words[end_patch] = self.words.len() as i32;
        }
        self.ended_with_return = false;
        Ok(loc)
    }

    fn complex_assign_body(
        &mut self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        plan_source: ValueId,
        assign: &ComplexAssign,
        tail: bool,
    ) -> Result<i32, EvalError> {
        // 1. Evaluate RHS: stack = [..., rhs]
        self.operand(heap, names, &assign.rhs, false)?;
        let loc = self.put(heap, plan_source);
        let root_idx = self.put(heap, assign.root_sym);
        // 2. STARTASSIGN / STARTASSIGN2: stack = [..., rhs, lhs, rhs]
        self.emit(loc, &[if assign.is_super { 96 } else { 61 }, root_idx]);

        let tmp_sym = {
            let s = names.intern_symbol("*tmp*");
            heap.install_symbol_object(s, ValueId::UNBOUND, ValueId::NIL)
        };
        let vtmp_sym = {
            let s = names.intern_symbol("*vtmp*");
            heap.install_symbol_object(s, ValueId::UNBOUND, ValueId::NIL)
        };
        let value_sym = {
            let s = names.intern_symbol("value");
            heap.install_symbol_object(s, ValueId::UNBOUND, ValueId::NIL)
        };

        // 3. Emit intermediate getters from innermost (chain.len()-1) down to 1.
        //    Note: `chain` is outermost-to-innermost, so `chain[0]` is the outermost
        //    setter (no getter needed!) and `chain[chain.len()-1]` wraps `root_sym`.
        for link in assign.chain[1..].iter().rev() {
            match link {
                AssignLink::Dollar { source, field } => {
                    let src_idx = self.put(heap, *source);
                    let fld_idx = self.put(heap, *field);
                    self.emit(src_idx, &[101, 73, src_idx, fld_idx, 100]); // DUP2ND, DOLLAR, SWAP
                }
                AssignLink::Subset {
                    is_extract,
                    source,
                    indices,
                } => {
                    let src_idx = self.put(heap, *source);
                    self.emit(src_idx, &[101]); // DUP2ND
                    self.subset_body(heap, names, *source, *is_extract, indices)?;
                    self.emit(src_idx, &[100]); // SWAP
                }
                AssignLink::GetterSetter {
                    getter_sym,
                    source,
                    extra_args,
                    ..
                } => {
                    let g_idx = self.put(heap, *getter_sym);
                    let mut cdr = ValueId::NIL;
                    for arg in extra_args.iter().rev() {
                        cdr = heap.alloc(RObject::Pairlist {
                            car: arg.value,
                            cdr,
                            tag: arg.tag,
                        });
                    }
                    cdr = heap.alloc(RObject::Pairlist {
                        car: tmp_sym,
                        cdr,
                        tag: ValueId::NIL,
                    });
                    let tmp_call = heap.alloc(RObject::Language {
                        car: *getter_sym,
                        cdr,
                        tag: ValueId::NIL,
                    });
                    let call_idx = self.put(heap, tmp_call);
                    self.emit(call_idx, &[23, g_idx, 35]); // GETFUN, PUSHNULLARG
                    self.emit_promise_args(heap, names, extra_args, *source, call_idx)?;
                    self.emit(call_idx, &[99, call_idx, 100]); // GETTER_CALL, SWAP
                }
            }
        }

        // 4. Emit setters from outermost (`chain[0]`) back to innermost (`chain[last]`).
        for (i, link) in assign.chain.iter().enumerate() {
            let rhs_for_link = if i == 0 { assign.rhs.value } else { vtmp_sym };
            match link {
                AssignLink::Dollar { field, .. } => {
                    let dollar_gets_sym = {
                        let s = names.intern_symbol("$<-");
                        heap.install_symbol_object(s, ValueId::UNBOUND, ValueId::NIL)
                    };
                    let t2 = heap.alloc(RObject::Pairlist {
                        car: rhs_for_link,
                        cdr: ValueId::NIL,
                        tag: value_sym,
                    });
                    let t1 = heap.alloc(RObject::Pairlist {
                        car: *field,
                        cdr: t2,
                        tag: ValueId::NIL,
                    });
                    let cdr = heap.alloc(RObject::Pairlist {
                        car: tmp_sym,
                        cdr: t1,
                        tag: ValueId::NIL,
                    });
                    let tmp_call = heap.alloc(RObject::Language {
                        car: dollar_gets_sym,
                        cdr,
                        tag: ValueId::NIL,
                    });
                    let call_idx = self.put(heap, tmp_call);
                    let fld_idx = self.put(heap, *field);
                    self.emit(call_idx, &[74, call_idx, fld_idx]); // DOLLARGETS
                }
                AssignLink::Subset {
                    is_extract,
                    indices,
                    ..
                } => {
                    self.subassign_body(heap, names, *is_extract, indices, rhs_for_link)?;
                }
                AssignLink::GetterSetter {
                    setter_name,
                    source,
                    extra_args,
                    ..
                } => {
                    let setter_sym = {
                        let s = names.intern_symbol(setter_name);
                        heap.install_symbol_object(s, ValueId::UNBOUND, ValueId::NIL)
                    };
                    let mut cdr = heap.alloc(RObject::Pairlist {
                        car: rhs_for_link,
                        cdr: ValueId::NIL,
                        tag: value_sym,
                    });
                    for arg in extra_args.iter().rev() {
                        cdr = heap.alloc(RObject::Pairlist {
                            car: arg.value,
                            cdr,
                            tag: arg.tag,
                        });
                    }
                    cdr = heap.alloc(RObject::Pairlist {
                        car: tmp_sym,
                        cdr,
                        tag: ValueId::NIL,
                    });
                    let tmp_call = heap.alloc(RObject::Language {
                        car: setter_sym,
                        cdr,
                        tag: ValueId::NIL,
                    });
                    let s_idx = self.put(heap, setter_sym);
                    let call_idx = self.put(heap, tmp_call);
                    let v_idx = self.put(heap, rhs_for_link);
                    self.emit(call_idx, &[23, s_idx, 35]); // GETFUN, PUSHNULLARG
                    self.emit_promise_args(heap, names, extra_args, *source, call_idx)?;
                    self.emit(call_idx, &[98, call_idx, v_idx]); // SETTER_CALL
                }
            }
        }

        // 5. ENDASSIGN / ENDASSIGN2 (+ INVISIBLE in tail position)
        self.emit(loc, &[if assign.is_super { 97 } else { 62 }, root_idx]);
        if tail {
            self.emit(loc, &[15]); // INVISIBLE
        }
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
                let patch = self.loops.pop().unwrap_or(LoopPatch {
                    next_patches: Vec::new(),
                    break_patches: Vec::new(),
                });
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
                let patch = self.loops.pop().unwrap_or(LoopPatch {
                    next_patches: Vec::new(),
                    break_patches: Vec::new(),
                });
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
                let patch = self.loops.pop().unwrap_or(LoopPatch {
                    next_patches: Vec::new(),
                    break_patches: Vec::new(),
                });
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
        if let Some(complex) = &plan.complex_assign {
            return self.complex_assign_body(heap, names, plan.source, complex, tail);
        }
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
                && matches!(
                    op,
                    Inline::GuardedUnary(_)
                        | Inline::GuardedBinary(_)
                        | Inline::GuardedMath1(_)
                        | Inline::GuardedPred(_)
                        | Inline::GuardedBuiltin
                ));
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
            Inline::Switch => self.switch_body(heap, names, plan, tail)?,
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
            Inline::Dollar => {
                self.operand(heap, names, &plan.args[0], false)?;
                let loc = self.put(heap, plan.source);
                let field = self.put(heap, plan.args[1].value);
                self.emit(loc, &[73, loc, field]); // DOLLAR
                self.ended_with_return = false;
                loc
            }
            Inline::Subset(is_extract) => {
                self.operand(heap, names, &plan.args[0], false)?;
                self.subset_body(heap, names, plan.source, is_extract, &plan.args[1..])?
            }
            Inline::GuardedUnary(opcode) => {
                self.operand(heap, names, &plan.args[0], false)?;
                let loc = self.put(heap, plan.source);
                self.emit(loc, &[opcode, loc]);
                self.ended_with_return = false;
                loc
            }
            Inline::GuardedBinary(opcode) => {
                self.operand(heap, names, &plan.args[0], false)?;
                self.operand(heap, names, &plan.args[1], false)?;
                let loc = self.put(heap, plan.source);
                self.emit(loc, &[opcode, loc]);
                self.ended_with_return = false;
                loc
            }
            Inline::GuardedMath1(fn_idx) => {
                self.operand(heap, names, &plan.args[0], false)?;
                let loc = self.put(heap, plan.source);
                self.emit(loc, &[118, loc, fn_idx]); // MATH1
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
            Inline::GuardedBuiltin => {
                let fun = self.put(heap, plan.fun);
                let loc = self.put(heap, plan.source);
                self.emit(loc, &[26, fun]); // GETBUILTIN
                self.emit_builtin_args(heap, names, &plan.args, loc, false)?;
                self.emit(loc, &[39, loc]); // CALLBUILTIN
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
        let loc = if let Some(fun_plan) = &plan.fun_plan {
            self.expression(heap, names, fun_plan, plan.fun, false)?;
            let loc = self.put(heap, plan.source);
            self.emit(loc, &[28]); // CHECKFUN
            loc
        } else {
            let fun = self.put(heap, plan.fun);
            let loc = self.put(heap, plan.source);
            self.emit(loc, &[23, fun]); // GETFUN
            loc
        };
        self.emit_promise_args(heap, names, &plan.args, plan.source, loc)?;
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
            remaining: 2048,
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
