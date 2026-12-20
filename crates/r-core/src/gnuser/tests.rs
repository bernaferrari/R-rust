use super::decode_compound::read_bytecode;
use super::reader::{Reader, read_length};
use super::wire::Buffer;
use super::{
    PERSISTSXP, WireFormat, decode_rds, decode_rds_stream, decode_rds_with_persistent_resolver,
    encode_public, encode_rds, encode_rds_with_persistent_namer, stream_header,
};
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::{ExternalPointer, RObject};

#[test]
fn bytecode_work_stack_and_reference_slots_are_bounded_before_growth() {
    let decode = |heap: &mut Heap, bytes: &[u8]| {
        let mut input = bytes;
        let mut names = SymbolInterner::new();
        let mut reader = Reader::new(heap, &mut input, bytes.len(), 0, None);
        read_bytecode(heap, &mut names, &mut reader, ValueId::NIL, &|_| None)
    };
    let mut heap = Heap::new();
    let depth = if cfg!(miri) { 32 } else { 4096 };
    let mut words = vec![1_i32];
    for _ in 0..depth {
        // One INTSXP and a pool containing one nested BCODESXP.
        words.extend([13, 3, 12, 17, 1, 1, 21]);
    }
    words.pop();
    words.extend([0, 254]);
    let wire = words
        .into_iter()
        .flat_map(i32::to_be_bytes)
        .collect::<Vec<_>>();
    let before = heap.payload_bytes();
    heap.limits.memory_cap_bytes = Some(before + 1024);
    assert!(decode(&mut heap, &wire).is_none());
    assert!(heap.payload_bytes() <= before + 1024);
    assert!(!heap.limits.memory_cap_tripped);
    heap.limits.memory_cap_bytes = None;
    assert!(decode(&mut heap, &wire).is_some());
    let mut invalid = wire;
    invalid[..4].copy_from_slice(&i32::MAX.to_be_bytes());
    let count = heap.live_count();
    assert!(decode(&mut heap, &invalid).is_none());
    assert_eq!(count, heap.live_count());
}

#[test]
fn streamed_rds_crosses_refills_and_reports_logical_consumption() {
    struct ShortReads<'a>(&'a [u8]);
    impl std::io::Read for ShortReads<'_> {
        fn read(&mut self, dst: &mut [u8]) -> std::io::Result<usize> {
            let n = dst.len().min(3);
            std::io::Read::read(&mut self.0, &mut dst[..n])
        }
    }
    let mut heap = Heap::new();
    let mut names = SymbolInterner::new();
    let text = names.intern_string(&"ab\t\\\u{0001}\n".repeat(2400));
    let chars = heap.alloc(RObject::String(vec![text]));
    let raw = heap.alloc(RObject::Raw(vec![0xa5; 18_123]));
    let reals = heap.alloc(RObject::Real(vec![1.25, -8.625, f64::INFINITY]));
    let values = heap.alloc(RObject::List(vec![chars, raw, reals]));
    for format in [
        WireFormat::Xdr,
        WireFormat::Binary,
        WireFormat::Ascii,
        WireFormat::AsciiHex,
    ] {
        let mut bytes = encode_rds(&heap, &names, values, format, 3, &|_| None);
        let expected = bytes.clone();
        bytes.extend_from_slice(b"next");
        let (_, consumed) =
            decode_rds(&mut heap, &mut names, &bytes, ValueId::NIL, &|_| None).unwrap();
        let (out, n) = decode_rds_stream(
            &mut heap,
            &mut names,
            || ShortReads(&bytes),
            Some(bytes.len()),
            ValueId::NIL,
            &|_| None,
            None,
        )
        .unwrap()
        .unwrap();
        assert_eq!(n, consumed);
        assert_eq!(
            encode_rds(&heap, &names, out, format, 3, &|_| None),
            expected
        );
    }
}

