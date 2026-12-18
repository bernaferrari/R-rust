#![forbid(unsafe_code)]
use super::charset::Kind;
pub(super) fn scalar_end(source: &str, at: usize) -> usize {
    at + source[at..]
        .chars()
        .next()
        .expect("character boundary")
        .len_utf8()
}

/// PCRE's extra property names share the same pinned sets as POSIX
/// classes even when UCP is disabled.
pub(super) fn property_set(source: &str, at: usize) -> Option<(usize, Kind, bool)> {
    let bytes = source.as_bytes();
    if bytes.get(at) != Some(&b'\\') || !matches!(bytes.get(at + 1), Some(b'p' | b'P')) {
        return None;
    }
    let start = at + 2;
    bytes.get(start)?;
    let (name, end) = if bytes.get(start) == Some(&b'{') {
        let close = source[start + 1..].find('}')? + start + 1;
        (&source[start + 1..close], close + 1)
    } else {
        let end = scalar_end(source, start);
        (&source[start..end], end)
    };
    let (name, inverted) = name.strip_prefix('^').map_or((name, false), |v| (v, true));
    let kind = if name.eq_ignore_ascii_case("L") || name.eq_ignore_ascii_case("Letter") {
        Kind::Alpha
    } else if name.eq_ignore_ascii_case("Xan") {
        Kind::Alnum
    } else if name.eq_ignore_ascii_case("Xwd") {
        Kind::Word
    } else if name.eq_ignore_ascii_case("Xsp") || name.eq_ignore_ascii_case("Xps") {
        Kind::Space
    } else if name.eq_ignore_ascii_case("L&") {
        Kind::Cased
    } else {
        return None;
    };
    Some((end, kind, (bytes[at + 1] == b'P') ^ inverted))
}

/// Both class and outer scanners accept PCRE's named Unicode scalar
/// spelling. Preserve the escape, since an emitted literal could itself
/// be a regex metacharacter.
pub(super) fn scalar_escape(source: &str, at: usize, emit: &mut impl FnMut(&str)) -> Option<usize> {
    let rest = &source[at..];
    if let Some((digits, named)) = rest
        .strip_prefix(r"\N{U+")
        .map(|d| (d, true))
        .or_else(|| rest.strip_prefix(r"\x{").map(|d| (d, false)))
    {
        let n = digits.find('}')?;
        let digits = &digits[..n];
        let hex = if named {
            digits.trim_end_matches([' ', '\t'])
        } else {
            digits.trim_matches([' ', '\t'])
        };
        if hex.is_empty() && !named || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        emit(r"\x{");
        emit(if hex.is_empty() { "0" } else { hex });
        emit("}");
        return Some(at + if named { 6 } else { 4 } + n);
    }
    if let Some(digits) = rest.strip_prefix(r"\o{") {
        let n = digits.find('}')?;
        let oct = digits[..n].trim_matches([' ', '\t']);
        if oct.is_empty() || !oct.bytes().all(|b| matches!(b, b'0'..=b'7')) {
            return None;
        }
        let value = u32::from_str_radix(oct, 8).ok()?;
        let mut buf = [0u8; 16];
        let hex = format_hex(value, &mut buf);
        emit(r"\x{");
        emit(hex);
        emit("}");
        return Some(at + 4 + n);
    }
    if let Some(after) = rest.strip_prefix(r"\c") {
        let byte = *after.as_bytes().first()?;
        if !(0x20..=0x7E).contains(&byte) {
            return None;
        }
        let control = byte.to_ascii_uppercase() ^ 0x40;
        let mut buf = [0u8; 16];
        let hex = format_hex(u32::from(control), &mut buf);
        emit(r"\x{");
        emit(hex);
        emit("}");
        return Some(at + 3);
    }
    if !rest.starts_with(r"\p{") && !rest.starts_with(r"\P{") {
        return None;
    }
    let n = rest[3..].find('}')? + 3;
    let name = &rest[3..n];
    // Bare script names mean Script_Extensions. Explicit sc= and scx=
    // already have their intended meanings in the backend.
    if name.len() > 64 || !name.bytes().all(|b| b.is_ascii_alphabetic() || b == b'_') {
        return None;
    }
    let canonical = name.to_ascii_lowercase().replace('_', "");
    if SCRIPT_ALIASES.binary_search(&canonical.as_str()).is_err() {
        return None;
    }
    emit(&rest[..3]);
    emit("scx=");
    emit(name);
    emit("}");
    Some(at + n + 1)
}

