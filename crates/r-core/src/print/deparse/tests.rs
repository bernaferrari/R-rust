use super::context::{DEPARSE_STACK_RESERVE, LAYOUT_ATOMIC_C, LAYOUT_FIRST_ELEMENT};
use super::layout::deparse_wrap_cutoff;
use super::*;
use crate::eval::EvalError;
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::RObject;

#[test]
fn data_constructor_width_uses_bytes_and_respects_the_exact_cutoff() {
    let heap = Heap::new();
    let deparse_wrap_cutoff = |text: &str, width| {
        super::layout::deparse_wrap_cutoff(&heap, text.to_string(), width).unwrap()
    };
    let list = format!("list(é = list({LAYOUT_FIRST_ELEMENT}1))");
    assert_eq!(deparse_wrap_cutoff(&list, 15), "list(é = list(1))");
    assert_eq!(deparse_wrap_cutoff(&list, 14), "list(é = list(\n    1))");
    assert_eq!(
        deparse_wrap_cutoff("list(é = list(1))", 14),
        "list(é = list(1))"
    );
    let vector = format!("c{LAYOUT_ATOMIC_C}(1, 2)");
    assert_eq!(deparse_wrap_cutoff(&vector, 6), "c(1, 2)");
}

#[test]
fn deparse_deep_lists_and_back_edges() {
    let mut heap = Heap::new();
    let interner = SymbolInterner::new();
    let one = heap.alloc(RObject::Integer(vec![1]));
    let first = heap.alloc(RObject::List(vec![one]));
    let mut root = first;
    for _ in 1..2048 {
        root = heap.alloc(RObject::List(vec![root]));
    }
    let render = |heap: &Heap| {
        try_deparse_with_width_control(heap, &interner, root, true, 500, DEFAULT_DEPARSE_OPTS)
    };
    assert_eq!(
        render(&heap)
            .unwrap()
            .split_whitespace()
            .collect::<String>(),
        format!("{}1L{}", "list(".repeat(2048), ")".repeat(2048))
    );
    assert!(deparse_is_sourceable(
        &heap,
        &interner,
        root,
        DEFAULT_DEPARSE_OPTS
    ));
    let Some(RObject::List(items)) = heap.object_mut(first) else {
        panic!()
    };
    items[0] = root;
    assert!(matches!(
        render(&heap),
        Err(EvalError::TypeError("cannot deparse a cyclic object"))
    ));
    assert!(!deparse_is_sourceable(
        &heap,
        &interner,
        root,
        DEFAULT_DEPARSE_OPTS
    ));
}

#[test]
fn standalone_walk_ignores_stale_evaluator_stack_bounds() {
    let mut heap = Heap::new();
    let interner = SymbolInterner::new();
    let one = heap.alloc(RObject::Integer(vec![1]));
    heap.limits.eval_stack_thread_remaining = 1;
    assert_eq!(deparse(&heap, &interner, one), "1L");

    heap.limits.eval_depth = 1;
    heap.limits.eval_stack_base = crate::eval::stack_watermark();
    assert!(matches!(
        try_deparse_with_control(&heap, &interner, one, DEFAULT_DEPARSE_OPTS),
        Err(EvalError::TypeError("deparse nesting too deep"))
    ));
}

#[test]
fn deparse_stack_budget_rejects_partial_results() {
    let mut heap = Heap::new();
    let interner = SymbolInterner::new();
    let one = heap.alloc(RObject::Integer(vec![1]));
    let shallow = heap.alloc(RObject::List(vec![one, one]));
    let mut root = shallow;
    for _ in 0..4096 {
        root = heap.alloc(RObject::List(vec![root, one]));
    }
    heap.limits.eval_stack_budget = Some(DEPARSE_STACK_RESERVE + 64 * 1024);
    assert!(matches!(
        try_deparse_with_control(&heap, &interner, root, DEFAULT_DEPARSE_OPTS),
        Err(EvalError::TypeError("deparse nesting too deep"))
    ));
    assert!(!deparse_is_sourceable(
        &heap,
        &interner,
        root,
        DEFAULT_DEPARSE_OPTS
    ));
    assert_eq!(deparse(&heap, &interner, root), "...");
    assert_eq!(deparse(&heap, &interner, shallow), "list(1L, 1L)");
}