#[test]
fn stream_checks_the_real_extent_and_pending_containers_before_reserving() {
    let mut heap = Heap::new();
    let mut names = SymbolInterner::new();
    let payload = heap.alloc(RObject::Raw(vec![42; 20_000]));
    let root = heap.alloc(RObject::List(vec![payload]));
    let bytes = encode_rds(&heap, &names, root, WireFormat::Xdr, 3, &|_| None);
    let before = heap.payload_bytes();
    let decode = |heap: &mut Heap, names: &mut SymbolInterner, data: &[u8], size| {
        decode_rds_stream(heap, names, || data, size, ValueId::NIL, &|_| None, None)
    };
    assert!(decode(&mut heap, &mut names, &bytes, Some(usize::MAX)).is_err());
    assert!(decode(&mut heap, &mut names, &bytes, Some(bytes.len() - 1)).is_err());
    assert!(
        decode(&mut heap, &mut names, &bytes[..bytes.len() - 1], None)
            .unwrap()
            .is_none()
    );
    assert_eq!(heap.payload_bytes(), before);
    heap.limits.memory_cap_bytes = Some(before + 8192 + 20_000 + 7);
    assert!(
        decode(&mut heap, &mut names, &bytes, None)
            .unwrap()
            .is_none()
    );
    assert_eq!(heap.payload_bytes(), before);
    assert!(!heap.limits.memory_cap_tripped);
    heap.limits.memory_cap_bytes = Some(before + 8192 + 20_000 + 8);
    let (_, consumed) = decode(&mut heap, &mut names, &bytes, None)
        .unwrap()
        .unwrap();
    assert_eq!(consumed, bytes.len());
    assert_eq!(heap.payload_bytes(), before + 20_000 + 8);
}

#[test]
fn persistent_environment_hook_round_trips_identity() {
    let mut heap = Heap::new();
    let mut interner = SymbolInterner::new();
    let source_env = crate::env::new_environment(&mut heap, ValueId::EMPTY_ENV);
    let pair = heap.alloc(RObject::List(vec![source_env, source_env]));
    let namer =
        |value: ValueId| (value == source_env).then(|| vec!["env".to_string(), "1".to_string()]);
    let bytes = encode_rds_with_persistent_namer(
        &heap,
        &interner,
        pair,
        WireFormat::Xdr,
        3,
        &|_| None,
        Some(&namer),
    );
    // Two occurrences cross as two PERSISTSXP items exactly as GNU's
    // hook-before-reference-check order arranges; the restore hook is
    // responsible for identity unification.
    assert_eq!(
        bytes
            .windows(4)
            .filter(|w| *w == PERSISTSXP.to_be_bytes())
            .count(),
        2
    );

    let mut decode_heap = Heap::new();
    let placeholder = crate::env::new_environment(&mut decode_heap, ValueId::EMPTY_ENV);
    let resolver = |names: &[String]| (names == ["env", "1"]).then_some(placeholder);
    let (decoded, _) = decode_rds_with_persistent_resolver(
        &mut decode_heap,
        &mut interner,
        &bytes,
        ValueId::EMPTY_ENV,
        &|_| None,
        Some(&resolver),
    )
    .expect("persistent stream decodes");
    let Some(RObject::List(items)) = decode_heap.object(decoded) else {
        panic!("persistent round trip root is a list");
    };
    assert_eq!(items.as_slice(), &[placeholder, placeholder]);
}

