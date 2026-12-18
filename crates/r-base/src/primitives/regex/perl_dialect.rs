#![forbid(unsafe_code)]
//! GNU's Unicode matching mode and Unicode character classes are independent.
//! PCRE2 10.49 semantics are pinned by complete scalar oracle fixtures.
mod charset;
mod classes;
pub(super) mod control;
mod flags;
pub(super) mod layout;
mod lexical;
mod restricted;
mod script_run;
mod tables;
use super::admission::BuildError;
use charset::{Kind, boundary, set};
use classes::class;
use flags::{Flags, backend_flags, parse_flags};
use lexical::{property_set, quote_end, quoted, scalar_end};
use r_core::{
    eval::EvalError,
    heap::{Heap, WorkspaceCharge},
};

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
    NoStartOpt,
    Ignored,
}

#[derive(Clone, Copy)]
enum AlphaGroup {
    SingleScriptAtom,
    PositiveLookahead,
    NegativeLookahead,
    PositiveLookbehind,
    NegativeLookbehind,
}

pub(super) fn script_run_opener(rest: &str) -> Option<(usize, bool)> {
    for (prefix, atomic) in [
        ("(*script_run:", false),
        ("(*sr:", false),
        ("(*atomic_script_run:", true),
        ("(*asr:", true),
    ] {
        if rest.starts_with(prefix) {
            return Some((prefix.len(), atomic));
        }
    }
    None
}

fn alpha_group_verb(rest: &str) -> Option<(usize, AlphaGroup)> {
    // A single scalar is always a valid script run, including unassigned
    // and private-use characters. Fast-path a single deterministic atom
    // directly in the backend; variable-length bodies route to the VM.
    if let Some((prefix_len, _)) = script_run_opener(rest) {
        let body = &rest[prefix_len..];
        let (atom, end) = endpoint(body.as_bytes(), 0)?;
        if matches!(atom, Endpoint::CharacterType)
            || matches!(atom, Endpoint::Literal(c) if c.is_alphanumeric() || c == '.')
        {
            return (body.as_bytes().get(end) == Some(&b')'))
                .then_some((prefix_len, AlphaGroup::SingleScriptAtom));
        }
        return None;
    }
    let fixed = [
        ("(*positive_lookahead:", AlphaGroup::PositiveLookahead),
        ("(*negative_lookahead:", AlphaGroup::NegativeLookahead),
        ("(*positive_lookbehind:", AlphaGroup::PositiveLookbehind),
        ("(*negative_lookbehind:", AlphaGroup::NegativeLookbehind),
        ("(*pla:", AlphaGroup::PositiveLookahead),
        ("(*nla:", AlphaGroup::NegativeLookahead),
        ("(*plb:", AlphaGroup::PositiveLookbehind),
        ("(*nlb:", AlphaGroup::NegativeLookbehind),
    ];
    fixed
        .into_iter()
        .find_map(|(text, kind)| rest.starts_with(text).then_some((text.len(), kind)))
}

