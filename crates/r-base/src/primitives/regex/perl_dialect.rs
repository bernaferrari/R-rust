#![forbid(unsafe_code)]
//! GNU's Unicode matching mode and Unicode character classes are independent.
//! PCRE2 10.49 semantics are pinned by complete scalar oracle fixtures.
mod charset;
mod classes;
mod flags;
mod lexical;
mod tables;
use charset::{Kind, boundary, set};
use classes::class;
use flags::{Flags, flags_text, parse_flags};
use lexical::{letter_property, quote_end, quoted, scalar_end};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Newline {
    Lf,
    Cr,
    CrLf,
    AnyCrLf,
    Any,
}

#[derive(Clone, Copy)]
enum StartupVerb {
    Ucp,
    Utf,
    Newline(Newline),
    BackslashRAnyCrLf,
    BackslashRUnicode,
    NotEmpty,
    NotEmptyAtStart,
    Ignored,
}

#[derive(Clone, Copy)]
struct Startup {
    end: usize,
    ucp: bool,
    newline: Newline,
    backslash_r_anycrlf: bool,
    not_empty: bool,
    not_empty_atstart: bool,
}

fn limited_startup_verb(rest: &str, name: &str) -> Option<usize> {
    let after_star = rest.strip_prefix("(*")?;
    let after_name = after_star.strip_prefix(name)?;
    let after_equals = after_name.strip_prefix('=')?;
    let digits = after_equals
        .as_bytes()
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    (digits > 0 && after_equals.as_bytes().get(digits) == Some(&b')'))
        .then_some(2 + name.len() + 1 + digits + 1)
}

fn startup_verb(rest: &str) -> Option<(usize, StartupVerb)> {
    let fixed = [
        ("(*UCP)", StartupVerb::Ucp),
        ("(*UTF)", StartupVerb::Utf),
        ("(*UTF8)", StartupVerb::Utf),
        ("(*CR)", StartupVerb::Newline(Newline::Cr)),
        ("(*LF)", StartupVerb::Newline(Newline::Lf)),
        ("(*CRLF)", StartupVerb::Newline(Newline::CrLf)),
        ("(*ANYCRLF)", StartupVerb::Newline(Newline::AnyCrLf)),
        ("(*ANY)", StartupVerb::Newline(Newline::Any)),
        ("(*BSR_ANYCRLF)", StartupVerb::BackslashRAnyCrLf),
        ("(*BSR_UNICODE)", StartupVerb::BackslashRUnicode),
        ("(*NO_AUTO_POSSESS)", StartupVerb::Ignored),
        ("(*NO_START_OPT)", StartupVerb::Ignored),
        ("(*NO_DOTSTAR_ANCHOR)", StartupVerb::Ignored),
        ("(*NO_JIT)", StartupVerb::Ignored),
        ("(*NOTEMPTY)", StartupVerb::NotEmpty),
        ("(*NOTEMPTY_ATSTART)", StartupVerb::NotEmptyAtStart),
    ];
    for (text, verb) in fixed {
        if rest.starts_with(text) {
            return Some((text.len(), verb));
        }
    }
    for name in ["LIMIT_MATCH", "LIMIT_DEPTH", "LIMIT_RECURSION"] {
        if let Some(len) = limited_startup_verb(rest, name) {
            return Some((len, StartupVerb::Ignored));
        }
    }
    None
}

fn backtracking_control_verb_len(rest: &str) -> Option<usize> {
    for text in [
        "(*FAIL)",
        "(*F)",
        "(*ACCEPT)",
        "(*COMMIT)",
        "(*SKIP)",
        "(*PRUNE)",
    ] {
        if rest.starts_with(text) {
            return Some(text.len());
        }
    }
    None
}