#[test]
fn external_pointer_and_weakref_shells_cross_the_wire() {
    let mut heap = Heap::new();
    let mut interner = SymbolInterner::new();
    let tag = heap.alloc(RObject::String(vec![interner.intern_string("tag")]));
    let protected = heap.alloc(RObject::Integer(vec![7]));
    let pointer = heap.alloc(RObject::External(std::rc::Rc::new(ExternalPointer {
        protected,
        tag,
    })));
    let weakref = heap.alloc(RObject::WeakRef {
        key: tag,
        value: protected,
        finalizer: ValueId::NIL,
        on_exit: true,
    });
    let root = heap.alloc(RObject::List(vec![pointer, pointer, weakref, weakref]));
    let bytes = encode_rds(&heap, &interner, root, WireFormat::Xdr, 3, &|_| None);
    let mut decode_heap = Heap::new();
    let mut decode_interner = SymbolInterner::new();
    let (decoded, _) = decode_rds(
        &mut decode_heap,
        &mut decode_interner,
        &bytes,
        ValueId::EMPTY_ENV,
        &|_| None,
    )
    .expect("reference-object stream decodes");
    let Some(RObject::List(items)) = decode_heap.object(decoded).cloned() else {
        panic!("reference-object round trip root is a list");
    };
    assert_eq!(
        items[0], items[1],
        "external pointers use the reference lattice"
    );
    assert_eq!(
        items[2], items[3],
        "weak references use the reference lattice"
    );
    let Some(RObject::External(payload)) = decode_heap.object(items[0]) else {
        panic!("first item is an external pointer");
    };
    let pointer = payload
        .downcast_ref::<ExternalPointer>()
        .expect("external payload");
    assert!(
        matches!(decode_heap.object(pointer.protected), Some(RObject::Integer(v)) if v == &vec![7])
    );
    assert!(
        matches!(decode_heap.object(items[2]), Some(RObject::WeakRef { key, .. }) if *key == ValueId::NIL)
    );
}

#[test]
fn gnu_compiled_closure_round_trip_is_byte_exact() {
    let bytes =
        include_bytes!("../../../r-runtime/tests/fixtures/gnu-bytecode-calls/identity-promise.rds");
    let mut heap = Heap::new();
    let mut interner = SymbolInterner::new();
    let (decoded, consumed) = decode_rds(
        &mut heap,
        &mut interner,
        bytes,
        ValueId::GLOBAL_ENV,
        &|_| None,
    )
    .expect("GNU compiled closure decodes");
    assert_eq!(consumed, bytes.len());
    let encoded = encode_rds(&heap, &interner, decoded, WireFormat::Xdr, 2, &|_| None);
    assert_eq!(encoded, bytes);
}

#[test]
fn version_three_identifies_the_writing_session_in_every_container() {
    use crate::locale::NativeEncoding;
    let mut heap = Heap::new();
    let mut names = SymbolInterner::new();
    let ascii = if cfg!(all(target_os = "linux", target_env = "gnu")) {
        "ANSI_X3.4-1968"
    } else if cfg!(windows) {
        "ASCII"
    } else {
        "US-ASCII"
    };
    let latin1 = if cfg!(windows) {
        "CP1252"
    } else {
        "ISO-8859-1"
    };
    for (native, label) in [
        (NativeEncoding::Ascii, ascii),
        (NativeEncoding::Utf8, "UTF-8"),
        (NativeEncoding::Latin1, latin1),
    ] {
        heap.io.native_encoding = native;
        for fmt in [
            WireFormat::Xdr,
            WireFormat::Binary,
            WireFormat::Ascii,
            WireFormat::AsciiHex,
        ] {
            for version in 2..=3 {
                let bytes = encode_public(
                    &mut heap,
                    &mut names,
                    ValueId::NIL,
                    fmt,
                    version,
                    &|_| None,
                    ValueId::NIL,
                )
                .unwrap();
                assert_eq!(
                    bytes,
                    encode_rds(&heap, &names, ValueId::NIL, fmt, version, &|_| None)
                );
                let (header, _) = stream_header(&heap, &bytes).unwrap();
                assert_eq!(header.encoding.as_deref(), (version == 3).then_some(label));
                assert_eq!(
                    decode_rds(&mut heap, &mut names, &bytes, ValueId::NIL, &|_| None),
                    Some((ValueId::NIL, bytes.len()))
                );
            }
        }
    }
}

