//! GNU bytecode introspection. The evaluator lowers supported imported
//! instructions independently of this record. Keep the original BCODESXP
//! intact for bodyCode, disassembly and serialization.

use super::*;
use r_core::heap::disassemble_bytecode;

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

#[cfg(test)]
mod tests {
    use super::*;

    fn code(heap: &mut Heap, constants: Vec<ValueId>) -> ValueId {
        heap.alloc(RObject::Bytecode(std::rc::Rc::new(
            r_core::object::BytecodeChunk {
                code: [12_i32, 17, 1]
                    .into_iter()
                    .flat_map(i32::to_le_bytes)
                    .collect(),
                constants,
            },
        )))
    }

    fn at(heap: &Heap, id: ValueId, index: usize) -> ValueId {
        let Some(RObject::List(items)) = heap.object(id) else {
            panic!("expected a list")
        };
        items[index]
    }

    #[test]
    fn disassembly_copies_shared_cyclic_cells_and_constant_attributes() {
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        let number = heap.alloc(RObject::Integer(vec![42]));
        let cell = heap.alloc(RObject::Pairlist {
            car: number,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let Some(RObject::Pairlist { cdr, .. }) = heap.object_mut(cell) else {
            unreachable!()
        };
        *cdr = cell;
        let items = heap.alloc(RObject::List(vec![cell, cell]));
        heap.get_mut(items).unwrap().attrib = cell;
        let source = code(&mut heap, vec![items]);
        let result = disassemble_bytecode(&mut heap, &mut names, source).unwrap();
        let copy = at(&heap, at(&heap, result, 2), 0);
        let copied_cell = at(&heap, copy, 0);
        assert_ne!(copy, items);
        assert_ne!(copied_cell, cell);
        assert_eq!(at(&heap, copy, 1), copied_cell);
        assert_eq!(heap.get(copy).unwrap().attrib, copied_cell);
        let Some(RObject::Pairlist { car, cdr, .. }) = heap.object(copied_cell) else {
            unreachable!()
        };
        assert_eq!(*cdr, copied_cell);
        let copied_number = *car;
        assert_ne!(copied_number, number);
        let Some(RObject::Integer(v)) = heap.object_mut(copied_number) else {
            unreachable!()
        };
        v[0] = 0;
        assert!(matches!(heap.object(number),Some(RObject::Integer(v)) if v==&[42]));
    }

    #[test]
    fn nested_bytecode_and_ordinary_lists_do_not_recurse_on_the_host_stack() {
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        let depth = if cfg!(miri) { 32 } else { 4096 };
        let mut source = ValueId::NIL;
        for _ in 0..depth {
            source = heap.alloc(RObject::List(vec![source]));
        }
        for _ in 0..depth {
            source = code(&mut heap, vec![source]);
        }
        let mut value = disassemble_bytecode(&mut heap, &mut names, source).unwrap();
        for _ in 0..depth {
            value = at(&heap, at(&heap, value, 2), 0);
        }
        for _ in 0..depth {
            value = at(&heap, value, 0);
        }
        assert_eq!(value, ValueId::NIL);
    }

    #[test]
    fn disassembly_denial_releases_workspace_without_copying_a_constant() {
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        let id = code(&mut heap, vec![ValueId::NIL]);
        let before = heap.payload_bytes();
        let count = heap.live_count();
        heap.limits.memory_cap_bytes = Some(before + 1);
        assert!(disassemble_bytecode(&mut heap, &mut names, id).is_err());
        assert_eq!(heap.payload_bytes(), before);
        heap.limits.memory_cap_bytes = None;
        heap.limits.node_cap = Some(count + 3);
        assert!(disassemble_bytecode(&mut heap, &mut names, id).is_err());
        assert_eq!(heap.live_count(), count);
        assert_eq!(heap.payload_bytes(), before);
    }
}
