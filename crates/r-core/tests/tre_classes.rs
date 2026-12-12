#![forbid(unsafe_code)]

use r_core::{
    heap::Heap,
    regex::{ApproxPattern, SessionPattern},
    support::wctype,
};

#[test]
fn named_classes_agree_with_gnu_for_plain_and_tagged_searches() {
    // Pinned GNU R, UTF-8: grepl(paste0("[[:", name, ":]]"), intToUtf8(cp,
    // multiple=TRUE)) and utils::charClass(cp, name) agree at each point.
    let points = [
        9, 10, 32, 33, 48, 65, 97, 95, 127, 160, 193, 233, 223, 945, 931, 0x662, 0x2003, 0x2028,
        0x4e00, 0x1f600, 0x10348, 0x300,
    ];
    let mut heap = Heap::new();
    heap.io.native_encoding = r_core::locale::NativeEncoding::Utf8;
    let base = heap.payload_bytes();
    for (name, expected) in [
        ("alpha", "0000011000111111001010"),
        ("digit", "0000100000000000000000"),
        ("alnum", "0000111000111111001010"),
        ("upper", "0000010000100010000000"),
        ("lower", "0000001000011100000000"),
        ("xdigit", "0000111000000000000000"),
        ("space", "1110000000000000110000"),
        ("blank", "1010000000000000100000"),
        ("cntrl", "1100000010000000010000"),
        ("punct", "0001000100000000000101"),
        ("graph", "0001111101111111001111"),
        ("print", "0011111101111111101111"),
    ] {
        let pattern = format!("[[:{name}:]]");
        let compiled = SessionPattern::captures(&mut heap, &pattern).unwrap();
        let class = wctype::predicate(name).unwrap();
        let mut approx = ApproxPattern::new(&pattern, false, false, [1; 3], [0.0; 5]).unwrap();
        for (cp, bit) in points.into_iter().zip(expected.bytes()) {
            let ch = char::from_u32(cp).unwrap();
            let yes = bit == b'1';
            assert_eq!(class(ch), yes, "{name} U+{cp:04X}");
            assert_eq!(compiled.find(&[ch], 0).is_some(), yes, "{name} U+{cp:04X}");
            assert_eq!(
                compiled.find_captures(&[ch], 0).unwrap().is_some(),
                yes,
                "{name} U+{cp:04X}"
            );
            assert_eq!(
                approx.is_match(&ch.to_string()).unwrap(),
                yes,
                "{name} U+{cp:04X}"
            );
        }
    }
    assert_eq!(heap.payload_bytes(), base);
}

#[test]
fn tre_case_mapping_and_class_composition_preserve_character_positions() {
    let mut heap = Heap::new();
    heap.io.native_encoding = r_core::locale::NativeEncoding::Utf8;
    for (pattern, text, yes) in [
        ("[[:upper:]]", "á", true),
        ("[[:upper:]]", "ß", false),
        ("[[:lower:]]", "ß", true),
        ("[[:alpha:]!0-2]", "你", true),
        ("[^[:alpha:]!0-2]", "你", false),
        ("[^[:alpha:]!0-2]", "3", true),
        (r"\w", "𐍈", true),
        (r"\W", "٢", false),
        (r"\d", "٢", false),
        (r"\s", "\u{2003}", true),
        (r"\S", "\u{2003}", false),
        ("ǅ", "ǅ", true),
        ("ǅ", "Ǆ", false),
        ("[ǅ]", "ǆ", false),
        ("[ᾈ-ᾈ]", "ᾀ", false),
        ("σ", "Σ", true),
        ("σ", "ς", false),
        ("ς", "Σ", true),
        ("i", "İ", false),
        ("İ", "i", true),
        ("[a-z]", "K", false),
        ("[α-ω]", "Σ", true),
        ("[ς-ς]", "Σ", true),
        ("[:alpha:]", "z", false),
    ] {
        let regex = SessionPattern::captures_with_case(&mut heap, pattern, true).unwrap();
        let subject = text.chars().collect::<Vec<_>>();
        assert_eq!(regex.find(&subject, 0).is_some(), yes, "{pattern} {text}");
        assert_eq!(
            regex.find_captures(&subject, 0).unwrap().is_some(),
            yes,
            "{pattern} {text}"
        );
    }
    let regex = SessionPattern::captures(&mut heap, "([[:alpha:]]+)([^[:alnum:]]+)").unwrap();
    let subject = "1α你𐍈✓!".chars().collect::<Vec<_>>();
    let cap = regex.find_captures(&subject, 0).unwrap().unwrap();
    assert_eq!(cap.captures, [Some((1, 6)), Some((1, 4)), Some((4, 6))]);
}

#[test]
fn c_locale_restricts_only_the_named_part_of_wide_brackets() {
    use r_core::locale::NativeEncoding;
    let mut heap = Heap::new();
    heap.io.native_encoding = NativeEncoding::Ascii;
    for (pattern, ch, expected) in [
        ("[[:alpha:]]", 'é', true),
        ("[[:alpha:]]", 'Ω', false),
        ("[^[:alpha:]]", 'Ω', true),
        ("[[:alpha:]Ω]", 'Ω', true),
        ("[[:alpha:]Ω]", '你', false),
        ("[[:upper:]]", 'K', false),
        ("[[:upper:]]", 'é', true),
    ] {
        let regex = SessionPattern::captures_with_case(&mut heap, pattern, true).unwrap();
        assert_eq!(regex.find(&[ch], 0).is_some(), expected);
        assert_eq!(regex.find_captures(&[ch], 0).unwrap().is_some(), expected);
        let mut approx = ApproxPattern::new_in_locale(
            pattern,
            false,
            true,
            [1; 3],
            [0.0; 5],
            NativeEncoding::Ascii,
        )
        .unwrap();
        assert_eq!(approx.is_match(&ch.to_string()).unwrap(), expected);
    }
}