fn startup_settings(source: &str) -> Startup {
    let mut settings = Startup {
        end: 0,
        ucp: false,
        newline: Newline::Lf,
        backslash_r_anycrlf: false,
        not_empty: false,
        not_empty_atstart: false,
    };
    while let Some((len, verb)) = startup_verb(&source[settings.end..]) {
        match verb {
            StartupVerb::Ucp => settings.ucp = true,
            StartupVerb::Utf => {}
            StartupVerb::Newline(newline) => settings.newline = newline,
            StartupVerb::BackslashRAnyCrLf => settings.backslash_r_anycrlf = true,
            StartupVerb::BackslashRUnicode => settings.backslash_r_anycrlf = false,
            StartupVerb::NotEmpty => settings.not_empty = true,
            StartupVerb::NotEmptyAtStart => settings.not_empty_atstart = true,
            StartupVerb::Ignored => {}
        }
        settings.end += len;
    }
    settings
}

fn dot_atom(newline: Newline) -> &'static str {
    match newline {
        Newline::Lf => ".",
        Newline::Cr => r"[^\r]",
        // A CRLF newline is indivisible: either half matches when it is
        // lone, but neither half is dot-matchable in a CRLF pair.
        Newline::CrLf => r"(?:\r(?!\n)|(?<!\r)\n|[^\r\n])",
        Newline::AnyCrLf => r"[^\r\n]",
        Newline::Any => r"[^\r\n\x0b\x0c\x85\u{2028}\u{2029}]",
    }
}

fn multiline_start(newline: Newline) -> &'static str {
    match newline {
        Newline::Lf => "^",
        Newline::Cr => r"(?:\A|(?<=\r))",
        Newline::CrLf => r"(?:\A|(?<=\r\n))",
        Newline::AnyCrLf => r"(?:\A|(?<=\n)|(?<=\r)(?!\n))",
        Newline::Any => r"(?:\A|(?<=\n)|(?<=\r)(?!\n)|(?<=[\x0b\x0c\x85\u{2028}\u{2029}]))",
    }
}

fn multiline_end(newline: Newline) -> &'static str {
    match newline {
        Newline::Lf => "$",
        Newline::Cr => r"(?=\r|\z)",
        Newline::CrLf => r"(?=\r\n|\z)",
        Newline::AnyCrLf => r"(?:(?=\r)|(?<!\r)(?=\n)|(?=\z))",
        Newline::Any => r"(?:(?=\r)|(?<!\r)(?=\n)|(?=[\x0b\x0c\x85\u{2028}\u{2029}])|(?=\z))",
    }
}

fn final_end(newline: Newline) -> &'static str {
    match newline {
        Newline::Lf => r"(?=\n?\z)",
        Newline::Cr => r"(?=\r?\z)",
        Newline::CrLf => r"(?=(?:\r\n)?\z)",
        Newline::AnyCrLf => r"(?:(?=\r\n\z)|(?=\r(?!\n)\z)|(?<!\r)(?=\n\z)|(?=\z))",
        Newline::Any => {
            r"(?:(?=\r\n\z)|(?=\r(?!\n)\z)|(?<!\r)(?=\n\z)|(?=[\x0b\x0c\x85\u{2028}\u{2029}]\z)|(?=\z))"
        }
    }
}

