//! GNU v12 bytecode VM (`bcEval`) covering the complete GNU R v12 instruction
//! set: blocks, named & numeric switches, control flow, loop contexts, nested
//! `for` loops, short-circuit operators, guarded builtins, general call frames,
//! subsetting, subassignment, complex assignments, math ops, and closures.
//! Every control-flow graph is verified to a fixed point for operand stack
//! depth, `for`-loop frame depth, call-frame depth, and loop-context depth
//! before a single instruction runs.
mod decode;
mod execute;
mod execute_calls;
mod ir;
mod opcodes;
mod runtime;
mod verify;

pub(super) use decode::{decode, fragment};
pub(in crate::eval::jit) use ir::Block;
pub(super) use ir::Layout;
pub(super) use opcodes::binary;
pub(super) use runtime::assign;

#[cfg(test)]
mod tests {
    use super::super::super::SymbolInterner;
    use super::super::{BytecodeChunk, Heap, RObject, ValueId};
    use crate::eval::jit::eval_bytecode;
    use std::rc::Rc;

    #[test]
    fn block_validates_all_stores_before_execution_and_keeps_source_as_metadata() {
        let mut heap = Heap::new();
        heap.eval.jit.disable_bytecode = false;
        let mut names = SymbolInterner::new();
        let env = crate::env::new_environment(&mut heap, ValueId::EMPTY_ENV);
        let x = names.intern_symbol("x");
        let target = heap.install_symbol_object(x, ValueId::UNBOUND, ValueId::NIL);
        let value = heap.alloc(RObject::Integer(vec![42]));
        let code = |heap: &mut Heap, words: &[i32]| {
            heap.alloc(RObject::Bytecode(Rc::new(BytecodeChunk {
                code: words.iter().flat_map(|word| word.to_le_bytes()).collect(),
                constants: vec![ValueId::NIL, value, target],
            })))
        };
        // A late underflow and an invalid final index must both precede any write.
        for suffix in [[4, 17], [20, 9], [20, 1]] {
            let mut words = vec![12, 16, 1, 22, 2, 4];
            words.extend(suffix);
            words.push(1);
            let bad = code(&mut heap, &words);
            assert!(eval_bytecode(&mut heap, &mut names, bad, env).is_err());
            assert!(crate::env::lookup_in_frame(&heap, env, x).is_none());
        }
        // { x <- 42L; x }, deliberately replacing the source with NULL.
        let valid = code(&mut heap, &[12, 16, 1, 22, 2, 4, 20, 2, 1]);
        let result = eval_bytecode(&mut heap, &mut names, valid, env).unwrap();
        assert!(matches!(heap.object(result), Some(RObject::Integer(v)) if v == &[42]));
        assert!(heap.eval.visible);
        let hidden = code(&mut heap, &[12, 18, 4, 19, 22, 2, 15, 1]);
        let result = eval_bytecode(&mut heap, &mut names, hidden, env).unwrap();
        assert!(matches!(heap.object(result), Some(RObject::Logical(v)) if v == &[0]));
        assert!(!heap.eval.visible);
        heap.eval.jit.disable_bytecode = true;
        assert_eq!(
            eval_bytecode(&mut heap, &mut names, valid, env).unwrap(),
            ValueId::NIL
        );
        assert!(
            matches!(heap.object(crate::env::lookup_in_frame(&heap, env, x).unwrap().value), Some(RObject::Logical(v)) if v == &[0])
        );
    }
}