#[test]
fn plain_xdr_vectors_match_the_pinned_gnu_bytes_exactly() {
    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).expect("hex byte"))
            .collect()
    }
    let mut heap = Heap::new();
    // The pinned stream below was emitted in a UTF-8 session.
    heap.io.native_encoding = crate::locale::NativeEncoding::Utf8;
    let interner = SymbolInterner::new();
    let real = heap.alloc(RObject::Real(vec![1.0, 2.0, 3.0]));
    assert_eq!(
        encode_rds(&heap, &interner, real, WireFormat::Xdr, 3, &|_| None),
        bytes(concat!(
            "580a000000030004070000030500000000055554462d38",
            "0000000e000000033ff000000000000040000000000000004008000000000000"
        )),
        "GNU serialize(c(1,2,3), NULL, version=3)"
    );
    let integer = heap.alloc(RObject::Integer(vec![42]));
    assert_eq!(
        encode_rds(&heap, &interner, integer, WireFormat::Xdr, 3, &|_| None),
        bytes(concat!(
            "580a000000030004070000030500000000055554462d38",
            "0000000d000000010000002a"
        )),
        "GNU serialize(42L, NULL, version=3)"
    );
}

#[test]
fn decoding_stops_at_the_node_cap_even_when_finishing_parent_lists() {
    let mut source = Heap::new();
    let mut strings = SymbolInterner::new();
    let mut list = ValueId::NIL;
    let mut chain = ValueId::NIL;
    for _ in 0..32 {
        list = source.alloc(RObject::List(vec![list]));
        chain = source.alloc(RObject::Pairlist {
            car: ValueId::NIL,
            cdr: chain,
            tag: ValueId::NIL,
        });
    }
    for root in [list, chain] {
        let bytes = encode_rds(&source, &strings, root, WireFormat::Xdr, 3, &|_| None);
        let mut heap = Heap::new();
        let cap = heap.live_count() + 8;
        heap.limits.node_cap = Some(cap);
        assert!(decode_rds(&mut heap, &mut strings, &bytes, ValueId::NIL, &|_| None).is_none());
        assert_eq!(heap.live_count(), cap);
        assert!(!heap.limits.node_cap_tripped);
        heap.limits.node_cap = Some(cap + 32);
        let (_, consumed) =
            decode_rds(&mut heap, &mut strings, &bytes, ValueId::NIL, &|_| None).unwrap();
        assert_eq!(consumed, bytes.len());
    }
}

#[test]
fn nested_vector_capacity_includes_unpublished_parent_and_allows_retry() {
    let mut heap = Heap::new();
    let mut strings = SymbolInterner::new();
    let child = heap.alloc(RObject::Integer(vec![42]));
    let parent = heap.alloc(RObject::List(vec![child]));
    for format in [WireFormat::Xdr, WireFormat::Binary, WireFormat::Ascii] {
        let bytes = encode_rds(&heap, &strings, parent, format, 3, &|_| None);
        let before = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(before + 11);
        assert!(decode_rds(&mut heap, &mut strings, &bytes, ValueId::NIL, &|_| None).is_none());
        assert_eq!(heap.payload_bytes(), before);
        assert!(!heap.limits.memory_cap_tripped);
        heap.limits.memory_cap_bytes = Some(before + 12);
        let (_, consumed) =
            decode_rds(&mut heap, &mut strings, &bytes, ValueId::NIL, &|_| None).unwrap();
        assert_eq!(consumed, bytes.len());
        assert_eq!(heap.payload_bytes(), before + 12);
    }
}

#[test]
fn truncated_wire_lengths_are_rejected_before_reservation() {
    let mut heap = Heap::new();
    let mut strings = SymbolInterner::new();
    for input in [
        "A\n2\n263936\n197888\n9\n2147483647\na",
        "A\n2\n263936\n197888\n249\n0\n2147483647\n",
        "A\n2\n263936\n197888\n15\n2147483647\n",
    ] {
        assert!(
            decode_rds(
                &mut heap,
                &mut strings,
                input.as_bytes(),
                ValueId::NIL,
                &|_| None
            )
            .is_none()
        );
        assert_eq!(heap.live_count(), 0);
    }
}

