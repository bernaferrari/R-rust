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
        assert!(matches!(eval_bytecode(&mut heap,&mut names,bc,frame),
            Err(RSignal::Error(EvalError::Condition(message))) if message=="invalid byte code constant"));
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
    assert!(matches!(eval_bytecode(&mut heap,&mut names,test,frame),
        Err(RSignal::Error(EvalError::Condition(message))) if message=="operation cancelled"));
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