#[test]
fn escaped_quotes_keep_wide_literals_intact_inside_lists() {
    let mut heap = Heap::new();
    let mut interner = SymbolInterner::new();
    let text = format!("a\"{}, y", "x".repeat(513));
    let id = interner.intern_string(&text);
    let scalar = heap.alloc(RObject::String(vec![id]));
    let list = heap.alloc(RObject::List(vec![scalar]));
    let expected = format!(r#""a\"{}, y""#, "x".repeat(513));
    let rendered = try_deparse_with_width_control(&heap, &interner, list, true, 500, 0).unwrap();
    assert_eq!(rendered, format!("list({expected})"));
    heap.limits.memory_cap_bytes = Some(heap.payload_bytes() + expected.len());
    assert_eq!(
        try_deparse_with_control(&heap, &interner, scalar, 0).unwrap(),
        expected
    );
}

#[test]
fn scalar_string_admits_only_the_escaped_literal() {
    let mut heap = Heap::new();
    let mut interner = SymbolInterner::new();
    heap.io.native_encoding = crate::locale::NativeEncoding::Utf8;
    let id = interner.intern_string("é\n\t\r\"\\");
    let value = heap.alloc(RObject::String(vec![id]));
    let expected = r#""é\n\t\r\"\\""#;
    let before = heap.payload_bytes();
    heap.limits.memory_cap_bytes = Some(before + expected.len() - 1);
    assert_eq!(
        try_deparse_with_control(&heap, &interner, value, 0),
        Err(EvalError::TypeError("memory limit exceeded"))
    );
    heap.limits.memory_cap_bytes = Some(before + expected.len());
    assert_eq!(
        try_deparse_with_control(&heap, &interner, value, 0).unwrap(),
        expected
    );
    assert_eq!(heap.payload_bytes(), before);
}

#[test]
fn marked_literals_admit_the_exact_native_representation() {
    use crate::intern::EncMark;
    use crate::locale::NativeEncoding::{Ascii, Utf8};

    let mut heap = Heap::new();
    let mut interner = SymbolInterner::new();
    for (native, bytes, mark, expected) in [
        (Ascii, "é".as_bytes(), EncMark::Unknown, r#""\303\251""#),
        (Ascii, "é".as_bytes(), EncMark::Utf8, r#""<U+00E9>""#),
        (Ascii, "é".as_bytes(), EncMark::Latin1, r#""<c3><a9>""#),
        (Ascii, "é".as_bytes(), EncMark::Bytes, r#""\\xc3\\xa9""#),
        (Utf8, "é".as_bytes(), EncMark::Latin1, r#""Ã©""#),
        (Utf8, b"\xff\xe9", EncMark::Unknown, r#""\xff\xe9""#),
        (Utf8, b"\"\xe9", EncMark::Bytes, r#""\"\\xe9\0""#),
        (Utf8, "אבג".as_bytes(), EncMark::Utf8, r#""אבג""#),
    ] {
        heap.io.native_encoding = native;
        let id = interner.intern_bytes_marked(bytes, mark);
        let value = heap.alloc(RObject::String(vec![id]));
        let before = heap.payload_bytes();
        let render =
            |heap: &Heap| try_deparse_with_width_control(heap, &interner, value, true, 1, 0);
        heap.limits.memory_cap_bytes = Some(before + expected.len() - 1);
        assert_eq!(
            render(&heap),
            Err(EvalError::TypeError("memory limit exceeded"))
        );
        heap.limits.memory_cap_bytes = Some(before + expected.len());
        assert_eq!(render(&heap).unwrap(), expected);
        assert_eq!(heap.payload_bytes(), before);
        heap.limits.memory_cap_bytes = None;
    }
}

#[test]
fn array_elements_keep_distinct_marks_on_identical_bytes() {
    use crate::intern::EncMark;
    let mut heap = Heap::new();
    heap.io.native_encoding = crate::locale::NativeEncoding::Ascii;
    let mut interner = SymbolInterner::new();
    let ids = [
        EncMark::Unknown,
        EncMark::Utf8,
        EncMark::Latin1,
        EncMark::Bytes,
    ]
    .map(|mark| interner.intern_string_marked("é", mark));
    let object = heap.alloc(RObject::String(ids.to_vec()));
    let dim = heap.alloc(RObject::Integer(vec![2, 2]));
    let tag = install_symbol(&mut heap, &mut interner, "dim");
    let node = heap.alloc(RObject::Pairlist {
        car: dim,
        cdr: ValueId::NIL,
        tag,
    });
    heap.get_mut(object).unwrap().attrib = node;
    assert_eq!(
        deparse_with_width(&heap, &interner, object, false, 500),
        r#"structure(c("\303\251", "<U+00E9>", "<c3><a9>", "\\xc3\\xa9"), dim = c(2L, 2L))"#
    );

    let repeated = heap.alloc(RObject::String(vec![ids[3]; 256]));
    let before = heap.payload_bytes();
    heap.limits.memory_cap_bytes = Some(before + 256 * 11);
    assert_eq!(
        try_deparse_with_control(&heap, &interner, repeated, 0),
        Err(EvalError::TypeError("memory limit exceeded"))
    );
    assert_eq!(heap.payload_bytes(), before);
}

#[test]
fn dense_element_tables_obey_the_owner_limit_but_compact_ranges_do_not_need_one() {
    let mut heap = Heap::new();
    let interner = SymbolInterner::new();
    let dense = heap.alloc(RObject::Integer(vec![1; 1024]));
    let range = heap.alloc(RObject::Integer((1..=1024).collect()));
    let before = heap.payload_bytes();
    heap.limits.memory_cap_bytes = Some(before + 8192);
    let render = |id| try_deparse_with_width_control(&heap, &interner, id, true, 500, 0);
    assert_eq!(
        render(dense),
        Err(EvalError::TypeError("memory limit exceeded"))
    );
    assert_eq!(render(range).unwrap(), "1:1024");
    assert_eq!(heap.payload_bytes(), before);
}

#[test]
fn layout_growth_obeys_the_owner_limit() {
    let mut heap = Heap::new();
    let flat = format!("{}x{}", "f(x, ".repeat(160), ")".repeat(160));
    let before = heap.payload_bytes();
    // Both flat and the initial output fit. Indentation does not.
    heap.limits.memory_cap_bytes = Some(before + 4096);
    assert_eq!(
        deparse_wrap_cutoff(&heap, flat.clone(), 1),
        Err(EvalError::TypeError("memory limit exceeded"))
    );
    heap.limits.memory_cap_bytes = None;
    assert!(deparse_wrap_cutoff(&heap, flat, 1).unwrap().len() > 4096);
    assert_eq!(heap.payload_bytes(), before);
}

#[test]
fn deparse_shared_subtrees_stop_at_the_owner_limit() {
    let mut heap = Heap::new();
    let interner = SymbolInterner::new();
    let leaf = heap.alloc(RObject::Integer(vec![1]));
    let mut root = leaf;
    for _ in 0..20 {
        root = heap.alloc(RObject::List(vec![root, root]));
    }
    let before = heap.payload_bytes();
    heap.limits.memory_cap_bytes = Some(before + 1024);
    assert_eq!(
        try_deparse_with_control(&heap, &interner, root, DEFAULT_DEPARSE_OPTS),
        Err(EvalError::TypeError("memory limit exceeded"))
    );
    assert_eq!(heap.payload_bytes(), before);
    assert_eq!(
        try_deparse_with_control(&heap, &interner, leaf, DEFAULT_DEPARSE_OPTS).unwrap(),
        "1L"
    );
}

#[test]
fn reject_cycles_in_pairlists_call_arguments_and_attributes() {
    let mut heap = Heap::new();
    let interner = SymbolInterner::new();
    let value = heap.alloc(RObject::Integer(vec![1]));
    let cell = heap.alloc(RObject::Pairlist {
        car: value,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    let call = heap.alloc(RObject::Language {
        car: value,
        cdr: cell,
        tag: ValueId::NIL,
    });
    let Some(RObject::Pairlist { cdr, .. }) = heap.object_mut(cell) else {
        panic!()
    };
    *cdr = cell;
    let attributed = heap.alloc(RObject::Integer(vec![2]));
    heap.get_mut(attributed).unwrap().attrib = cell;
    for root in [cell, call, attributed] {
        assert_eq!(
            try_deparse_with_control(&heap, &interner, root, DEFAULT_DEPARSE_OPTS),
            Err(EvalError::TypeError("cannot deparse a cyclic object"))
        );
        assert!(!deparse_is_sourceable(
            &heap,
            &interner,
            root,
            DEFAULT_DEPARSE_OPTS
        ));
    }
    assert_eq!(
        try_deparse_with_control(&heap, &interner, value, DEFAULT_DEPARSE_OPTS).unwrap(),
        "1L"
    );
}

#[test]
fn deparse_cycle_is_local_to_the_live_path() {
    use crate::gc::{RootSet, collect};
    use crate::roots::{RootStack, RootTable};
    let mut heap = Heap::new();
    let interner = SymbolInterner::new();
    let one = heap.alloc(RObject::Integer(vec![1]));
    let child = heap.alloc(RObject::List(vec![one]));
    let root = heap.alloc(RObject::List(vec![child, child]));
    let render =
        |heap: &Heap| try_deparse_with_control(heap, &interner, root, DEFAULT_DEPARSE_OPTS);
    let expected = "list(list(1L), list(1L))";
    assert_eq!(render(&heap).unwrap(), expected);
    let Some(RObject::List(items)) = heap.object_mut(child) else {
        panic!()
    };
    items[0] = root;
    let stack = RootStack::new();
    let table = RootTable::new();
    collect(
        &mut heap,
        &RootSet {
            stack: &stack,
            table: &table,
            extra: &[root, one],
        },
    );
    assert!(matches!(
        render(&heap),
        Err(EvalError::TypeError("cannot deparse a cyclic object"))
    ));
    assert_eq!(deparse(&heap, &interner, root), "...");
    assert!(!deparse_is_sourceable(
        &heap,
        &interner,
        root,
        DEFAULT_DEPARSE_OPTS
    ));
    let Some(RObject::List(items)) = heap.object_mut(child) else {
        panic!()
    };
    items[0] = one;
    assert_eq!(render(&heap).unwrap(), expected);
    collect(
        &mut heap,
        &RootSet {
            stack: &stack,
            table: &table,
            extra: &[],
        },
    );
    assert!(heap.object(root).is_none());
    assert!(heap.object(child).is_none());
}

fn parse_one(source: &str, heap: &mut Heap, interner: &mut SymbolInterner) -> ValueId {
    crate::parser::parse_native_expressions(source, heap, interner)
        .expect("test source parses")
        .remove(0)
}

#[test]
fn break_and_next_parse_as_zero_argument_keyword_forms() {
    for keyword in ["break", "next"] {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let expr = parse_one(keyword, &mut heap, &mut interner);
        let Some(RObject::Language { cdr, .. }) = heap.object(expr) else {
            panic!("loop control parses as a language object");
        };
        assert_eq!(*cdr, ValueId::NIL);
        assert_eq!(crate::prim::vector_length(&heap, expr), Some(1));
        assert_eq!(deparse(&heap, &interner, expr), keyword);

        let empty_call = parse_one(&format!("{keyword}()"), &mut heap, &mut interner);
        assert_eq!(crate::prim::vector_length(&heap, empty_call), Some(1));
        assert_eq!(
            deparse(&heap, &interner, empty_call),
            format!("({keyword})()")
        );

        let null_call = parse_one(&format!("{keyword}(NULL)"), &mut heap, &mut interner);
        assert_eq!(crate::prim::vector_length(&heap, null_call), Some(2));
        assert_eq!(
            deparse(&heap, &interner, null_call),
            format!("({keyword})(NULL)")
        );
    }
}

#[test]
fn subscript_and_grouped_heads_do_not_gain_parentheses() {
    let mut heap = Heap::new();
    let mut interner = SymbolInterner::new();
    for source in [
        "value[[3L]](cond)",
        "x[1](y)",
        "x[[1L]][[2L]](y)",
        "(x + y)(a)",
        "(x)(a)",
        "(x[[1L]]())(y)",
    ] {
        let expr = parse_one(source, &mut heap, &mut interner);
        assert_eq!(deparse(&heap, &interner, expr), source);
    }
}

#[test]
fn percent_operators_respect_arity_tags_and_precedence() {
    let mut heap = Heap::new();
    let mut interner = SymbolInterner::new();
    for (input, expected) in [
        ("x %% y %/% z", "x%%y%/%z"),
        ("a %% (b * c)", "a%%(b * c)"),
        ("1i %*% x", "(0+1i) %*% x"),
        ("x + 1i", "x + (0+1i)"),
        ("1i + x", "0+1i + x"),
        ("1i < x", "0+1i < x"),
        ("x %*% y", "x %*% y"),
        ("x %custom% y", "x %custom% y"),
        ("`%in%`(x = a, b)", "`%in%`(x = a, b)"),
        ("`%/%`(x)", "`%/%`(x)"),
    ] {
        let expr = parse_one(input, &mut heap, &mut interner);
        assert_eq!(
            deparse_with_width(&heap, &interner, expr, false, 60),
            expected
        );
    }
}

#[test]
fn width_cutoff_breaks_spaced_binary_operators() {
    let mut heap = Heap::new();
    let mut interner = SymbolInterner::new();
    let expr = parse_one(
        "aaaaaaaaaa + bbbbbbbbbb + cccccccccc + dddddddddd + eeeeeeeeee + ffffffffff",
        &mut heap,
        &mut interner,
    );
    assert_eq!(
        deparse_with_width(&heap, &interner, expr, false, 60),
        "aaaaaaaaaa + bbbbbbbbbb + cccccccccc + dddddddddd + eeeeeeeeee + \n    ffffffffff"
    );
}

#[test]
fn binary_width_frames_do_not_indent_their_first_line() {
    let mut heap = Heap::new();
    let mut interner = SymbolInterner::new();
    let expr = parse_one(
        "function(x) { x <- aaaaaaaaaa + bbbbbbbbbb + cccccccccc + dddddddddd + eeeeeeeeee; x }",
        &mut heap,
        &mut interner,
    );
    assert_eq!(
        deparse_with_width(&heap, &interner, expr, false, 40),
        "function(x) {\n    x <- aaaaaaaaaa + bbbbbbbbbb + cccccccccc + \n        dddddddddd + eeeeeeeeee\n    x\n}"
    );
}

fn install_symbol(heap: &mut Heap, interner: &mut SymbolInterner, name: &str) -> ValueId {
    let sym = interner.intern_symbol(name);
    heap.alloc(RObject::Symbol {
        name: sym,
        value: ValueId::NIL,
        internal: ValueId::NIL,
    })
}

#[test]
fn pairlist_keeps_tags_and_only_shows_attributes_when_requested() {
    let mut heap = Heap::new();
    let mut names = SymbolInterner::new();
    let tag = install_symbol(&mut heap, &mut names, "a");
    let car = heap.alloc(RObject::Real(vec![1.0]));
    let obj = heap.alloc(RObject::Pairlist {
        car,
        cdr: ValueId::NIL,
        tag,
    });
    let tag = install_symbol(&mut heap, &mut names, "m");
    let car = heap.alloc(RObject::Real(vec![3.0]));
    let attr = heap.alloc(RObject::Pairlist {
        car,
        cdr: ValueId::NIL,
        tag,
    });
    heap.get_mut(obj).unwrap().attrib = attr;
    for opts in [0, NICE_NAMES] {
        assert_eq!(
            deparse_with_control(&heap, &names, obj, opts),
            "pairlist(a = 1)"
        );
        assert_eq!(
            deparse_with_control(&heap, &names, obj, opts | SHOWATTRIBUTES),
            "structure(pairlist(a = 1), m = 3)"
        );
    }
    let tag = install_symbol(&mut heap, &mut names, "srcref");
    if let Some(RObject::Pairlist { tag: key, .. }) = heap.object_mut(attr) {
        *key = tag;
    }
    assert_eq!(
        deparse_with_control(&heap, &names, obj, SHOWATTRIBUTES),
        "structure(pairlist(a = 1))"
    );
    assert_eq!(deparse(&heap, &names, obj), "pairlist(a = 1)");
}

#[test]
fn tagged_argument_equals_is_not_a_binary_width_break() {
    let mut heap = Heap::new();
    let mut interner = SymbolInterner::new();
    let lengths = heap.alloc(RObject::Integer(vec![2, 3, 1]));
    let values = heap.alloc(RObject::Real(vec![1.0, 2.0, 3.0]));
    let object = heap.alloc(RObject::List(vec![lengths, values]));
    let names_value = heap.alloc(RObject::String(vec![
        interner.intern_string("lengths"),
        interner.intern_string("values"),
    ]));
    let class_value = heap.alloc(RObject::String(vec![interner.intern_string("rle")]));
    let names_tag = install_symbol(&mut heap, &mut interner, "names");
    let class_tag = install_symbol(&mut heap, &mut interner, "class");
    let class_node = heap.alloc(RObject::Pairlist {
        car: class_value,
        cdr: ValueId::NIL,
        tag: class_tag,
    });
    let names_node = heap.alloc(RObject::Pairlist {
        car: names_value,
        cdr: class_node,
        tag: names_tag,
    });
    heap.get_mut(object).expect("list object").attrib = names_node;

    assert_eq!(
        deparse_with_width(&heap, &interner, object, false, 60),
        "structure(list(lengths = c(2L, 3L, 1L), values = c(1, 2, 3)), class = \"rle\")"
    );
}

#[test]
fn dim_attribute_equals_is_not_a_binary_width_break() {
    let mut heap = Heap::new();
    let mut interner = SymbolInterner::new();
    let object = heap.alloc(RObject::Real(vec![
        0.0, 1.0, 0.0, 2.0, 1.0, 0.0, 2.0, 0.0, 0.0, 3.0, 0.0, 4.0, 3.0, 0.0, 4.0, 0.0,
    ]));
    let dim_value = heap.alloc(RObject::Integer(vec![4, 4]));
    let dim_tag = install_symbol(&mut heap, &mut interner, "dim");
    let dim_node = heap.alloc(RObject::Pairlist {
        car: dim_value,
        cdr: ValueId::NIL,
        tag: dim_tag,
    });
    heap.get_mut(object).expect("real object").attrib = dim_node;

    assert_eq!(
        deparse_with_width(&heap, &interner, object, false, 60),
        "structure(c(0, 1, 0, 2, 1, 0, 2, 0, 0, 3, 0, 4, 3, 0, 4, 0), dim = c(4L, \n4L))"
    );
}

#[test]
fn assignment_operators_do_not_width_break() {
    let mut heap = Heap::new();
    let mut interner = SymbolInterner::new();
    let expr = parse_one(
        "aaaaaaaaaa <- bbbbbbbbbb <- cccccccccc <- dddddddddd <- eeeeeeeeee <- ffffffffff",
        &mut heap,
        &mut interner,
    );
    assert_eq!(
        deparse_with_width(&heap, &interner, expr, false, 60),
        "aaaaaaaaaa <- bbbbbbbbbb <- cccccccccc <- dddddddddd <- eeeeeeeeee <- ffffffffff"
    );
}
