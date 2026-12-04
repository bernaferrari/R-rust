//! GNU's byte-code introspection lattice — builtin.c's do_bodyCode and
//! eval.c's do_disassemble. The pure world executes imported compiled
//! closures through the source expression constant zero carries, so the
//! bytecode object deserialized beside the closure is not executable
//! machinery here; it is exactly the introspection record GNU keeps in
//! the closure's body slot, and these primitives read it back with GNU's
//! shapes and condition texts.

use super::*;

/// `.Internal(bodyCode(x))` — GNU builtin.c do_bodyCode: the raw body slot
/// of a closure. A compiled closure's body slot holds the BCODESXP object,
/// which the pure world mirrors through the imported compiled-body
/// association; every other closure answers the source body it executes.
/// Non-closures answer NULL exactly as GNU's fallthrough arranges.
pub(super) fn body_code_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let value = operands[0];
    if !matches!(heap.object(value), Some(RObject::Closure { .. })) {
        return Ok(ValueId::NIL);
    }
    if let Some(bytecode) = heap.compiled_body(value)
        && heap.is_live(bytecode)
    {
        return Ok(bytecode);
    }
    match heap.object(value) {
        Some(RObject::Closure { body, .. }) => Ok(*body),
        _ => Ok(ValueId::NIL),
    }
}

/// `.Internal(disassemble(code))` — GNU eval.c do_disassemble: the bytecode
/// object decomposes into a three-element list — the `.Code` symbol, the
/// integer opcode vector, and the constant list. Nested byte-code constants
/// disassemble recursively; every other constant is deep-duplicated exactly
/// as GNU's duplicate() arranges, so editing the disassembly can never
/// reach the closure's own constants.
pub(super) fn disassemble_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    disassemble_bytecode(heap, interner, operands[0])
}

fn disassemble_bytecode(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    code: ValueId,
) -> EvalResult {
    let Some(RObject::Bytecode(chunk)) = heap.object(code) else {
        return Err(EvalError::Condition("argument is not a byte code object".into()).into());
    };
    // GNU serializes the byte-code instruction stream in its decoded integer
    // form — R_bcDecode's output — so the imported little-endian words are
    // exactly the opcode vector the disassembler prints, version number first.
    let chunk = chunk.clone();
    let words: Vec<i32> = chunk
        .code
        .as_chunks::<4>()
        .0
        .iter()
        .map(|word| i32::from_le_bytes(*word))
        .collect();
    let constants = chunk.constants.clone();
    let code_vector = heap.alloc(RObject::Integer(words));
    let mut disassembled = Vec::with_capacity(constants.len());
    for constant in constants {
        if matches!(heap.object(constant), Some(RObject::Bytecode(_))) {
            disassembled.push(disassemble_bytecode(heap, interner, constant)?);
        } else {
            disassembled.push(deep_duplicate(heap, constant));
        }
    }
    let constant_list = heap.alloc(RObject::List(disassembled));
    let dot_code = heap.alloc(RObject::Symbol {
        name: interner.intern_symbol(".Code"),
        value: ValueId::UNBOUND,
        internal: ValueId::NIL,
    });
    Ok(heap.alloc(RObject::List(vec![dot_code, code_vector, constant_list])))
}

/// GNU duplicate.c's duplicate() lattice: atomic payloads copy by value and
/// list-family children duplicate recursively, while symbols, environments,
/// promises, primitives, bytecode, weak references, and external payloads
/// return shared exactly as GNU's early-return cases arrange. Closure
/// children share their edges — only the node and its attributes copy —
/// exactly as duplicate1's CLOSXP case arranges. Attribute chains duplicate
/// per node with deep values, exactly as DUPLICATE_ATTRIB arranges.
pub(super) fn deep_duplicate(heap: &mut Heap, value: ValueId) -> ValueId {
    let Some(slot) = heap.get(value) else {
        return value;
    };
    let attrib = slot.attrib;
    let body = slot.body.clone();
    let duplicated = match body {
        RObject::Nil
        | RObject::Symbol { .. }
        | RObject::Environment { .. }
        | RObject::Promise { .. }
        | RObject::Primitive(_)
        | RObject::Bytecode(_)
        | RObject::WeakRef { .. }
        | RObject::External(_)
        | RObject::Altrep(_)
        | RObject::S4Object => return value,
        RObject::Logical(values) => RObject::Logical(values),
        RObject::Integer(values) => RObject::Integer(values),
        RObject::Real(values) => RObject::Real(values),
        RObject::Complex(values) => RObject::Complex(values),
        RObject::String(values) => RObject::String(values),
        RObject::Raw(values) => RObject::Raw(values),
        RObject::Closure { formals, body, env } => RObject::Closure { formals, body, env },
        RObject::List(items) => RObject::List(
            items
                .iter()
                .map(|&item| deep_duplicate(heap, item))
                .collect(),
        ),
        RObject::Expression(items) => RObject::Expression(
            items
                .iter()
                .map(|&item| deep_duplicate(heap, item))
                .collect(),
        ),
        RObject::Pairlist { .. } | RObject::Language { .. } => {
            return duplicate_chain(heap, value);
        }
    };
    let copy = heap.alloc(duplicated);
    let copied_attrib = duplicate_attrib_chain(heap, attrib);
    if copied_attrib != ValueId::NIL
        && let Some(slot) = heap.get_mut(copy)
    {
        slot.attrib = copied_attrib;
    }
    copy
}

