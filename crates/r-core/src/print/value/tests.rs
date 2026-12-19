use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::{EncMark, InternedStr, SymbolInterner};
use crate::locale::NativeEncoding;
use crate::object::RObject;
use crate::prim::pairlist_parts;

use super::string::character_format_width;
use super::*;
use crate::altrep::CompactSeq;
use crate::object::AltrepProvider;
use std::rc::Rc;

#[test]
fn altrep_compact_sequence_prints_like_dense_integer_without_heap_mutation() {
    let mut heap = Heap::new();
    let interner = SymbolInterner::new();
    let provider: Rc<dyn AltrepProvider> =
        Rc::new(CompactSeq::int_range(1, 3).expect("valid test sequence"));
    let id = heap.alloc(RObject::Altrep(provider));

    assert_eq!(format_value(&heap, &interner, id), "[1] 1 2 3");
    assert!(
        matches!(heap.object(id), Some(RObject::Altrep(_))),
        "printing is read-only and must not expand the heap object"
    );
}

#[test]
fn closure_print_shares_the_deparse_layout_machine() {
    let mut heap = Heap::new();
    let mut interner = SymbolInterner::new();
    let expr = crate::parser::parse_native_expressions(
        "function(x) { if (x > 1) x else 0 }",
        &mut heap,
        &mut interner,
    )
    .expect("closure parses")
    .remove(0);
    let env = crate::env::new_environment(&mut heap, ValueId::EMPTY_ENV);
    heap.packages.global_env_id = Some(env);
    let Some(RObject::Language { cdr, .. }) = heap.object(expr) else {
        panic!("function source parses as a language object");
    };
    let mut parts = Vec::new();
    let mut cursor = *cdr;
    while let Some((car, next, _)) = pairlist_parts(&heap, cursor) {
        parts.push(car);
        if next == ValueId::NIL {
            break;
        }
        cursor = next;
    }
    let closure = heap.alloc(RObject::Closure {
        formals: parts[0],
        body: parts[1],
        env,
    });

    assert_eq!(
        format_value(&heap, &interner, closure),
        "function (x) \n{\n    if (x > 1) \n        x\n    else 0\n}"
    );
}

#[test]
fn opaque_external_pointer_uses_the_value_handle() {
    let mut heap = Heap::new();
    let interner = SymbolInterner::new();
    let opaque = heap.alloc(RObject::External(std::rc::Rc::new(())));
    let handle = (u64::from(opaque.generation()) << 32) | opaque.slot_index().unwrap() as u64;
    assert_eq!(
        format_value(&heap, &interner, opaque),
        format!("<pointer: 0x{handle:x}>")
    );
}

#[test]
fn empty_environment_prints_its_canonical_label() {
    let heap = Heap::new();
    let interner = SymbolInterner::new();

    assert_eq!(
        format_value(&heap, &interner, ValueId::EMPTY_ENV),
        "<environment: R_EmptyEnv>"
    );
}

#[test]
fn environment_attributes_recurse_through_gnus_tagbuf_lattice() {
    let mut heap = Heap::new();
    let mut interner = SymbolInterner::new();
    let real = |heap: &mut Heap, value: f64| heap.alloc(RObject::Real(vec![value]));

    let bar_value = real(&mut heap, 3.0);
    let inner = real(&mut heap, 2.0);
    let inner = crate::prim::copy_with_attrib(&mut heap, &mut interner, inner, "bar", bar_value)
        .expect("inner attribute");
    let foo = heap.alloc(RObject::List(vec![inner]));
    let foo_names = heap.alloc(RObject::String(vec![interner.intern_string("a")]));
    let foo = crate::prim::copy_with_attrib(&mut heap, &mut interner, foo, "names", foo_names)
        .expect("list names");

    let baz_value = real(&mut heap, 5.0);
    let own = real(&mut heap, 4.0);
    let own = crate::prim::copy_with_attrib(&mut heap, &mut interner, own, "baz", baz_value)
        .expect("own attribute");

    let env = crate::env::new_environment(&mut heap, ValueId::EMPTY_ENV);
    let env = crate::prim::copy_with_attrib(&mut heap, &mut interner, env, "foo", foo)
        .expect("foo attribute");
    let env = crate::prim::copy_with_attrib(&mut heap, &mut interner, env, "own", own)
        .expect("own attribute");

    let label = encode_environment(&heap, &interner, env);
    let expected = format!(
        "{label}\nattr(,\"foo\")\nattr(,\"foo\")$a\n[1] 2\nattr(,\"bar\")\n[1] 3\n\nattr(,\"own\")\n[1] 4\nattr(,\"own\")attr(,\"baz\")\n[1] 5"
    );
    assert_eq!(format_value(&heap, &interner, env), expected);
}