fn walk(source: &str, caseless: bool, mut emit: impl FnMut(&str)) -> Result<(), &'static str> {
    let mut flags = Flags::new(caseless);
    let mut stack = Vec::new();
    let mut depth = 0;
    let startup = startup_settings(source);
    let mut at = startup.end;
    let ucp = startup.ucp;
    let newline = startup.newline;
    while at < source.len() {
        let bytes = source.as_bytes();
        if flags.extended() && bytes[at] == b'#' {
            let end = source[at..].find('\n').map_or(source.len(), |n| at + n);
            emit(&source[at..end]);
            at = end;
            continue;
        }
        if source[at..].starts_with("(?#") {
            let end = source[at + 3..]
                .find(')')
                .ok_or("unterminated pattern comment")?
                + at
                + 4;
            emit(&source[at..end]);
            at = end;
            continue;
        }
        if let Some((next, scoped, updated)) = parse_flags(source, at, flags) {
            if scoped {
                if depth == stack.len() {
                    stack.push(flags);
                } else {
                    stack[depth] = flags;
                }
                depth += 1;
            }
            flags = updated;
            flags_text(flags, scoped, &mut emit);
            at = next;
            continue;
        }
        match bytes[at] {
            b'\\' => {
                let Some(&escape) = bytes.get(at + 1) else {
                    return Err("trailing pattern escape");
                };
                if let Some((end, negative)) = letter_property(source, at) {
                    set(Kind::Alpha, negative, true, flags, &mut emit);
                    at = end;
                    continue;
                }
                if escape == b'Q' {
                    let (end, next) = quote_end(source, at + 2);
                    if end > at + 2 {
                        emit("(?-x:");
                        quoted(&source[at + 2..end], false, &mut emit);
                        emit(")");
                    }
                    at = next;
                    continue;
                }
                if escape == b'R' {
                    if startup.backslash_r_anycrlf {
                        emit(r"(?>\r\n|[\r\n])");
                    } else {
                        emit(r"(?>\r\n|[\r\n\x0b\x0c\x85\u{2028}\u{2029}])");
                    }
                } else if let Some((kind, negative)) = Kind::escape(escape) {
                    set(
                        kind,
                        negative,
                        flags.unicode(ucp, kind, false),
                        flags,
                        &mut emit,
                    );
                } else if escape == b'b' || escape == b'B' {
                    boundary(escape == b'B', ucp, flags, &mut emit);
                } else if escape != b'E' {
                    emit(&source[at..scalar_end(source, at + 1)]);
                }
                at = scalar_end(source, at + 1);
            }
            b'[' => at = class(source, at, ucp, flags, &mut emit)?,
            b'.' if !flags.dotall() => {
                emit(dot_atom(newline));
                at += 1;
            }
            b'(' => {
                if depth == stack.len() {
                    stack.push(flags);
                } else {
                    stack[depth] = flags;
                }
                depth += 1;
                emit("(");
                at += 1;
            }
            b')' => {
                if depth != 0 {
                    depth -= 1;
                    flags = stack[depth];
                }
                emit(")");
                at += 1;
            }
            b'^' if newline != Newline::Lf => {
                if flags.multiline() {
                    emit(multiline_start(newline));
                } else {
                    emit(r"\A");
                }
                at += 1;
            }
            b'$' => {
                if flags.multiline() {
                    emit(multiline_end(newline));
                } else {
                    emit(final_end(newline));
                }
                at += 1;
            }
            _ => {
                let end = scalar_end(source, at);
                emit(&source[at..end]);
                at = end;
            }
        }
    }
    Ok(())
}

