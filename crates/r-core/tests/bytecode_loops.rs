#![forbid(unsafe_code)]

use r_core::{
    env,
    eval::{EvalError, RSignal, jit::eval_bytecode},
    heap::Heap,
    id::ValueId,
    intern::SymbolInterner,
    object::{BytecodeChunk, RObject},
};
use std::{
    rc::Rc,
    sync::{Arc, atomic::AtomicBool},
};

fn code(heap: &mut Heap, words: &[i32], constants: &[ValueId]) -> ValueId {
    heap.alloc(RObject::Bytecode(Rc::new(BytecodeChunk {
        code: words.iter().flat_map(|word| word.to_le_bytes()).collect(),
        constants: constants.to_vec(),
    })))
}

#[test]
fn direct_loop_execution_validates_all_edges_before_assignment() {
    let mut heap = Heap::new();
    let mut names = SymbolInterner::new();
    let frame = env::new_environment(&mut heap, ValueId::EMPTY_ENV);
    let i = names.intern_symbol("i");
    let y = names.intern_symbol("y");
    let counter = heap.install_symbol_object(i, ValueId::UNBOUND, ValueId::NIL);
    let target = heap.install_symbol_object(y, ValueId::UNBOUND, ValueId::NIL);
    // Source fallback would attempt to invoke an unbound function.
    let trap = heap.alloc(RObject::Language {
        car: target,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    let values = heap.alloc(RObject::Integer(vec![21, 42]));
    let pool = [trap, values, counter, target];
    // GNU v12 for(i in values) y <- i
    let words = [12, 16, 1, 11, 0, 2, 12, 20, 2, 22, 3, 4, 12, 7, 13, 15, 1];
    for (index, wrong) in [(6, i32::MAX), (13, 8), (8, 99), (10, 1)] {
        let mut bad = words;
        bad[index] = wrong;
        let bc = code(&mut heap, &bad, &pool);
        assert!(matches!(
            eval_bytecode(&mut heap, &mut names, bc, frame),
            Err(RSignal::Error(err))
                if matches!(err.as_ref(), EvalError::Condition(message) if message == "invalid byte code constant")
        ));
        assert!(env::lookup_in_frame(&heap, frame, i).is_none());
        assert!(env::lookup_in_frame(&heap, frame, y).is_none());
    }
    let valid = code(&mut heap, &words, &pool);
    assert_eq!(
        eval_bytecode(&mut heap, &mut names, valid, frame).unwrap(),
        ValueId::NIL
    );
    assert!(!heap.eval.visible);
    for name in [i, y] {
        let binding = env::lookup_in_frame(&heap, frame, name).unwrap();
        assert!(matches!(heap.object(binding.value),Some(RObject::Integer(v)) if v==&[42]));
    }
    // GNU v12 while(y) y <- FALSE, with cancellation at the first test.
    let test = code(
        &mut heap,
        &[12, 20, 3, 3, 0, 12, 19, 22, 3, 4, 2, 1, 17, 15, 1],
        &pool,
    );
    heap.limits.cancellation = Some(Arc::new(AtomicBool::new(true)));
    assert!(matches!(
        eval_bytecode(&mut heap, &mut names, test, frame),
        Err(RSignal::Error(err))
            if matches!(err.as_ref(), EvalError::Condition(message) if message == "operation cancelled")
    ));
    assert!(heap.eval.loop_frames.is_empty());
    heap.limits.cancellation = None;
    assert_eq!(
        eval_bytecode(&mut heap, &mut names, test, frame).unwrap(),
        ValueId::NIL
    );
    assert!(!heap.eval.visible);
    let result = env::lookup_in_frame(&heap, frame, y).unwrap().value;
    assert!(matches!(heap.object(result),Some(RObject::Logical(v)) if v==&[0]));
}

#[test]
fn if_branch_setvar_at_pool_index_four_is_not_misread_as_while_loop() {
    let mut heap = Heap::new();
    let mut names = SymbolInterner::new();
    let frame = env::new_environment(&mut heap, ValueId::EMPTY_ENV);
    let x = names.intern_symbol("x");
    let x_sym = heap.install_symbol_object(x, ValueId::UNBOUND, ValueId::NIL);
    let init = heap.alloc(RObject::Integer(vec![10]));
    env::define(&mut heap, frame, x, init).unwrap();
    let dummy_call = heap.alloc(RObject::Language {
        car: x_sym,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    let one = heap.alloc(RObject::Integer(vec![1]));
    // Pool places `x_sym` at index 4 (equal to the numeric POP opcode 4).
    // `if (FALSE) x <- 1; x` emits:
    //   0: VERSION(12)
    //   1: LDFALSE(19)
    //   2: BRIFNOT(3) 2 11
    //   5: LDCONST(16) 3
    //   7: SETVAR(22) 4   <-- operand 4 == POP!
    //   9: GOTO(2) 12     <-- forward jump over LDNULL
    //  11: LDNULL(17)
    //  12: POP(4)
    //  13: GETVAR(20) 4
    //  15: RETURN(1)
    let pool = [dummy_call, dummy_call, dummy_call, one, x_sym];
    let words = [12, 19, 3, 2, 11, 16, 3, 22, 4, 2, 12, 17, 4, 20, 4, 1];
    let bc = code(&mut heap, &words, &pool);
    let value = eval_bytecode(&mut heap, &mut names, bc, frame).unwrap();
    assert!(matches!(heap.object(value), Some(RObject::Integer(v)) if v == &[10]));
}