/// The pairlist/language chain spine exactly as duplicate_list arranges —
/// GNU builds every duplicated cell with CONS and then patches only the
/// head's type back to LANGSXP, so a call's argument cells are pairlist
/// nodes exactly as the parser and importer arrange them. The spine walk
/// is iterative while element duplication recurses, and each node's own
/// attribute chain copies beside it. A non-chain final tail duplicates as
/// an ordinary child exactly as a dotted-pair ending arranges.
fn duplicate_chain(heap: &mut Heap, head: ValueId) -> ValueId {
    let head_is_language = matches!(heap.object(head), Some(RObject::Language { .. }));
    let mut first = ValueId::NIL;
    let mut last = ValueId::NIL;
    let mut cursor = head;
    let mut at_head = true;
    while let Some(slot) = heap.get(cursor) {
        let attrib = slot.attrib;
        let (car, cdr, tag) = match &slot.body {
            RObject::Pairlist { car, cdr, tag } | RObject::Language { car, cdr, tag } => {
                (*car, *cdr, *tag)
            }
            _ => break,
        };
        let car_copy = deep_duplicate(heap, car);
        let node = if at_head && head_is_language {
            heap.alloc(RObject::Language {
                car: car_copy,
                cdr: ValueId::NIL,
                tag,
            })
        } else {
            heap.alloc(RObject::Pairlist {
                car: car_copy,
                cdr: ValueId::NIL,
                tag,
            })
        };
        at_head = false;
        let copied_attrib = duplicate_attrib_chain(heap, attrib);
        if copied_attrib != ValueId::NIL
            && let Some(node_slot) = heap.get_mut(node)
        {
            node_slot.attrib = copied_attrib;
        }
        if first == ValueId::NIL {
            first = node;
        }
        link_tail(heap, last, node);
        last = node;
        if cdr == ValueId::NIL {
            break;
        }
        if matches!(
            heap.object(cdr),
            Some(RObject::Pairlist { .. }) | Some(RObject::Language { .. })
        ) {
            cursor = cdr;
        } else {
            // A dotted-pair ending — the final tail is an ordinary object,
            // duplicated exactly as duplicate1's recursion would answer it.
            let tail_copy = deep_duplicate(heap, cdr);
            link_tail(heap, last, tail_copy);
            break;
        }
    }
    first
}

fn link_tail(heap: &mut Heap, node: ValueId, tail: ValueId) {
    if node != ValueId::NIL
        && let Some(slot) = heap.get_mut(node)
    {
        match &mut slot.body {
            RObject::Pairlist { cdr, .. } | RObject::Language { cdr, .. } => *cdr = tail,
            _ => {}
        }
    }
}

/// Attribute chains are pairlist spines exactly as DUPLICATE_ATTRIB's
/// duplicate1 recursion arranges — the values deep-duplicate while the
/// name tags, always interned symbols, copy shared.
fn duplicate_attrib_chain(heap: &mut Heap, attrib: ValueId) -> ValueId {
    if attrib == ValueId::NIL {
        return ValueId::NIL;
    }
    if !matches!(heap.object(attrib), Some(RObject::Pairlist { .. })) {
        return deep_duplicate(heap, attrib);
    }
    let mut first = ValueId::NIL;
    let mut last = ValueId::NIL;
    let mut cursor = attrib;
    while let Some(RObject::Pairlist { car, cdr, tag }) = heap.object(cursor) {
        let (car, cdr, tag) = (*car, *cdr, *tag);
        let car_copy = deep_duplicate(heap, car);
        let node = heap.alloc(RObject::Pairlist {
            car: car_copy,
            cdr: ValueId::NIL,
            tag,
        });
        if first == ValueId::NIL {
            first = node;
        }
        if last != ValueId::NIL
            && let Some(RObject::Pairlist { cdr: tail, .. }) = heap.object_mut(last)
        {
            *tail = node;
        }
        last = node;
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    first
}