fn marked_string(interner: &mut SymbolInterner, bytes: &[u8], mark: EncMark) -> InternedStr {
    interner.intern_bytes_marked(bytes, mark)
}

#[test]
fn c_locale_character_printing_uses_translation_octal_and_unicode_substitutions() {
    let mut interner = SymbolInterner::new();
    let quote = Some('"');
    let unknown = marked_string(&mut interner, b"a\xE7\xFAcar", EncMark::Unknown);
    assert_eq!(
        encode_character_field(&interner, unknown, quote, NativeEncoding::Ascii).0,
        "\"a\\347\\372car\""
    );
    let latin1 = marked_string(&mut interner, b"a\xE7\xFAcar", EncMark::Latin1);
    assert_eq!(
        encode_character_field(&interner, latin1, quote, NativeEncoding::Ascii).0,
        "\"a<e7><fa>car\""
    );
    let utf8 = marked_string(&mut interner, "açúcar".as_bytes(), EncMark::Utf8);
    assert_eq!(
        encode_character_field(&interner, utf8, quote, NativeEncoding::Ascii).0,
        "\"a<U+00E7><U+00FA>car\""
    );
    let pair = marked_string(&mut interner, "{açb}".as_bytes(), EncMark::Utf8);
    let expected = if cfg!(all(target_os = "linux", target_env = "gnu")) {
        12
    } else {
        7
    };
    assert_eq!(
        character_format_width(&interner, pair, quote, NativeEncoding::Ascii),
        expected
    );
    assert_eq!(
        character_format_width(&interner, pair, quote, NativeEncoding::Utf8),
        7
    );
    let invalid_utf8 = marked_string(&mut interner, b"a\xE7\xFAb", EncMark::Utf8);
    assert_eq!(
        encode_character_field(&interner, invalid_utf8, quote, NativeEncoding::Ascii).0,
        "\"a<e7><fa>b\""
    );
}

#[test]
fn utf8_locale_character_printing_preserves_valid_units_and_hex_escapes_invalid_bytes() {
    let mut interner = SymbolInterner::new();
    let quote = Some('"');
    let latin1 = marked_string(&mut interner, b"a\xE7\xFAcar", EncMark::Latin1);
    assert_eq!(
        encode_character_field(&interner, latin1, quote, NativeEncoding::Utf8).0,
        "\"açúcar\""
    );
    let unknown_valid = marked_string(&mut interner, "açb".as_bytes(), EncMark::Unknown);
    assert_eq!(
        encode_character_field(&interner, unknown_valid, quote, NativeEncoding::Utf8).0,
        "\"açb\""
    );
    let mixed = marked_string(&mut interner, b"a\xC3\xA7\xE7b", EncMark::Unknown);
    assert_eq!(
        encode_character_field(&interner, mixed, quote, NativeEncoding::Utf8).0,
        "\"aç\\xe7b\""
    );
    let emoji = marked_string(&mut interner, "\u{1f600}".as_bytes(), EncMark::Utf8);
    assert_eq!(
        encode_character_field(&interner, emoji, quote, NativeEncoding::Utf8).0,
        "\"\u{1f600}\""
    );
}