impl AlphaGroup {
    fn opener(self) -> &'static str {
        match self {
            Self::SingleScriptAtom => "(?:",
            Self::PositiveLookahead => "(?=",
            Self::NegativeLookahead => "(?!",
            Self::PositiveLookbehind => "(?<=",
            Self::NegativeLookbehind => "(?<!",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Unicode,
    Bytes,
    DarwinBytes,
}

#[derive(Clone, Copy)]
struct Startup {
    end: usize,
    ucp: bool,
    newline: Newline,
    backslash_r_anycrlf: bool,
    not_empty: bool,
    not_empty_atstart: bool,
    no_start_opt: bool,
    explicit_utf8: bool,
}

const LIMITS: [&str; 4] = [
    "LIMIT_MATCH",
    "LIMIT_DEPTH",
    "LIMIT_RECURSION",
    "LIMIT_HEAP",
];

// PCRE2 reports the first missing or overflowing decimal digit, even for
// a limit at the end of a preceding sequence of valid startup directives.
fn parse_limit(rest: &str) -> Option<Result<(usize, usize, u32), usize>> {
    let rest = rest.strip_prefix("(*")?;
    let kind = LIMITS
        .iter()
        .position(|name| rest.strip_prefix(name).is_some_and(|s| s.starts_with('=')))?;
    let begin = LIMITS[kind].len() + 1;
    let mut value = 0u32;
    for (i, digit) in rest.bytes().enumerate().skip(begin) {
        if digit == b')' && i != begin {
            return Some(Ok((i + 3, kind, value)));
        }
        if !digit.is_ascii_digit() || value >= u32::MAX / 10 {
            return Some(Err(i + 2));
        }
        value = value * 10 + u32::from(digit - b'0');
    }
    Some(Err(rest.len() + 2))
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
        ("(*NO_START_OPT)", StartupVerb::NoStartOpt),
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
    parse_limit(rest)?
        .ok()
        .map(|(len, _, _)| (len, StartupVerb::Ignored))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ControlVerb {
    CodeUnit,
    Fail,
    Accept,
    Commit,
    Skip,
    Prune,
    Then,
    Mark,
}

/// Parse one of PCRE's upper-case backtracking-control verbs. In the default
/// verb-name syntax the name is every byte up to the first closing
/// parenthesis; an empty optional name is exactly the same as no name.
fn control_verb_parts(rest: &str) -> Option<(usize, ControlVerb, Option<&str>)> {
    let bytes = rest.as_bytes();
    for (name, kind) in [
        ("ACCEPT", ControlVerb::Accept),
        ("COMMIT", ControlVerb::Commit),
        ("PRUNE", ControlVerb::Prune),
        ("THEN", ControlVerb::Then),
        ("MARK", ControlVerb::Mark),
        ("FAIL", ControlVerb::Fail),
        ("SKIP", ControlVerb::Skip),
        ("F", ControlVerb::Fail),
    ] {
        let prefix = format!("(*{name}");
        if !rest.starts_with(&prefix) {
            continue;
        }
        let name_end = prefix.len();
        if bytes.get(name_end) == Some(&b')') {
            return (kind != ControlVerb::Mark).then_some((name_end + 1, kind, None));
        }
        if bytes.get(name_end) == Some(&b':') {
            let close = bytes[name_end + 1..]
                .iter()
                .position(|b| *b == b')')
                .map(|p| name_end + 1 + p)?;
            if kind != ControlVerb::Mark || close > name_end + 1 {
                let name = (close > name_end + 1).then_some(&rest[name_end + 1..close]);
                return Some((close + 1, kind, name));
            }
        }
    }
    if rest.starts_with("(*:") {
        let close = bytes[3..].iter().position(|b| *b == b')').map(|p| 3 + p)?;
        if close > 3 {
            return Some((close + 1, ControlVerb::Mark, Some(&rest[3..close])));
        }
    }
    None
}

fn control_verb(rest: &str) -> Option<(usize, ControlVerb)> {
    control_verb_parts(rest).map(|(len, kind, _)| (len, kind))
}

pub(super) fn needs_vm_features(pattern: &str, caseless: bool) -> bool {
    let bytes = pattern.as_bytes();
    let mut i = startup_settings(pattern).end;
    let mut flags = Flags::new(caseless);
    let mut scopes = Vec::new();
    let has_branch_reset = pattern.contains("(?|");
    while i < bytes.len() {
        let rest = &pattern[i..];
        if flags.extended() && bytes[i] == b'#' {
            i += rest.find('\n').unwrap_or(rest.len());
            continue;
        }
        match bytes[i] {
            b'[' => i = scan_class(bytes, i).unwrap_or(bytes.len()),
            b'\\' => {
                if rest.starts_with(r"\Q") {
                    i = quote_end(pattern, i + 2).1;
                    continue;
                }
                if let Some((len, target, call)) = layout::reference(rest) {
                    if call {
                        if target == "0" || target.starts_with('+') {
                            return true;
                        }
                    } else if flags.restricted() || (flags.caseless() && !has_branch_reset) {
                        return true;
                    }
                    i += len;
                    continue;
                }
                if (flags.restricted() || (flags.caseless() && !has_branch_reset))
                    && bytes
                        .get(i + 1)
                        .is_some_and(|&e| matches!(e, b'1'..=b'9' | b'k' | b'g'))
                {
                    return true;
                }
                i = scalar_end(pattern, (i + 1).min(pattern.len().saturating_sub(1)));
            }
            b'(' => {
                if rest.starts_with("(?#") {
                    i = rest.find(')').map_or(pattern.len(), |n| i + n + 1);
                    continue;
                }
                if let Some((prefix_len, _)) = script_run_opener(rest) {
                    if alpha_group_verb(rest).is_none() {
                        return true;
                    }
                    scopes.push(flags);
                    i += prefix_len;
                    continue;
                }
                if rest.starts_with("(*") {
                    if let Some((verb_len, _)) = alpha_group_verb(rest) {
                        scopes.push(flags);
                        i += verb_len;
                    } else {
                        i = rest.find(')').map_or(pattern.len(), |n| i + n + 1);
                    }
                    continue;
                }
                if rest.starts_with("(?R)") || rest.starts_with("(?(DEFINE)") {
                    return true;
                }
                if (flags.restricted() || (flags.caseless() && !has_branch_reset))
                    && rest.starts_with("(?P=")
                {
                    return true;
                }
                if let Some((len, target, call)) = layout::reference(rest) {
                    if call && (target == "0" || target.starts_with('+')) {
                        return true;
                    }
                    i += len;
                    continue;
                }
                if let Some((next, scoped, updated)) = parse_flags(pattern, i, flags) {
                    if scoped {
                        scopes.push(flags);
                    }
                    flags = updated;
                    i = next;
                    continue;
                }
                scopes.push(flags);
                i += 1;
            }
            b')' => {
                if let Some(prev) = scopes.pop() {
                    flags = prev;
                }
                i += 1;
            }
            _ => i = scalar_end(pattern, i),
        }
    }
    false
}

pub(super) fn needs_program(pattern: &str, caseless: bool) -> bool {
    let startup = startup_settings(pattern);
    pattern[..startup.end].contains("(*LIMIT_")
        || !scan_controls(pattern).0.is_empty()
        || needs_vm_features(pattern, caseless)
}

fn startup_settings(source: &str) -> Startup {
    let mut settings = Startup {
        end: 0,
        ucp: false,
        newline: Newline::Lf,
        backslash_r_anycrlf: false,
        not_empty: false,
        not_empty_atstart: false,
        no_start_opt: false,
        explicit_utf8: false,
    };
    while let Some((len, verb)) = startup_verb(&source[settings.end..]) {
        match verb {
            StartupVerb::Ucp => settings.ucp = true,
            StartupVerb::Utf => settings.explicit_utf8 = true,
            StartupVerb::Newline(newline) => settings.newline = newline,
            StartupVerb::BackslashRAnyCrLf => settings.backslash_r_anycrlf = true,
            StartupVerb::BackslashRUnicode => settings.backslash_r_anycrlf = false,
            StartupVerb::NotEmpty => settings.not_empty = true,
            StartupVerb::NotEmptyAtStart => settings.not_empty_atstart = true,
            StartupVerb::NoStartOpt => settings.no_start_opt = true,
            StartupVerb::Ignored => {}
        }
        settings.end += len;
    }
    settings
}

pub(super) fn initial_search(pattern: &str) -> (&str, bool) {
    let startup = startup_settings(pattern);
    (
        &pattern[startup.end..],
        !startup.no_start_opt && !startup.ucp,
    )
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

/// PCRE2 grapheme clusters are atomic. Put CRLF and controls first,
/// then prepend characters, regional-indicator pairs, emoji ZWJ
/// sequences and Hangul syllables before the general scalar fallback.
/// Extend, ZWJ and spacing marks remain attached to the same cluster.
const GRAPHEME: &str = concat!(
    r"(?>\r\n|[\r\n\p{gcb=Control}]|\p{gcb=Prepend}*(?:",
    r"\p{gcb=Regional_Indicator}{2}|",
    r"\p{Extended_Pictographic}(?:\p{gcb=Extend}*\u{200d}\p{Extended_Pictographic})*|",
    r"\p{gcb=L}*(?:(?:\p{gcb=LV}|\p{gcb=V})\p{gcb=V}*|\p{gcb=LVT})\p{gcb=T}*|",
    r"\p{gcb=L}+|\p{gcb=T}+|[^\r\n\p{gcb=Control}])",
    r"[\p{gcb=Extend}\p{gcb=SpacingMark}\u{200d}]*)",
);

fn walk(
    source: &str,
    caseless: bool,
    mode: Mode,
    mut emit: impl FnMut(&str),
) -> Result<(), &'static str> {
    let mut flags = Flags::new(caseless);
    let mut stack = Vec::new();
    let mut depth = 0;
    let startup = startup_settings(source);
    let mut at = startup.end;
    let track_groups = source[..at].contains("(*LIMIT_");
    let ucp = startup.ucp;
    flags.darwin_bytes = mode == Mode::DarwinBytes && !ucp;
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
            backend_flags(flags, scoped, &mut emit);
            at = next;
            continue;
        }
        match bytes[at] {
            b'\\' => {
                let Some(&escape) = bytes.get(at + 1) else {
                    return Err("trailing pattern escape");
                };
                if flags.restricted() {
                    if matches!(escape, b'1'..=b'9' | b'k' | b'g') {
                        return Err("unsupported restricted case-insensitive reference");
                    }
                    if let Some((Endpoint::Literal(c), end)) = endpoint(bytes, at)
                        && let Some(atom) = restricted::literal(c)
                    {
                        emit(atom);
                        at = end;
                        continue;
                    }
                }
                if let Some((end, kind, negative)) = property_set(source, at) {
                    set(kind, negative, true, flags, &mut emit);
                    at = end;
                    continue;
                }
                if let Some(next) = lexical::scalar_escape(source, at, &mut emit) {
                    at = next;
                    continue;
                }
                if flags.restricted()
                    && matches!(escape, b'p' | b'P')
                    && bytes.get(at + 2) == Some(&b'{')
                {
                    let end = source[at + 3..].find('}').ok_or("missing property end")? + at + 4;
                    emit(&source[at..end]);
                    at = end;
                    continue;
                }
                if escape == b'Q' {
                    let (end, next) = quote_end(source, at + 2);
                    if flags.restricted() {
                        for c in source[at + 2..end].chars() {
                            if let Some(atom) = restricted::literal(c) {
                                emit(atom);
                            } else {
                                let mut buf = [0; 4];
                                emit("(?-x:");
                                quoted(c.encode_utf8(&mut buf), false, &mut emit);
                                emit(")");
                            }
                        }
                    } else if end > at + 2 {
                        emit("(?-x:");
                        quoted(&source[at + 2..end], false, &mut emit);
                        emit(")");
                    }
                    at = next;
                    continue;
                }
                if escape == b'X' {
                    emit(GRAPHEME);
                } else if escape == b'N' {
                    emit("(?-s:");
                    emit(dot_atom(newline));
                    emit(")");
                } else if escape == b'R' {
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
                let rest = &source[at..];
                if flags.restricted() && rest.starts_with("(?P=") {
                    return Err("unsupported restricted case-insensitive reference");
                }
                if flags.restricted()
                    && (rest.starts_with("(?P<")
                        || (rest.starts_with("(?<")
                            && !rest.starts_with("(?<=")
                            && !rest.starts_with("(?<!"))
                        || rest.starts_with("(?'"))
                {
                    let close = if rest.starts_with("(?'") { '\'' } else { '>' };
                    let end = rest[3..].find(close).ok_or("unterminated capture name")? + 4;
                    emit(&rest[..end]);
                    at += end;
                } else if track_groups && source[at..].starts_with("(?:") {
                    // Preserve the distinction between (?:a)+ and a+ when
                    // counting group iterations. The backend otherwise
                    // erases this non-capturing group in its parsed tree.
                    emit("(?:(?=)");
                    at += 3;
                } else if let Some((len, assertion)) = alpha_group_verb(&source[at..]) {
                    emit(assertion.opener());
                    at += len;
                } else {
                    emit("(");
                    at += 1;
                }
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
                if flags.restricted()
                    && let Some(atom) = source[at..end].chars().next().and_then(restricted::literal)
                {
                    emit(atom);
                } else {
                    emit(&source[at..end]);
                }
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
pub(super) fn diagnose(source: &str, utf8: bool) -> Option<(String, usize)> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    // PCRE's leading start-up verbs are compile-time settings, not capture
    // groups or repeatable atoms. The dialect rewrite below consumes the same
    // prefix; the diagnostic scanner must do so as well, otherwise the `*` is
    // misread as a quantifier without a preceding item.
    let startup = startup_settings(source);
    let utf8 = utf8 || startup.explicit_utf8;
    let mut i = startup.end;
    if let Some(Err(offset)) = parse_limit(&source[i..]) {
        return Some(("(*VERB) not recognized or malformed".into(), i + offset));
    }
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
                if e.is_ascii_digit()
                    && e != b'0'
                    && !(e <= b'7' && bytes.get(i + 2).is_some_and(u8::is_ascii_digit))
                {
                    backrefs.push((e - b'0') as usize);
                }
                // Consume a complete scalar before scanning quantifiers. Use
                // the same mode, spacing rules and offsets as in classes.
                if (e == b'x' && bytes.get(i + 2) == Some(&b'{')) || e == b'o' {
                    if let Some(error) = codepoint_error(bytes, i, utf8) {
                        return Some(error);
                    }
                    i = bytes[i + 3..]
                        .iter()
                        .position(|&b| b == b'}')
                        .map_or(len, |n| i + 4 + n);
                } else if e == b'c' {
                    if let Some(error) = codepoint_error(bytes, i, utf8) {
                        return Some(error);
                    }
                    i = (i + 3).min(len);
                } else {
                    i += 2;
                }
                repeatable = true;
                just_quantified = false;
            }
            b'[' => match scan_class_mode(bytes, i, Some(utf8)) {
                Ok(end) => {
                    i = end;
                    repeatable = true;
                    just_quantified = false;
                }
                Err(error) => return Some(error),
            },
            b'(' => {
                if bytes[i..].starts_with(b"(*") {
                    if let Some((verb_len, _)) = script_run_opener(&source[i..]) {
                        depth += 1;
                        i += verb_len;
                        repeatable = false;
                        just_quantified = false;
                        continue;
                    }
                    if let Some((verb_len, _group)) = alpha_group_verb(&source[i..]) {
                        // Scan the group contents after the alphabetic opener.
                        depth += 1;
                        i += verb_len;
                        repeatable = false;
                        just_quantified = false;
                        continue;
                    }
                    if let Some((verb_len, verb)) = control_verb(&source[i..]) {
                        i += verb_len;
                        repeatable = verb == ControlVerb::Accept;
                        just_quantified = false;
                        continue;
                    }
                    if bytes[i..].starts_with(b"(*MARK)")
                        || bytes[i..].starts_with(b"(*MARK:)")
                        || bytes[i..].starts_with(b"(*:)")
                    {
                        let close = bytes[i + 2..]
                            .iter()
                            .position(|b| *b == b')')
                            .map_or(len, |p| i + 2 + p);
                        return Some(("(*MARK) must have an argument".into(), close));
                    }
                    if bytes
                        .get(i + 2)
                        .is_some_and(|byte| byte.is_ascii_lowercase())
                    {
                        // A lower-case verb opening is in PCRE's alpha-assertion
                        // namespace. When the spelling is not one of the valid
                        // assertion openers, PCRE reports at the first colon when
                        // one is present; otherwise it reports just after the
                        // character that terminated the would-be verb name (in
                        // particular, just after the closing parenthesis).
                        let close = bytes[i + 2..]
                            .iter()
                            .position(|b| *b == b')')
                            .map_or(len, |p| i + 2 + p);
                        let colon = bytes[i + 2..close]
                            .iter()
                            .position(|b| *b == b':')
                            .map(|p| i + 2 + p);
                        if let Some(colon) = colon {
                            return Some(("(*alpha_assertion) not recognized".into(), colon));
                        }
                        let mut end_name = i + 2;
                        while end_name < len
                            && (bytes[end_name].is_ascii_alphanumeric() || bytes[end_name] == b'_')
                        {
                            end_name += 1;
                        }
                        let offset = if end_name < len { end_name + 1 } else { len };
                        return Some(("(*alpha_assertion) not recognized".into(), offset));
                    }
                    // Every other parenthesized-star construction is PCRE's
                    // verb syntax. Start-up verbs were consumed before the scan;
                    // anywhere else, and any malformed or unknown spelling, PCRE
                    // reports the verb itself rather than treating `*` as a
                    // quantifier. The one empty spelling `(*)` is not a verb at
                    // all in PCRE's grammar; the star is diagnosed as a bare
                    // quantifier instead.
                    if bytes.get(i + 2) == Some(&b')') {
                        return Some((
                            "quantifier does not follow a repeatable item".into(),
                            i + 2,
                        ));
                    }
                    let close = bytes[i + 2..]
                        .iter()
                        .position(|b| *b == b')')
                        .map_or(len, |p| i + 2 + p);
                    let colon = bytes[i + 2..close]
                        .iter()
                        .position(|b| *b == b':')
                        .map(|p| i + 2 + p);
                    if close == len && control_verb_parts(&format!("{})", &source[i..])).is_some() {
                        return Some(("(*VERB) not recognized or malformed".into(), len));
                    }
                    if let Some(colon) = colon {
                        return Some(("(*VERB) not recognized or malformed".into(), colon));
                    }
                    let mut end_name = i + 2;
                    while end_name < len
                        && (bytes[end_name].is_ascii_alphanumeric() || bytes[end_name] == b'_')
                    {
                        end_name += 1;
                    }
                    let offset = if end_name < len { end_name } else { len };
                    return Some(("(*VERB) not recognized or malformed".into(), offset));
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
                    if let Some((ref_len, _, true)) = layout::reference(&source[i..]) {
                        i += ref_len;
                        repeatable = true;
                        just_quantified = false;
                        continue;
                    }
                    if bytes[i..].starts_with(b"(?R)") {
                        i += 4;
                        repeatable = true;
                        just_quantified = false;
                        continue;
                    }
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
                        && matches!(
                            bytes[j],
                            b'i' | b'r' | b'm' | b's' | b'x' | b'U' | b'J' | b'-'
                        )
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
                    let tail = &bytes[i + 1..];
                    if tail.starts_with(b"?<=") || tail.starts_with(b"?<!") {
                        i += 4;
                    } else if tail.starts_with(b"?=") || tail.starts_with(b"?!") {
                        i += 3;
                    } else {
                        if tail.starts_with(b"?<")
                            || tail.starts_with(b"?P<")
                            || tail.starts_with(b"?'")
                        {
                            captures += 1;
                        }
                        i += 2;
                    }
                    depth += 1;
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
                if matches!(bytes.get(i), Some(b'?' | b'+')) {
                    i += 1;
                }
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
        if let Err(err) = layout::check(source, utf8) {
            return Some(err);
        }
        return Some(("missing closing parenthesis".into(), len));
    }
    if let Some(&bad) = backrefs.iter().find(|&&n| n > captures) {
        let _ = bad;
        return Some(("reference to non-existent subpattern".into(), len));
    }
    layout::check(source, utf8).err()
}

fn escape_error(byte: u8, offset: usize) -> Option<(String, usize)> {
    let reason = match byte {
        b'F' | b'L' | b'l' | b'U' | b'u' => {
            r"PCRE2 does not support \F, \L, \l, \N{name}, \U, or \u"
        }
        b'i' | b'j' | b'm' | b'q' | b'y' | b'I' | b'J' | b'M' | b'O' | b'T' | b'Y' => {
            r"unrecognized character follows \"
        }
        _ => return None,
    };
    Some((reason.into(), offset))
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

fn skip_hex_space(bytes: &[u8], mut at: usize) -> usize {
    while matches!(bytes.get(at), Some(b' ' | b'\t')) {
        at += 1;
    }
    at
}

/// PCRE2 applies the active code-unit limit before the backend sees
/// scalar escapes. Offsets in compile warnings refer to the original
/// spelling, including the closing brace.
fn codepoint_error(bytes: &[u8], at: usize, utf8: bool) -> Option<(String, usize)> {
    let tail = &bytes[at..];
    if tail.starts_with(br"\c") {
        let Some(&next) = tail.get(2) else {
            return Some((r"\c at end of pattern".into(), bytes.len()));
        };
        if !(0x20..=0x7E).contains(&next) {
            let char_len = match next {
                0..=127 => 1,
                192..=223 => 2,
                224..=239 => 3,
                _ => 4,
            };
            return Some((
                r"\c must be followed by a printable ASCII character".into(),
                (at + 2 + char_len).min(bytes.len()),
            ));
        }
        return None;
    }
    if tail.starts_with(br"\o") {
        if tail.get(2) != Some(&b'{') {
            return Some((r"missing opening brace after \o".into(), at + 2));
        }
        let digits = skip_hex_space(bytes, at + 3);
        let mut stop = digits;
        while bytes.get(stop).is_some_and(|b| matches!(b, b'0'..=b'7')) {
            stop += 1;
        }
        let end = stop;
        stop = skip_hex_space(bytes, stop);
        if end == digits && stop == bytes.len() {
            return Some((
                r"digits missing after \x or in \x{} or \o{} or \N{U+}".into(),
                stop,
            ));
        }
        if bytes.get(stop) != Some(&b'}') {
            return Some((
                r"non-octal character in \o{} (closing brace missing?)".into(),
                (stop + 1).min(bytes.len()),
            ));
        }
        if end == digits {
            return Some((
                r"digits missing after \x or in \x{} or \o{} or \N{U+}".into(),
                stop,
            ));
        }
        let oct = std::str::from_utf8(&bytes[digits..end]).ok()?;
        let value = u32::from_str_radix(oct, 8).unwrap_or(u32::MAX);
        if value > if utf8 { 0x10ffff } else { 255 } {
            return Some((
                r"character code point value in \x{} or \o{} is too large".into(),
                stop,
            ));
        }
        if (0xd800..=0xdfff).contains(&value) {
            return Some((
                "disallowed Unicode code point (>= 0xd800 && <= 0xdfff)".into(),
                stop,
            ));
        }
        return None;
    }
    let named = tail.starts_with(br"\N{");
    if !named && !tail.starts_with(br"\x{") {
        return None;
    }
    if named && !tail.starts_with(br"\N{U+") {
        if parse_braced_quantifier(bytes, at + 2).is_some() {
            return None;
        }
        return Some((
            r"PCRE2 does not support \F, \L, \l, \N{name}, \U, or \u".into(),
            at + 3,
        ));
    }
    let mut digits = at + if named { 5 } else { 3 };
    if !named {
        digits = skip_hex_space(bytes, digits);
    }
    let mut stop = digits;
    while bytes.get(stop).is_some_and(u8::is_ascii_hexdigit) {
        stop += 1;
    }
    let end = stop;
    stop = skip_hex_space(bytes, stop);
    if named && !utf8 {
        let offset = stop + usize::from(bytes.get(stop) == Some(&b'}'));
        return Some((
            r"\N{U+dddd} is supported only in Unicode (UTF) mode".into(),
            offset,
        ));
    }
    if end == digits && stop == bytes.len() {
        return Some((
            r"digits missing after \x or in \x{} or \o{} or \N{U+}".into(),
            stop,
        ));
    }
    if bytes.get(stop) != Some(&b'}') {
        return Some((
            r"non-hex character in \x{} (closing brace missing?)".into(),
            (stop + 1).min(bytes.len()),
        ));
    }
    if end == digits {
        if named && stop > digits {
            return None;
        }
        return Some((
            r"digits missing after \x or in \x{} or \o{} or \N{U+}".into(),
            stop,
        ));
    }
    let hex = std::str::from_utf8(&bytes[digits..end]).ok()?;
    let value = u32::from_str_radix(hex, 16).unwrap_or(u32::MAX);
    if value > if utf8 { 0x10ffff } else { 255 } {
        return Some((
            r"character code point value in \x{} or \o{} is too large".into(),
            stop,
        ));
    }
    if (0xd800..=0xdfff).contains(&value) {
        return Some((
            "disallowed Unicode code point (>= 0xd800 && <= 0xdfff)".into(),
            stop,
        ));
    }
    None
}

/// Decode one range endpoint, including its full original byte span.
/// A character type like \d can occur in a class but cannot bound a range.
/// Leave quoted runs, POSIX classes and compound escapes to their scanners.
enum Endpoint {
    Literal(char),
    CharacterType,
}

fn endpoint(bytes: &[u8], start: usize) -> Option<(Endpoint, usize)> {
    let byte = *bytes.get(start)?;
    let mut at = start;
    if byte == b'\\' {
        let escape = *bytes.get(start + 1)?;
        if escape == b'o' {
            let tail = &bytes[start + 2..];
            if tail.first() != Some(&b'{') {
                return None;
            }
            let digits = skip_hex_space(tail, 1);
            let n = tail[digits..]
                .iter()
                .take_while(|c| matches!(c, b'0'..=b'7'))
                .count();
            if n == 0 {
                return None;
            }
            let digit_end = start + 2 + digits + n;
            let end = skip_hex_space(bytes, digit_end);
            if bytes.get(end) != Some(&b'}') {
                return None;
            }
            let value = u32::from_str_radix(
                std::str::from_utf8(&bytes[start + 2 + digits..digit_end]).ok()?,
                8,
            )
            .ok()?;
            return Some((Endpoint::Literal(char::from_u32(value)?), end + 1));
        }
        if escape == b'c' {
            let byte = *bytes.get(start + 2)?;
            if !(0x20..=0x7E).contains(&byte) {
                return None;
            }
            let control = byte.to_ascii_uppercase() ^ 0x40;
            return Some((Endpoint::Literal(char::from(control)), start + 3));
        }
        if matches!(escape, b'x' | b'N') {
            let tail = &bytes[start + 2..];
            let prefix = if escape == b'N' {
                tail.starts_with(b"{U+").then_some(3)?
            } else {
                usize::from(tail.first() == Some(&b'{'))
            };
            let digits = if prefix == 1 {
                skip_hex_space(tail, prefix)
            } else {
                prefix
            };
            let n = tail[digits..]
                .iter()
                .take(if prefix == 0 { 2 } else { usize::MAX })
                .take_while(|c| c.is_ascii_hexdigit())
                .count();
            let digit_end = start + 2 + digits + n;
            let end = if prefix != 0 {
                skip_hex_space(bytes, digit_end)
            } else {
                digit_end
            };
            if prefix != 0 && bytes.get(end) != Some(&b'}') {
                return None;
            }
            let value = u32::from_str_radix(
                std::str::from_utf8(&bytes[start + 2 + digits..digit_end]).ok()?,
                16,
            )
            .ok()?;
            return Some((
                Endpoint::Literal(char::from_u32(value)?),
                end + usize::from(prefix != 0),
            ));
        }
        if matches!(
            escape,
            b's' | b'S' | b'd' | b'D' | b'w' | b'W' | b'v' | b'V' | b'h' | b'H'
        ) {
            return Some((Endpoint::CharacterType, start + 2));
        }
        if escape.is_ascii_alphanumeric() {
            return None;
        }
        at += 1;
    } else if matches!(byte, b'[' | b']') {
        return None;
    }
    let len = match bytes[at] {
        0..=127 => 1,
        192..=223 => 2,
        224..=239 => 3,
        _ => 4,
    };
    let end = at + len;
    let value = std::str::from_utf8(bytes.get(at..end)?)
        .ok()?
        .chars()
        .next()?;
    Some((Endpoint::Literal(value), end))
}

fn scan_class(bytes: &[u8], start: usize) -> Result<usize, (String, usize)> {
    scan_class_mode(bytes, start, None)
}
fn scan_class_mode(
    bytes: &[u8],
    start: usize,
    utf8: Option<bool>,
) -> Result<usize, (String, usize)> {
    let len = bytes.len();
    let mut i = start + 1;
    if bytes.get(i) == Some(&b'^') {
        i += 1;
    }
    if bytes.get(i) == Some(&b']') {
        i += 1;
    }
    while i < len {
        if let Some((left, end)) = endpoint(bytes, i) {
            if let Some(err) = utf8.and_then(|mode| codepoint_error(bytes, i, mode)) {
                return Err(err);
            }
            if bytes.get(end) == Some(&b'-') && bytes.get(end + 1).is_some_and(|&c| c != b']') {
                let Endpoint::Literal(low) = left else {
                    return Err(("invalid range in character class".into(), end + 1));
                };
                if let Some(err) = utf8.and_then(|mode| codepoint_error(bytes, end + 1, mode)) {
                    return Err(err);
                }
                if let Some((right, after)) = endpoint(bytes, end + 1) {
                    let Endpoint::Literal(high) = right else {
                        return Err(("invalid range in character class".into(), after));
                    };
                    if low > high {
                        return Err(("range out of order in character class".into(), after));
                    }
                    // Consume the whole range. Any hyphen immediately after
                    // its endpoint is literal in PCRE.
                    i = after;
                    continue;
                }
            }
            i = end;
            continue;
        }
        match bytes[i] {
            b'\\' => {
                if let Some(err) = utf8.and_then(|mode| codepoint_error(bytes, i, mode)) {
                    return Err(err);
                }
                if bytes.get(i + 1) == Some(&b'C') {
                    return Err((
                        "escape sequence is invalid in character class".into(),
                        i + 2,
                    ));
                }
                if bytes.get(i + 1) == Some(&b'Q') {
                    i += 2;
                    while i + 1 < len && !bytes[i..].starts_with(br"\E") {
                        i += 1;
                    }
                } else if let Some(&e) = bytes.get(i + 1)
                    && let Some(err) = escape_error(e, i + 2)
                {
                    return Err(err);
                }
                i = (i + 2).min(len);
            }
            b']' => return Ok(i + 1),
            b'[' if bytes.get(i + 1) == Some(&b':') => {
                let mut end = i + 2;
                while end + 1 < len && !(bytes[end] == b':' && bytes[end + 1] == b']') {
                    end += 1;
                }
                if end + 1 < len {
                    let name = &bytes[i + 2..end];
                    let known = name.is_empty()
                        || std::str::from_utf8(name.strip_prefix(b"^").unwrap_or(name))
                            .ok()
                            .and_then(Kind::posix)
                            .is_some();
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
            _ => i += 1,
        }
    }
    Err(("missing terminating ] for character class".into(), len))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum FlatControlAction {
    Commit,
    Skip,
    Prune,
    Then,
}

#[derive(Debug)]
pub(super) struct ControlRewrite {
    pub(super) source: String,
    pub(super) probes: Vec<String>,
    pub(super) actions: Vec<FlatControlAction>,
}

#[derive(Debug)]
struct ScannedControl {
    start: usize,
    end: usize,
    kind: ControlVerb,
    name: Option<String>,
    depth: usize,
}

fn scan_controls(source: &str) -> (Vec<ScannedControl>, bool, bool) {
    let bytes = source.as_bytes();
    let mut tokens = Vec::new();
    let mut i = startup_settings(source).end;
    let mut depth = 0usize;
    let mut flags = Flags::new(false);
    let mut scopes = Vec::new();
    let mut top_level_alternation = false;
    let mut top_level_inline_flags = false;
    while i < bytes.len() {
        match bytes[i] {
            b'#' if flags.extended() => i += source[i..].find('\n').unwrap_or(bytes.len() - i),
            b'\\' => {
                if bytes.get(i + 1) == Some(&b'C') {
                    tokens.push(ScannedControl {
                        start: i,
                        end: i + 2,
                        kind: ControlVerb::CodeUnit,
                        name: None,
                        depth,
                    });
                    i += 2;
                } else if bytes.get(i + 1) == Some(&b'Q') {
                    let (_, next) = quote_end(source, i + 2);
                    i = next;
                } else {
                    i = scalar_end(source, (i + 1).min(source.len().saturating_sub(1)));
                }
            }
            b'[' => {
                i = scan_class(bytes, i).unwrap_or(source.len());
            }
            b'(' => {
                if source[i..].starts_with("(?#") {
                    i = source[i + 3..]
                        .find(')')
                        .map_or(source.len(), |n| i + 3 + n + 1);
                    continue;
                }
                if let Some((end, kind, name)) = control_verb_parts(&source[i..]) {
                    tokens.push(ScannedControl {
                        start: i,
                        end: i + end,
                        kind,
                        name: name.map(str::to_owned),
                        depth,
                    });
                    i += end;
                    continue;
                }
                if let Some((next, scoped, updated)) = parse_flags(source, i, flags) {
                    if scoped {
                        scopes.push(flags);
                        depth += 1;
                    } else if depth == 0 {
                        top_level_inline_flags = true;
                    }
                    flags = updated;
                    i = next;
                    continue;
                }
                scopes.push(flags);
                depth += 1;
                i += 1;
            }
            b')' => {
                if let Some(previous) = scopes.pop() {
                    flags = previous;
                }
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b'|' => {
                top_level_alternation |= depth == 0;
                i += 1;
            }
            _ => i = scalar_end(source, i),
        }
    }
    (tokens, top_level_alternation, top_level_inline_flags)
}

fn copy_range_excluding_controls(
    output: &mut String,
    source: &str,
    start: usize,
    end: usize,
    tokens: &[ScannedControl],
) {
    let mut cursor = start;
    for token in tokens
        .iter()
        .filter(|token| token.start >= start && token.start < end)
    {
        if cursor < token.start {
            output.push_str(&source[cursor..token.start]);
        }
        // Control verbs have no consuming pattern text of their own. Once
        // their search effect has been encoded by the layout, the verb itself
        // is omitted; MARK spelling is likewise omitted because R exposes no
        // mark metadata.
        cursor = token.end.max(cursor);
    }
    if cursor < end {
        output.push_str(&source[cursor..end]);
    }
}

fn rewrite_fail_marks(source: &str, tokens: &[ScannedControl]) -> String {
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0;
    for token in tokens {
        output.push_str(&source[cursor..token.start]);
        if token.kind == ControlVerb::Fail {
            output.push_str("(*FAIL)");
        }
        cursor = token.end;
    }
    output.push_str(&source[cursor..]);
    output
}

fn barrier_layout(
    source: &str,
    tokens: &[ScannedControl],
    barriers: &[usize],
    upto: Option<usize>,
) -> String {
    let startup = startup_settings(source).end;
    let mut output = String::with_capacity(source.len() + barriers.len() * 5);
    output.push_str(&source[..startup]);
    let mut cursor = startup;
    let count = upto.map_or(barriers.len(), |n| n + 1);
    for &token_index in barriers.iter().take(count) {
        let token = &tokens[token_index];
        output.push_str("(?>");
        copy_range_excluding_controls(&mut output, source, cursor, token.start, tokens);
        output.push(')');
        cursor = token.end;
    }
    if upto.is_none() {
        copy_range_excluding_controls(&mut output, source, cursor, source.len(), tokens);
    }
    output
}

fn rewrite_accept(source: &str, tokens: &[ScannedControl], first_accept: usize) -> String {
    let startup = startup_settings(source).end;
    let first = &tokens[first_accept];
    let mut prefix = String::new();
    copy_range_excluding_controls(&mut prefix, source, startup, first.start, tokens);
    let mut suffix = String::new();
    copy_range_excluding_controls(&mut suffix, source, first.end, source.len(), tokens);
    let mut output = String::with_capacity(source.len() + 10);
    output.push_str(&source[..startup]);
    output.push_str("(?:");
    output.push_str(&prefix);
    output.push_str("|(?!)");
    output.push_str(&suffix);
    output.push(')');
    output
}

/// Rewrite the backtracking-control subset whose observable PCRE semantics are
/// compositional in a flat concatenation. In that subset a control verb is an
/// irrevocable checkpoint: atomicizing the fragment to its left is exactly the
/// backtracking restriction, while the compiled probe prefixes let the caller
/// observe which checkpoint was reached for COMMIT/SKIP search control.
/// Nested alternations, subroutines, and assertions are deliberately left
/// untouched rather than approximated.
pub(super) fn rewrite_controls(source: &str) -> Option<ControlRewrite> {
    let (mut tokens, top_level_alternation, top_level_inline_flags) = scan_controls(source);
    if tokens.is_empty() || tokens.iter().any(|t| t.kind == ControlVerb::CodeUnit) {
        return None;
    }

    // Flat checkpoint probes duplicate the preceding source. Keep that
    // optimization small, routing longer chains to the iterative matcher.
    if tokens.len() > 8
        && tokens
            .iter()
            .any(|t| !matches!(t.kind, ControlVerb::Fail | ControlVerb::Mark))
    {
        return None;
    }
    // A named SKIP with no MARK of the same name is ignored by PCRE. Removing
    // it is exact. A matching MARK needs the backtracking-path name lattice,
    // which is outside the compositional subset.
    let mark_names: Vec<String> = tokens
        .iter()
        .filter_map(|token| {
            (token.kind == ControlVerb::Mark)
                .then(|| token.name.clone())
                .flatten()
        })
        .collect();
    for token in &mut tokens {
        if token.kind == ControlVerb::Skip
            && let Some(name) = token.name.as_deref()
        {
            if mark_names.iter().any(|mark| mark == name) {
                return None;
            }
            token.kind = ControlVerb::Mark;
            token.name = None;
        }
    }

    if tokens
        .iter()
        .all(|token| matches!(token.kind, ControlVerb::Fail | ControlVerb::Mark))
    {
        return Some(ControlRewrite {
            source: rewrite_fail_marks(source, &tokens),
            probes: Vec::new(),
            actions: Vec::new(),
        });
    }

    if top_level_alternation
        || top_level_inline_flags
        || tokens.iter().any(|token| token.depth != 0)
    {
        return None;
    }

    // PCRE's start-of-match optimization can skip a leading COMMIT entirely at
    // positions where the first consuming atom cannot start. Emulating that
    // optimizer would require reproducing PCRE's first-byte analysis, so the
    // compositional implementation supports the explicit NO_START_OPT lattice
    // and leaves the optimized leading-COMMIT spelling unsupported.
    let startup = startup_settings(source);
    if !startup.no_start_opt
        && tokens
            .iter()
            .any(|token| token.kind == ControlVerb::Commit && token.start == startup.end)
    {
        return None;
    }
    for token in &tokens {
        let next = source.as_bytes().get(token.end);
        if matches!(next, Some(b'?' | b'*' | b'+' | b'{')) {
            return None;
        }
    }

    if let Some(first_accept) = tokens
        .iter()
        .position(|token| token.kind == ControlVerb::Accept)
    {
        if !tokens
            .iter()
            .all(|token| matches!(token.kind, ControlVerb::Accept | ControlVerb::Mark))
        {
            return None;
        }
        return Some(ControlRewrite {
            source: rewrite_accept(source, &tokens, first_accept),
            probes: Vec::new(),
            actions: Vec::new(),
        });
    }

    if !tokens.iter().all(|token| {
        matches!(
            token.kind,
            ControlVerb::Commit
                | ControlVerb::Skip
                | ControlVerb::Prune
                | ControlVerb::Then
                | ControlVerb::Mark
        )
    }) {
        return None;
    }
    let barriers: Vec<usize> = tokens
        .iter()
        .enumerate()
        .filter_map(|(index, token)| {
            matches!(
                token.kind,
                ControlVerb::Commit | ControlVerb::Skip | ControlVerb::Prune | ControlVerb::Then
            )
            .then_some(index)
        })
        .collect();
    if barriers.is_empty() {
        return None;
    }
    let actions = barriers
        .iter()
        .map(|&index| match tokens[index].kind {
            ControlVerb::Commit => FlatControlAction::Commit,
            ControlVerb::Skip => FlatControlAction::Skip,
            ControlVerb::Prune => FlatControlAction::Prune,
            ControlVerb::Then => FlatControlAction::Then,
            _ => unreachable!(),
        })
        .collect();
    let probes = (0..barriers.len())
        .map(|index| barrier_layout(source, &tokens, &barriers, Some(index)))
        .collect();
    Some(ControlRewrite {
        source: barrier_layout(source, &tokens, &barriers, None),
        probes,
        actions,
    })
}

pub(super) fn not_empty(source: &str) -> bool {
    startup_settings(source).not_empty
}

pub(super) fn not_empty_atstart(source: &str) -> bool {
    startup_settings(source).not_empty_atstart
}

pub(super) fn prepare(
    heap: &mut Heap,
    source: &str,
    caseless: bool,
    mode: Mode,
) -> Result<(String, WorkspaceCharge), BuildError> {
    let mut length = 0usize;
    let mut opens = 0usize;
    let _flags = heap.reserve_workspace(
        source
            .matches('(')
            .count()
            .saturating_mul(4 * size_of::<Flags>())
            .saturating_add(256),
    )?;
    walk(source, caseless, mode, |text| {
        length = length.saturating_add(text.len());
        opens = opens.saturating_add(text.matches('(').count());
    })
    .map_err(|_| BuildError::Syntax)?;
    if length > 4 * 1024 * 1024 {
        return Err(EvalError::TypeError("regex workspace exceeds session memory limit").into());
    }
    // Assertions can add a pair of edits per open. Include simultaneous
    // source and output strings, a possible case prefix and Vec growth.
    let edits = 8 * size_of::<(usize, usize, &str)>() + 4 * size_of::<usize>() + 16;
    let charge = heap.reserve_workspace(
        length
            .saturating_mul(3)
            .saturating_add(opens.saturating_mul(edits))
            .saturating_add(512),
    )?;
    let mut output = String::with_capacity(length);
    walk(source, caseless, mode, |text| output.push_str(text)).map_err(|_| BuildError::Syntax)?;
    let lowered = normalize_assertion_repeats(output).map_err(|reason| {
        if reason.contains("memory limit") {
            BuildError::Session(EvalError::TypeError(reason))
        } else {
            BuildError::Syntax
        }
    })?;
    Ok((lowered, charge))
}

// Assertions are zero-width, so PCRE2 reduces a positive repeat count
// to one test. Keep a zero-count test in an unreachable branch to preserve
// capture numbering. Optional tests must retain greedy/lazy branch order.
fn normalize_assertion_repeats(source: String) -> Result<String, &'static str> {
    if !source.contains("(?")
        || !source.contains("(?(?")
            && ![")?", ")*", ")+", "){"]
                .iter()
                .any(|part| source.contains(part))
    {
        return Ok(source);
    }
    let bytes = source.as_bytes();
    let mut stack = Vec::new();
    let mut edits = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'[' => i = scan_class(bytes, i).unwrap_or(bytes.len()),
            b'(' => {
                if stack.len() >= 128 {
                    return Err("pattern is too deeply nested");
                }
                stack.push(i);
                i += 1;
            }
            b')' => {
                if edits.len() > 32 * 1024 {
                    return Err("regex workspace exceeds session memory limit");
                }
                i += 1;
                let Some(open) = stack.pop() else { continue };
                if !["(?=", "(?!", "(?<=", "(?<!"]
                    .iter()
                    .any(|prefix| source[open..].starts_with(prefix))
                {
                    continue;
                }
                if open >= 2 && &bytes[open - 2..open] == b"(?" {
                    // The backend parses an expression inside the condition
                    // delimiters. PCRE shares these with the assertion itself.
                    edits.push((open, open, "("));
                    edits.push((i, i, ")"));
                    continue;
                }
                let (mut end, lo, hi) = match bytes.get(i) {
                    Some(b'?' | b'*') => (i + 1, 0, None),
                    Some(b'+') => (i + 1, 1, None),
                    Some(b'{') => {
                        let Some((close, lo, hi)) = parse_braced_quantifier(bytes, i) else {
                            continue;
                        };
                        (close + 1, lo, hi)
                    }
                    _ => continue,
                };
                let lazy = bytes.get(end) == Some(&b'?');
                let atomic = bytes.get(end) == Some(&b'+');
                end += usize::from(lazy || atomic);
                let (before, after) = if hi == Some(0) {
                    ("(?:(?!)", "|)")
                } else if lo > 0 {
                    ("", "")
                } else if lazy {
                    ("(?:|", ")")
                } else if atomic {
                    ("(?>", "|)")
                } else {
                    ("(?:", "|)")
                };
                edits.push((open, open, before));
                edits.push((i, end, after));
                i = end;
            }
            _ => i += 1,
        }
    }
    if edits.is_empty() {
        return Ok(source);
    }
    edits.sort_by_key(|e| e.0);
    let length = edits
        .iter()
        .fold(source.len(), |len, (a, b, part)| len - (b - a) + part.len());
    if length > 4 * 1024 * 1024 {
        return Err("regex workspace exceeds session memory limit");
    }
    let mut out = String::with_capacity(length);
    let mut from = 0;
    for (a, b, part) in edits {
        out.push_str(&source[from..a]);
        out.push_str(part);
        from = b;
    }
    out.push_str(&source[from..]);
    Ok(out)
}