/// PCRE2's compile diagnostic for the malformed-construction lattice R
/// exposes. The matcher itself remains the pure-Rust dialect below; this
/// scanner exists because GNU's public contract includes the exact PCRE2
/// reason text and the error-offset suffix in its compilation warning.
/// It is deliberately conservative about exotic-but-valid PCRE syntax:
/// unrecognized group forms are left for the dialect/compiler rather than
/// rejected here.
pub(super) fn diagnose(source: &str) -> Option<(String, usize)> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    // PCRE's leading start-up verbs are compile-time settings, not capture
    // groups or repeatable atoms. The dialect rewrite below consumes the same
    // prefix; the diagnostic scanner must do so as well, otherwise the `*` is
    // misread as a quantifier without a preceding item.
    let mut i = startup_settings(source).end;
    let mut depth = 0usize;
    let mut captures = 0usize;
    let mut repeatable = false;
    let mut just_quantified = false;
    let mut backrefs: Vec<usize> = Vec::new();

    while i < len {
        match bytes[i] {
            b'\\' => {
                if i + 1 >= len {
                    return Some(("\\ at end of pattern".into(), len));
                }
                let e = bytes[i + 1];
                if e == b'Q' {
                    i += 2;
                    while i + 1 < len && !(bytes[i] == b'\\' && bytes[i + 1] == b'E') {
                        i += 1;
                    }
                    i = if i + 1 < len { i + 2 } else { len };
                    repeatable = true;
                    just_quantified = false;
                    continue;
                }
                if e.is_ascii_digit() && e != b'0' {
                    backrefs.push((e - b'0') as usize);
                }
                // `\x{...}` consumes its whole braced scalar; malformed or
                // unterminated forms have their own PCRE diagnostics, but
                // treating unterminated input as a trailing construct would
                // hide the structural errors this scanner is responsible for.
                if e == b'x' && bytes.get(i + 2) == Some(&b'{') {
                    let mut j = i + 3;
                    let mut digits = 0usize;
                    while j < len && bytes[j].is_ascii_hexdigit() {
                        digits += 1;
                        j += 1;
                    }
                    if j < len && bytes[j] == b'}' {
                        if digits == 0 {
                            return Some((
                                "digits missing after \\x or in \\x{} or \\o{} or \\N{U+}".into(),
                                len,
                            ));
                        }
                        i = j + 1;
                    } else {
                        if j < len {
                            let close = bytes[j..]
                                .iter()
                                .position(|b| *b == b'}')
                                .map_or(len, |p| j + p);
                            return Some((
                                "non-hex character in \\x{} (closing brace missing?)".into(),
                                close,
                            ));
                        }
                        if digits == 0 {
                            return Some((
                                "digits missing after \\x or in \\x{} or \\o{} or \\N{U+}".into(),
                                len,
                            ));
                        }
                        return Some((
                            "non-hex character in \\x{} (closing brace missing?)".into(),
                            len,
                        ));
                    }
                } else {
                    i += 2;
                }
                repeatable = true;
                just_quantified = false;
            }
            b'[' => match scan_class(bytes, i) {
                Ok(end) => {
                    i = end;
                    repeatable = true;
                    just_quantified = false;
                }
                Err(error) => return Some(error),
            },
            b'(' => {
                if bytes[i..].starts_with(b"(*") {
                    if let Some(verb_len) = backtracking_control_verb_len(&source[i..]) {
                        // These zero-width backtracking controls are understood
                        // by the fancy-regex backend. They are neither captures
                        // nor repeatable atoms.
                        i += verb_len;
                        repeatable = false;
                        just_quantified = false;
                        continue;
                    }
                    // Every other parenthesized-star construction is PCRE's
                    // verb syntax. Start-up verbs were consumed before the scan;
                    // anywhere else, and any malformed or unknown spelling, PCRE
                    // reports the verb itself rather than treating `*` as a
                    // quantifier.
                    let close = bytes[i + 2..]
                        .iter()
                        .position(|b| *b == b')')
                        .map_or(len, |p| i + 2 + p);
                    return Some(("(*VERB) not recognized or malformed".into(), close));
                }
                if bytes[i..].starts_with(b"(?#") {
                    let mut j = i + 3;
                    while j < len && bytes[j] != b')' {
                        j += 1;
                    }
                    if j == len {
                        return Some(("missing ) after (?# comment".into(), len));
                    }
                    i = j + 1;
                    repeatable = true;
                    just_quantified = false;
                    continue;
                }
                if bytes.get(i + 1) == Some(&b'?') {
                    // The question mark is part of the group opener in PCRE,
                    // never a repetition operator. Consume the standard flag,
                    // lookaround, named-group, and noncapturing prefixes; keep
                    // exotic later forms conservative by treating them as a
                    // group rather than as a quantified empty atom.
                    if i + 2 >= len {
                        depth += 1;
                        i = len;
                        repeatable = false;
                        just_quantified = false;
                        continue;
                    }
                    let mut j = i + 2;
                    while j < len
                        && matches!(bytes[j], b'i' | b'm' | b's' | b'x' | b'U' | b'J' | b'-')
                    {
                        j += 1;
                    }
                    if j > i + 2 && bytes.get(j) == Some(&b')') {
                        i = j + 1;
                        repeatable = true;
                        just_quantified = false;
                        continue;
                    }
                    if j > i + 2 && bytes.get(j) == Some(&b':') {
                        depth += 1;
                        i = j + 1;
                        repeatable = false;
                        just_quantified = false;
                        continue;
                    }
                    if bytes[i..].starts_with(b"?=") || bytes[i..].starts_with(b"?!") {
                        depth += 1;
                        i += 2;
                    } else if bytes[i..].starts_with(b"?<=") || bytes[i..].starts_with(b"?<!") {
                        depth += 1;
                        i += 3;
                    } else if bytes[i..].starts_with(b"?<")
                        || bytes[i..].starts_with(b"?P<")
                        || bytes[i..].starts_with(b"?'")
                    {
                        captures += 1;
                        depth += 1;
                        i += 2;
                    } else {
                        depth += 1;
                        i += 2;
                    }
                } else {
                    captures += 1;
                    depth += 1;
                    i += 1;
                }
                repeatable = false;
                just_quantified = false;
            }
            b')' => {
                if depth == 0 {
                    return Some(("unmatched closing parenthesis".into(), i + 1));
                }
                depth -= 1;
                i += 1;
                repeatable = true;
                just_quantified = false;
            }
            b'*' | b'+' | b'?' => {
                if !repeatable || just_quantified {
                    return Some(("quantifier does not follow a repeatable item".into(), i + 1));
                }
                i += 1;
                // PCRE's one-character lazy/possessive suffix is part of
                // the quantifier rather than a second quantifier.
                if matches!(bytes.get(i), Some(b'?' | b'+')) {
                    i += 1;
                }
                repeatable = true;
                just_quantified = true;
            }
            b'{' => {
                let Some((close, min, max)) = parse_braced_quantifier(bytes, i) else {
                    // Non-quantifier braces are literals in PCRE.
                    i += 1;
                    repeatable = true;
                    just_quantified = false;
                    continue;
                };
                if !repeatable || just_quantified {
                    return Some((
                        "quantifier does not follow a repeatable item".into(),
                        close + 1,
                    ));
                }
                if max.is_some_and(|m| m > 65535) || min > 65535 {
                    return Some(("number too big in {} quantifier".into(), close));
                }
                if let Some(m) = max
                    && min > m
                {
                    return Some(("numbers out of order in {} quantifier".into(), close));
                }
                i = close + 1;
                repeatable = true;
                just_quantified = true;
            }
            b'|' => {
                i += 1;
                repeatable = false;
                just_quantified = false;
            }
            _ => {
                i += 1;
                repeatable = true;
                just_quantified = false;
            }
        }
    }
    if depth != 0 {
        return Some(("missing closing parenthesis".into(), len));
    }
    if let Some(&bad) = backrefs.iter().find(|&&n| n > captures) {
        let _ = bad;
        return Some(("reference to non-existent subpattern".into(), len));
    }
    None
}

