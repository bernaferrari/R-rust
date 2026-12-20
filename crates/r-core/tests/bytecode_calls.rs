#![forbid(unsafe_code)]

use r_core::{
    env,
    eval::{EvalError, RSignal, jit::eval_bytecode},
    heap::Heap,
    id::ValueId,
    intern::SymbolInterner,
    object::{BytecodeChunk, RObject},
    parser::parse_native_expressions,
};
use std::rc::Rc;

fn code(heap: &mut Heap, words: &[i32], constants: &[ValueId]) -> ValueId {
    heap.alloc(RObject::Bytecode(Rc::new(BytecodeChunk {
        code: words.iter().flat_map(|word| word.to_le_bytes()).collect(),
        constants: constants.to_vec(),
    })))
}

#[test]
fn calls_follow_encoded_arguments_not_retained_syntax() {
    let mut heap = Heap::new();
    let mut names = SymbolInterner::new();
    let frame = env::new_environment(&mut heap, ValueId::EMPTY_ENV);
    let pool = parse_native_expressions(
        "trap(); target; a; b; unbound; 41L; 42L",
        &mut heap,
        &mut names,
    )
    .unwrap();
    let mut formals = ValueId::NIL;
    for tag in [pool[3], pool[2]] {
        formals = heap.alloc(RObject::Pairlist {
            car: pool[5],
            tag,
            cdr: formals,
        });
    }
    let target = heap.alloc(RObject::Closure {
        formals,
        body: pool[3],
        env: frame,
    });
    env::define(&mut heap, frame, names.intern_symbol("target"), target).unwrap();
    let mut pool = pool;
    let promise = code(&mut heap, &[12, 20, 0, 1], &[pool[4]]);
    pool.push(promise);

    // Every stream retains the unbound trap() source, including CALL's
    // metadata. A fallback, positional matching or premature forcing fails.
    for (words, expected) in [
        (&[12, 23, 1, 38, 0, 1][..], 41),
        (&[12, 23, 1, 34, 6, 31, 3, 29, 7, 31, 2, 38, 0, 1], 42),
        (&[12, 23, 1, 30, 31, 3, 29, 7, 31, 2, 38, 0, 1], 41),
        (&[12, 23, 1, 34, 6, 31, 3, 38, 0, 4, 23, 1, 38, 0, 1], 41),
    ] {
        let bc = code(&mut heap, words, &pool);
        let result = eval_bytecode(&mut heap, &mut names, bc, frame).unwrap();
        assert!(matches!(heap.object(result), Some(RObject::Integer(v)) if v==&[expected]));
    }
    for (opcode, expected) in [(35, None), (36, Some(1)), (37, Some(0))] {
        let bc = code(&mut heap, &[12, 23, 1, opcode, 31, 3, 38, 0, 1], &pool);
        let result = eval_bytecode(&mut heap, &mut names, bc, frame).unwrap();
        match expected {
            Some(flag) => {
                assert!(matches!(heap.object(result), Some(RObject::Logical(v)) if v==&[flag]))
            }
            None => assert_eq!(result, ValueId::NIL),
        }
    }

    // for (i in values) y <- target(b=i); y. A bad tag in the body
    // must be rejected before STARTFOR binds even its first i.
    pool.push(heap.alloc(RObject::Integer(vec![5, 8])));
    let locals = parse_native_expressions("i; y", &mut heap, &mut names).unwrap();
    pool.push(locals[0]);
    pool.push(code(&mut heap, &[12, 20, 0, 1], &[locals[0]]));
    pool.push(locals[1]);
    let words = [
        12, 16, 8, 11, 0, 9, 18, 23, 1, 29, 10, 31, 3, 38, 0, 22, 11, 4, 12, 7, 13, 4, 20, 11, 1,
    ];
    let mut bad = words;
    bad[12] = 6;
    let bc = code(&mut heap, &bad, &pool);
    assert!(eval_bytecode(&mut heap, &mut names, bc, frame).is_err());
    assert!(env::lookup_in_frame(&heap, frame, names.intern_symbol("i")).is_none());
    let bc = code(&mut heap, &words, &pool);
    let result = eval_bytecode(&mut heap, &mut names, bc, frame).unwrap();
    assert!(matches!(heap.object(result), Some(RObject::Integer(v)) if v==&[8]));
}