fn format_hex(mut value: u32, buf: &mut [u8; 16]) -> &str {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = DIGITS[(value & 0xf) as usize];
        value >>= 4;
        if value == 0 {
            break;
        }
    }
    std::str::from_utf8(&buf[i..]).unwrap_or("0")
}

pub(super) fn quote_end(source: &str, start: usize) -> (usize, usize) {
    source[start..]
        .find(r"\E")
        .map_or((source.len(), source.len()), |n| (start + n, start + n + 2))
}
pub(super) fn quoted(source: &str, class: bool, emit: &mut impl FnMut(&str)) {
    for ch in source.chars() {
        if (if class { r"\[]^-&" } else { r"\.^$|()[]{}*+?" }).contains(ch) {
            emit(r"\");
        }
        let mut encoded = [0; 4];
        emit(ch.encode_utf8(&mut encoded));
    }
}

// Normalized Unicode 16 Script_Extensions aliases, from the locked
// regex-syntax 0.8.11 unicode_tables/property_values.rs.
const SCRIPT_ALIASES: &[&str] = &[
    "adlam",
    "adlm",
    "aghb",
    "ahom",
    "anatolianhieroglyphs",
    "arab",
    "arabic",
    "armenian",
    "armi",
    "armn",
    "avestan",
    "avst",
    "bali",
    "balinese",
    "bamu",
    "bamum",
    "bass",
    "bassavah",
    "batak",
    "batk",
    "beng",
    "bengali",
    "bhaiksuki",
    "bhks",
    "bopo",
    "bopomofo",
    "brah",
    "brahmi",
    "brai",
    "braille",
    "bugi",
    "buginese",
    "buhd",
    "buhid",
    "cakm",
    "canadianaboriginal",
    "cans",
    "cari",
    "carian",
    "caucasianalbanian",
    "chakma",
    "cham",
    "cher",
    "cherokee",
    "chorasmian",
    "chrs",
    "common",
    "copt",
    "coptic",
    "cpmn",
    "cprt",
    "cuneiform",
    "cypriot",
    "cyprominoan",
    "cyrillic",
    "cyrl",
    "deseret",
    "deva",
    "devanagari",
    "diak",
    "divesakuru",
    "dogr",
    "dogra",
    "dsrt",
    "dupl",
    "duployan",
    "egyp",
    "egyptianhieroglyphs",
    "elba",
    "elbasan",
    "elym",
    "elymaic",
    "ethi",
    "ethiopic",
    "gara",
    "garay",
    "geor",
    "georgian",
    "glag",
    "glagolitic",
    "gong",
    "gonm",
    "goth",
    "gothic",
    "gran",
    "grantha",
    "greek",
    "grek",
    "gujarati",
    "gujr",
    "gukh",
    "gunjalagondi",
    "gurmukhi",
    "guru",
    "gurungkhema",
    "han",
    "hang",
    "hangul",
    "hani",
    "hanifirohingya",
    "hano",
    "hanunoo",
    "hatr",
    "hatran",
    "hebr",
    "hebrew",
    "hira",
    "hiragana",
    "hluw",
    "hmng",
    "hmnp",
    "hrkt",
    "hung",
    "imperialaramaic",
    "inherited",
    "inscriptionalpahlavi",
    "inscriptionalparthian",
    "ital",
    "java",
    "javanese",
    "kaithi",
    "kali",
    "kana",
    "kannada",
    "katakana",
    "katakanaorhiragana",
    "kawi",
    "kayahli",
    "khar",
    "kharoshthi",
    "khitansmallscript",
    "khmer",
    "khmr",
    "khoj",
    "khojki",
    "khudawadi",
    "kiratrai",
    "kits",
    "knda",
    "krai",
    "kthi",
    "lana",
    "lao",
    "laoo",
    "latin",
    "latn",
    "lepc",
    "lepcha",
    "limb",
    "limbu",
    "lina",
    "linb",
    "lineara",
    "linearb",
    "lisu",
    "lyci",
    "lycian",
    "lydi",
    "lydian",
    "mahajani",
    "mahj",
    "maka",
    "makasar",
    "malayalam",
    "mand",
    "mandaic",
    "mani",
    "manichaean",
    "marc",
    "marchen",
    "masaramgondi",
    "medefaidrin",
    "medf",
    "meeteimayek",
    "mend",
    "mendekikakui",
    "merc",
    "mero",
    "meroiticcursive",
    "meroitichieroglyphs",
    "miao",
    "mlym",
    "modi",
    "mong",
    "mongolian",
    "mro",
    "mroo",
    "mtei",
    "mult",
    "multani",
    "myanmar",
    "mymr",
    "nabataean",
    "nagm",
    "nagmundari",
    "nand",
    "nandinagari",
    "narb",
    "nbat",
    "newa",
    "newtailue",
    "nko",
    "nkoo",
    "nshu",
    "nushu",
    "nyiakengpuachuehmong",
    "ogam",
    "ogham",
    "olchiki",
    "olck",
    "oldhungarian",
    "olditalic",
    "oldnortharabian",
    "oldpermic",
    "oldpersian",
    "oldsogdian",
    "oldsoutharabian",
    "oldturkic",
    "olduyghur",
    "olonal",
    "onao",
    "oriya",
    "orkh",
    "orya",
    "osage",
    "osge",
    "osma",
    "osmanya",
    "ougr",
    "pahawhhmong",
    "palm",
    "palmyrene",
    "pauc",
    "paucinhau",
    "perm",
    "phag",
    "phagspa",
    "phli",
    "phlp",
    "phnx",
    "phoenician",
    "plrd",
    "prti",
    "psalterpahlavi",
    "qaac",
    "qaai",
    "rejang",
    "rjng",
    "rohg",
    "runic",
    "runr",
    "samaritan",
    "samr",
    "sarb",
    "saur",
    "saurashtra",
    "sgnw",
    "sharada",
    "shavian",
    "shaw",
    "shrd",
    "sidd",
    "siddham",
    "signwriting",
    "sind",
    "sinh",
    "sinhala",
    "sogd",
    "sogdian",
    "sogo",
    "sora",
    "sorasompeng",
    "soyo",
    "soyombo",
    "sund",
    "sundanese",
    "sunu",
    "sunuwar",
    "sylo",
    "sylotinagri",
    "syrc",
    "syriac",
    "tagalog",
    "tagb",
    "tagbanwa",
    "taile",
    "taitham",
    "taiviet",
    "takr",
    "takri",
    "tale",
    "talu",
    "tamil",
    "taml",
    "tang",
    "tangsa",
    "tangut",
    "tavt",
    "telu",
    "telugu",
    "tfng",
    "tglg",
    "thaa",
    "thaana",
    "thai",
    "tibetan",
    "tibt",
    "tifinagh",
    "tirh",
    "tirhuta",
    "tnsa",
    "todhri",
    "todr",
    "toto",
    "tulutigalari",
    "tutg",
    "ugar",
    "ugaritic",
    "unknown",
    "vai",
    "vaii",
    "vith",
    "vithkuqi",
    "wancho",
    "wara",
    "warangciti",
    "wcho",
    "xpeo",
    "xsux",
    "yezi",
    "yezidi",
    "yi",
    "yiii",
    "zanabazarsquare",
    "zanb",
    "zinh",
    "zyyy",
    "zzzz",
];