fn parse_braced_quantifier(bytes: &[u8], start: usize) -> Option<(usize, u32, Option<u32>)> {
    let len = bytes.len();
    let mut i = start + 1;
    let read_num = |i: &mut usize| -> Option<u32> {
        let begin = *i;
        let mut value: u64 = 0;
        while *i < len && bytes[*i].is_ascii_digit() {
            value = value
                .saturating_mul(10)
                .saturating_add((bytes[*i] - b'0') as u64);
            *i += 1;
        }
        (*i != begin).then_some(value.min(u64::from(u32::MAX)) as u32)
    };
    let min = read_num(&mut i);
    let (min, max) = if bytes.get(i) == Some(&b',') {
        i += 1;
        (min.unwrap_or(0), read_num(&mut i))
    } else {
        let exact = min?;
        (exact, Some(exact))
    };
    if bytes.get(i) != Some(&b'}') {
        return None;
    }
    Some((i, min, max))
}

fn scan_class(bytes: &[u8], start: usize) -> Result<usize, (String, usize)> {
    let len = bytes.len();
    let mut i = start + 1;
    if bytes.get(i) == Some(&b'^') {
        i += 1;
    }
    if bytes.get(i) == Some(&b']') {
        i += 1;
    }
    while i < len {
        match bytes[i] {
            b'\\' => i = (i + 2).min(len),
            b']' => return Ok(i + 1),
            b'[' if bytes.get(i + 1) == Some(&b':') => {
                let mut end = i + 2;
                while end + 1 < len && !(bytes[end] == b':' && bytes[end + 1] == b']') {
                    end += 1;
                }
                if end + 1 < len {
                    let name = &bytes[i + 2..end];
                    let known = matches!(
                        name,
                        b"alnum"
                            | b"alpha"
                            | b"blank"
                            | b"cntrl"
                            | b"digit"
                            | b"graph"
                            | b"lower"
                            | b"print"
                            | b"punct"
                            | b"space"
                            | b"upper"
                            | b"xdigit"
                    ) || name.is_empty();
                    if !known {
                        let close = bytes[start + 1..]
                            .iter()
                            .position(|b| *b == b']')
                            .map_or(len, |p| start + 1 + p);
                        // PCRE reports at the outer closing bracket when one
                        // is present, hence the one-byte `]` suffix in GNU.
                        let outer_close = bytes[end + 2..]
                            .iter()
                            .position(|b| *b == b']')
                            .map_or(close, |p| end + 2 + p);
                        return Err(("unknown POSIX class name".into(), outer_close));
                    }
                    i = end + 2;
                } else {
                    i += 1;
                }
            }
            b'[' if matches!(bytes.get(i + 1), Some(b'.' | b'=')) => {
                let outer_close = bytes[i + 1..]
                    .iter()
                    .rposition(|b| *b == b']')
                    .map_or(len, |p| i + 1 + p);
                return Err((
                    "POSIX collating elements are not supported".into(),
                    outer_close,
                ));
            }
            c => {
                if i + 2 < len && bytes[i + 1] == b'-' && bytes[i + 2] != b']' {
                    if bytes[i + 2] == b'-' && i + 3 < len && bytes[i + 3] != b']' {
                        // `[a--b]` is a descending range whose reported PCRE
                        // offset is the byte after the second hyphen.
                        return Err(("range out of order in character class".into(), i + 3));
                    }
                    if c > bytes[i + 2] {
                        let close = bytes[i + 2..]
                            .iter()
                            .position(|b| *b == b']')
                            .map_or(len, |p| i + 2 + p);
                        return Err(("range out of order in character class".into(), close));
                    }
                    // Consume the whole range. A hyphen following its end is
                    // literal in PCRE (`[a-z-a]` is valid), unlike TRE.
                    i += 3;
                    continue;
                }
                i += 1;
            }
        }
    }
    Err(("missing terminating ] for character class".into(), len))
}

pub(super) fn not_empty(source: &str) -> bool {
    startup_settings(source).not_empty
}

pub(super) fn not_empty_atstart(source: &str) -> bool {
    startup_settings(source).not_empty_atstart
}

pub(super) fn prepare(source: &str, caseless: bool) -> Result<String, &'static str> {
    let mut length = 0usize;
    walk(source, caseless, |text| {
        length = length.saturating_add(text.len())
    })?;
    if length > 4 * 1024 * 1024 {
        return Err("regex workspace exceeds session memory limit");
    }
    let mut output = String::with_capacity(length);
    walk(source, caseless, |text| output.push_str(text))?;
    Ok(output)
}