#[test]
fn invalid_frames_fail_before_any_assignment_or_lookup() {
    let mut heap = Heap::new();
    let mut names = SymbolInterner::new();
    let frame = env::new_environment(&mut heap, ValueId::EMPTY_ENV);
    let pool =
        parse_native_expressions("trap(); absent; changed; 41L", &mut heap, &mut names).unwrap();
    let changed = names.intern_symbol("changed");
    for args in [
        &[31, 2][..],           // SETTAG without an argument
        &[34, 3, 31, 2, 31, 2], // two tags on one cell
        &[32, 31, 2],           // DODOTS does not make a taggable cell
        &[34, 3, 31, 3],        // non-symbol tag
        &[34, -1],
        &[29, 3], // MAKEPROM requires nested bytecode
        &[34, 3, 31, i32::MAX],
    ] {
        let mut words = vec![12, 16, 3, 22, 2, 4, 23, 1];
        words.extend_from_slice(args);
        words.extend_from_slice(&[38, 0, 1]);
        let bc = code(&mut heap, &words, &pool);
        assert!(matches!(
            eval_bytecode(&mut heap, &mut names, bc, frame),
            Err(RSignal::Error(err))
                if matches!(err.as_ref(), EvalError::Condition(message) if message == "invalid byte code constant")
        ));
        assert!(env::lookup_in_frame(&heap, frame, changed).is_none());
    }
}

// GNU v12 layouts from compiler::disassemble with constants re-indexed
// and source slot zero replaced by an unbound call.
#[test]
fn branches_unwind_only_the_matching_loop_and_preserve_results() {
    let mut heap = Heap::new();
    let mut names = SymbolInterner::new();
    let frame = env::new_environment(&mut heap, ValueId::EMPTY_ENV);
    let mut pool = parse_native_expressions("trap(); x; i; 7L; 2L", &mut heap, &mut names).unwrap();
    let x = names.intern_symbol("x");
    let i = names.intern_symbol("i");
    pool.push(heap.alloc(RObject::Integer(vec![1, 0, 1])));
    // for (i in values) {if (i) next; break}; i
    let mixed = [
        12, 16, 5, 11, 0, 2, 21, 20, 2, 3, 0, 16, 2, 21, 2, 17, 17, 4, 2, 23, 4, 12, 7, 13, 4, 20,
        2, 1,
    ];
    for (index, wrong) in [(11, 13), (13, 22), (15, 19), (19, 24), (11, i32::MAX)] {
        let mut bad = mixed;
        bad[index] = wrong;
        let bc = code(&mut heap, &bad, &pool);
        assert!(matches!(
            eval_bytecode(&mut heap, &mut names, bc, frame),
            Err(RSignal::Error(err))
                if matches!(err.as_ref(), EvalError::Condition(message) if message == "invalid byte code constant")
        ));
        assert!(env::lookup_in_frame(&heap, frame, i).is_none());
    }
    let bc = code(&mut heap, &mixed, &pool);
    let result = eval_bytecode(&mut heap, &mut names, bc, frame).unwrap();
    assert!(matches!(heap.object(result), Some(RObject::Integer(v)) if v==&[0]));
    // for (i in values) if(i) return(7L); 2L
    let early = [
        12, 16, 5, 11, 0, 2, 19, 20, 2, 3, 0, 17, 16, 3, 1, 2, 18, 17, 4, 12, 7, 13, 4, 16, 4, 1,
    ];
    for (input, expected) in [(vec![0, 1, 0], 7), (vec![0], 2), (vec![], 2)] {
        pool[5] = heap.alloc(RObject::Integer(input));
        let bc = code(&mut heap, &early, &pool);
        let result = eval_bytecode(&mut heap, &mut names, bc, frame).unwrap();
        assert!(matches!(heap.object(result), Some(RObject::Integer(v)) if v==&[expected]));
        assert!(heap.eval.loop_frames.is_empty());
    }
    // while(x) { x <- FALSE; next }; x
    env::define(&mut heap, frame, x, pool[3]).unwrap();
    let bc = code(
        &mut heap,
        &[
            12, 20, 1, 3, 0, 15, 19, 22, 1, 4, 2, 1, 4, 2, 1, 17, 4, 20, 1, 1,
        ],
        &pool,
    );
    let result = eval_bytecode(&mut heap, &mut names, bc, frame).unwrap();
    assert!(matches!(heap.object(result),Some(RObject::Logical(v)) if v==&[0]));
    assert!(heap.eval.loop_frames.is_empty());
    // if(x) return(7L); 2L
    let bc = code(
        &mut heap,
        &[12, 20, 1, 3, 0, 11, 16, 3, 1, 2, 12, 17, 4, 16, 4, 1],
        &pool,
    );
    let result = eval_bytecode(&mut heap, &mut names, bc, frame).unwrap();
    assert!(matches!(heap.object(result),Some(RObject::Integer(v)) if v==&[2]));
    env::define(&mut heap, frame, x, pool[3]).unwrap();
    let result = eval_bytecode(&mut heap, &mut names, bc, frame).unwrap();
    assert!(matches!(heap.object(result),Some(RObject::Integer(v)) if v==&[7]));
}