#[test]
fn version_three_preserves_compact_integer_identity_and_symbol_indexes() {
    let mut heap = Heap::new();
    // The pinned stream below was emitted in a UTF-8 session.
    heap.io.native_encoding = crate::locale::NativeEncoding::Utf8;
    let mut strings = SymbolInterner::new();
    let mut range = |first, last| {
        heap.alloc_integer_sequence(crate::altrep::CompactSeq::int_range(first, last).unwrap())
            .unwrap()
    };
    let up = range(1, 3);
    let down = range(4, 2);
    let singleton = range(1, 1);
    let pair = heap.alloc(RObject::List(vec![up, down]));
    // GNU serialize(list(1:3,4:2),NULL,ascii=TRUE,version=3).
    let expected: &[u8] = b"A\n3\n263936\n197888\n5\nUTF-8\n19\n2\n238\n2\n1\n262153\n14\ncompact_intseq\n2\n1\n262153\n4\nbase\n2\n13\n1\n13\n254\n14\n3\n3\n1\n1\n254\n238\n2\n511\n2\n767\n2\n13\n1\n13\n254\n14\n3\n3\n4\n-1\n254\n";
    assert_eq!(
        encode_rds(&heap, &strings, pair, WireFormat::Ascii, 3, &|_| None),
        expected
    );
    let (decoded, consumed) =
        decode_rds(&mut heap, &mut strings, expected, ValueId::NIL, &|_| None).unwrap();
    assert_eq!(consumed, expected.len());
    assert_eq!(
        encode_rds(&heap, &strings, decoded, WireFormat::Ascii, 3, &|_| None),
        expected
    );
    let Some(RObject::List(items)) = heap.object(decoded) else {
        unreachable!()
    };
    let first = items[0];
    assert!(heap.materialize_altrep(first).unwrap());
    assert_eq!(
        encode_rds(&heap, &strings, decoded, WireFormat::Ascii, 3, &|_| None),
        expected
    );
    let dense = heap.alloc(RObject::Integer(vec![1, 2, 3]));
    let binary = |heap: &Heap, id, version| {
        encode_rds(heap, &strings, id, WireFormat::Xdr, version, &|_| None)
    };
    assert_eq!(binary(&heap, up, 2), binary(&heap, dense, 2));
    assert_eq!(binary(&heap, up, 3).len(), 133);
    assert_eq!(binary(&heap, singleton, 3).len(), 35);
    assert_eq!(binary(&heap, dense, 3).len(), 43);
    // Interior edits leave the endpoints and length unchanged. Exercise
    // a stale marker as well as the normal mutable access path below.
    let stale = heap.get_mut(down).unwrap();
    stale.flags.set_compact_integer_sequence(true);
    let RObject::Integer(values) = &mut stale.body else {
        unreachable!()
    };
    values[1] = i32::MAX;
    let edited = heap.alloc(RObject::Integer(vec![4, i32::MAX, 2]));
    assert_eq!(binary(&heap, down, 3), binary(&heap, edited, 3));
    let Some(RObject::Integer(values)) = heap.object_mut(up) else {
        unreachable!()
    };
    values[2] = 4;
    assert_eq!(binary(&heap, up, 3).len(), 43);
}

#[test]
fn xdr_long_lengths_use_two_32_bit_words() {
    for (high, low) in [(0u32, 0x8000_0001u32), (1, 7)] {
        let bytes = [u32::MAX, high, low].map(u32::to_be_bytes).concat();
        let length = usize::try_from((u64::from(high) << 32) | u64::from(low)).ok();
        let mut reader = Reader {
            pending_bytes: 0,
            public: false,
            warnings: Vec::new(),
            error: None,
            translate: None,
            encoding: None,
            string_expansion_remaining: 0,
            input: &mut bytes.as_slice(),
            len: bytes.len(),
            word: [0; 128],
            pos: 0,
            format: WireFormat::Xdr,
            refs: Vec::new(),
            persistent_resolver: None,
        };
        assert_eq!(read_length(&mut reader), length);
        if let Some(length) = length {
            let mut writer = Buffer {
                format: WireFormat::Xdr,
                out: Vec::new(),
            };
            writer.write_length(length);
            assert_eq!(writer.out, bytes);
        }
    }
}
