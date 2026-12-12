//! Syntax where PCRE2's capture numbering and compile diagnostics differ
//! from the backend. Offsets refer to the original pattern, in bytes.
use super::{
    flags::{Flags, parse_flags},
    lexical::{quote_end, scalar_end},
    scan_class, startup_settings,
};
use fancy_regex::Expr;
use r_core::{
    eval::EvalError,
    heap::{DiagnosticCharge, Heap},
};
use std::collections::BTreeMap;
use std::rc::Rc;

type Diagnostic = (String, usize);

#[derive(Clone, Copy)]
struct Scope {
    flags: Flags,
    body: Option<(usize, usize, Flags)>,
    assertion: bool,
    behind: Option<usize>,
    reset: Option<(usize, usize)>,
}

fn width(expr: &Expr, depth: usize) -> Option<(usize, usize)> {
    if depth == 0 {
        return None;
    }
    let child = |expr: &Expr| width(expr, depth - 1);
    match expr {
        Expr::Empty
        | Expr::Assertion(_)
        | Expr::LookAround(..)
        | Expr::KeepOut
        | Expr::ContinueFromPreviousMatchEnd => Some((0, 0)),
        Expr::Literal { val, .. } => {
            let n = val.chars().count();
            Some((n, n))
        }
        Expr::Any { .. } | Expr::Delegate { .. } => Some((1, 1)),
        Expr::Group(node) => child(node),
        Expr::AtomicGroup(node) => child(node),
        Expr::GeneralNewline { .. } => Some((1, 2)),
        Expr::Concat(nodes) => nodes.iter().try_fold((0usize, 0usize), |(lo, hi), node| {
            let (a, b) = child(node)?;
            Some((lo.saturating_add(a), hi.saturating_add(b)))
        }),
        Expr::Alt(nodes) => nodes
            .iter()
            .try_fold((usize::MAX, 0usize), |(lo, hi), node| {
                let (a, b) = child(node)?;
                Some((lo.min(a), hi.max(b)))
            }),
        Expr::Repeat {
            child: node,
            lo,
            hi,
            ..
        } => {
            let (a, b) = child(node)?;
            Some((a.saturating_mul(*lo), b.saturating_mul(*hi)))
        }
        _ => None,
    }
}

const UNLIMITED: &str = "length of lookbehind assertion is not limited";
fn check_behind(body: &str, at: usize) -> Result<(), Diagnostic> {
    // Top-level alternatives may have different fixed lengths. PCRE2's
    // default 255-unit bound applies only if a branch is variable.
    let Ok(tree) = Expr::parse_tree(body) else {
        return Ok(());
    };
    let branches = if let Expr::Alt(branches) = &tree.expr {
        branches.as_slice()
    } else {
        std::slice::from_ref(&tree.expr)
    };
    let mut variable = false;
    let mut largest = 0;
    for branch in branches {
        if let Some((lo, hi)) = width(branch, 48) {
            if hi == usize::MAX {
                return Err((UNLIMITED.into(), at));
            }
            largest = largest.max(hi);
            variable |= lo != hi;
        }
    }
    if variable && largest > 255 {
        return Err((
            "branch too long in variable-length lookbehind assertion".into(),
            at,
        ));
    }
    Ok(())
}

fn name_end(source: &str, start: usize, close: u8) -> Result<usize, Diagnostic> {
    let mut end = start;
    for ch in source[start..].chars() {
        if ch != '_' && !ch.is_alphanumeric() {
            break;
        }
        if end == start && ch.is_ascii_digit() {
            return Err((
                "subpattern name must start with a non-digit".into(),
                start + 1,
            ));
        }
        end += ch.len_utf8();
    }
    if end == start {
        return Err(("subpattern name expected".into(), start));
    }
    if source.as_bytes().get(end) != Some(&close) {
        return Err((
            "syntax error in subpattern name (missing terminator?)".into(),
            end,
        ));
    }
    Ok(end)
}

const MISSING: &str = "reference to non-existent subpattern";

/// PCRE branch reset reuses logical capture numbers across alternatives.
/// Lower it to a non-capturing group while preserving a mapping back to
/// the physical groups allocated by the backend.
#[derive(Default)]
pub(in super::super) struct Groups {
    pub(in super::super) slots: Vec<Vec<usize>>,
    pub(in super::super) names: Vec<Option<String>>,
    physical: usize,
    _charge: Option<DiagnosticCharge>,
}

impl Groups {
    fn retained(&self) -> usize {
        // Include the two Rc counters. Each name and each list of physical
        // capture numbers owns independent storage.
        size_of::<Self>()
            + 2 * size_of::<usize>()
            + self.slots.capacity() * size_of::<Vec<usize>>()
            + self.names.capacity() * size_of::<Option<String>>()
            + self
                .slots
                .iter()
                .map(|v| v.capacity() * size_of::<usize>())
                .sum::<usize>()
            + self
                .names
                .iter()
                .flatten()
                .map(String::capacity)
                .sum::<usize>()
    }

    fn capture(&mut self, index: usize, name: Option<&str>) {
        if index == self.slots.len() {
            self.slots.push(Vec::new());
            self.names.push(None);
        }
        self.slots[index].push(self.physical);
        if let Some(name) = name {
            self.names[index] = Some(name.to_owned())
        }
        self.physical += 1;
    }
}

/// A subroutine re-runs the target pattern, but PCRE restores its
/// captures afterwards. Inlining a closed, non-recursive leaf as a
/// non-capturing group preserves that distinction from a backreference.
enum Edit {
    Capture,
    Reset,
    Octal(u32),
    Reference(usize),
    Call(usize),
}

#[derive(Default)]
struct Layout {
    groups: Groups,
    edits: Vec<(usize, usize, Edit)>,
    bodies: BTreeMap<usize, (usize, usize, Flags)>,
    duplicate: bool,
}

// The scanner is iterative. Bound its scope stack, B-tree entries,
// deferred references and capture slots before either diagnostic or
// lowering pass. Count potential operators without allocating a token
// array. Escaped operators only make this preflight more conservative.
pub(in super::super) fn reserve_scan(
    heap: &mut Heap,
    source: &str,
    mapping: bool,
) -> Result<DiagnosticCharge, EvalError> {
    let opens = source.matches('(').count();
    let escapes = source.matches('\\').count();
    let names = source.matches("(?<").count()
        + source.matches("(?P<").count()
        + source.matches("(?'").count();
    // Include both old and new Vec allocations during growth. Each named
    // group enters two maps; mapping additionally tracks group bodies.
    // Allow a complete root node for each map plus split node slack.
    let mut bytes = source
        .len()
        .saturating_mul(2)
        .saturating_add(opens.saturating_mul(4 * size_of::<Scope>()))
        .saturating_add((opens + escapes).saturating_mul(4 * size_of::<(&str, usize)>()));
    if names > 0 {
        bytes = bytes
            .saturating_add(1024)
            .saturating_add(names.saturating_mul(256));
    }
    if mapping {
        bytes = bytes
            .saturating_add(2048)
            .saturating_add(opens.saturating_mul(512))
            .saturating_add(
                (opens + escapes).saturating_mul(4 * size_of::<(usize, usize, Edit)>()),
            );
    }
    if opens + escapes != 0 {
        bytes = bytes.saturating_add(1024);
    }
    if source.contains("(?<=") || source.contains("(?<!") {
        // check_behind parses at most one lookbehind body at a time.
        bytes = bytes.saturating_add(source.len().saturating_mul(256));
    }
    if bytes > 4 * 1024 * 1024 {
        return Err(EvalError::TypeError(
            "regex workspace exceeds session memory limit",
        ));
    }
    heap.reserve_diagnostic(bytes)
}

pub(in super::super) struct Mapped {
    pub(in super::super) source: String,
    pub(in super::super) groups: Rc<Groups>,
    _source_charge: DiagnosticCharge,
}

pub(super) fn check(source: &str, utf8: bool) -> Result<(), Diagnostic> {
    scan(source, None, false, utf8)
}

pub(in super::super) fn groups(
    heap: &mut Heap,
    source: &str,
    caseless: bool,
    invalid: impl Fn() -> EvalError,
) -> Result<Option<Mapped>, EvalError> {
    if !source.contains("(?")
        && !source.contains(r"\g")
        && !source
            .as_bytes()
            .windows(2)
            .any(|p| p[0] == b'\\' && p[1].is_ascii_digit())
    {
        return Ok(None);
    }
    let scan_charge = reserve_scan(heap, source, true)?;
    let mut layout = Layout::default();
    layout.groups.capture(0, None);
    scan(source, Some(&mut layout), caseless, false).map_err(|_| invalid())?;
    if !layout.duplicate
        && layout
            .edits
            .iter()
            .all(|(_, _, edit)| matches!(edit, Edit::Capture))
    {
        return Ok(None);
    }
    let mut len = 0usize;
    emit(&layout, source, |s| len = len.saturating_add(s.len())).map_err(|_| invalid())?;
    if len > 128 * 1024 {
        return Err(invalid());
    }
    let source_charge = heap.reserve_diagnostic(len)?;
    let mut emitted = String::new();
    emitted
        .try_reserve_exact(len)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    emit(&layout, source, |s| emitted.push_str(s)).map_err(|_| invalid())?;
    let Layout {
        mut groups,
        edits,
        bodies,
        ..
    } = layout;
    drop((edits, bodies, scan_charge));
    groups._charge = Some(heap.reserve_diagnostic(groups.retained())?);
    Ok(Some(Mapped {
        source: emitted,
        groups: Rc::new(groups),
        _source_charge: source_charge,
    }))
}

/// A subroutine saves and restores its captures. For closed, nonrecursive
/// bodies the same match can be emitted without any new capture slots.
/// Use the scanner's opener spans so quoting, comments and classes remain
/// intact. Calls that read captures inside the body need a real call frame.
fn emit_body(
    layout: &Layout,
    source: &str,
    a: usize,
    b: usize,
    push: &mut impl FnMut(&str),
) -> Result<(), Diagnostic> {
    let unsupported = || ("unsupported nested subroutine".into(), a);
    let body = &source[a..b];
    if body.contains(r"\g")
        || body.contains(r"\k")
        || body.contains("(?P=")
        || body.contains("(?(")
        || body
            .as_bytes()
            .windows(2)
            .any(|p| p[0] == b'\\' && p[1].is_ascii_digit())
    {
        return Err(unsupported());
    }
    let first = layout.edits.partition_point(|(start, _, _)| *start < a);
    let mut cursor = a;
    for &(start, end, ref edit) in &layout.edits[first..] {
        if start >= b {
            break;
        }
        if end > b || !matches!(edit, Edit::Capture | Edit::Reset) {
            return Err(unsupported());
        }
        push(&source[cursor..start]);
        push("(?:");
        cursor = end;
    }
    push(&source[cursor..b]);
    Ok(())
}

// Measure the expanded source before allocating it. A short call or
// backreference can refer to a large body or many physical captures.
fn emit(layout: &Layout, source: &str, mut write: impl FnMut(&str)) -> Result<(), Diagnostic> {
    let mut from = 0;
    let mut len = 0usize;
    for &(start, end, ref edit) in &layout.edits {
        let mut push = |s: &str| {
            len = len.saturating_add(s.len());
            write(s);
        };
        push(&source[from..start]);
        match edit {
            Edit::Capture => push(&source[start..end]),
            Edit::Reset => push("(?:"),
            Edit::Octal(value) => push(&format!(r"\x{{{value:x}}}")),
            Edit::Call(id) => {
                let Some(&(a, b, flags)) = layout.bodies.get(id) else {
                    return Err((MISSING.to_string(), start));
                };
                super::flags::flags_text(flags, true, &mut push);
                emit_body(layout, source, a, b, &mut push)?;
                push(")");
            }
            Edit::Reference(id) => {
                let slots = layout
                    .groups
                    .slots
                    .get(*id)
                    .ok_or_else(|| (MISSING.to_string(), start))?;
                push("(?:");
                for (j, slot) in slots.iter().enumerate() {
                    if j > 0 {
                        push("|")
                    }
                    push(r"\");
                    push(&slot.to_string());
                }
                push(")");
            }
        }
        if len > 128 * 1024 {
            return Err(("regular expression is too complex".into(), start));
        }
        from = end;
    }
    write(&source[from..]);
    Ok(())
}

/// Return the end of a PCRE numeric or named reference and its target.
/// Braced g references match captured text. Angle or quote delimiters
/// call the named/numbered subpattern instead.
fn reference(rest: &str) -> Option<(usize, &str, bool)> {
    let (offset, close, call) = if rest.starts_with(r"\g{") {
        (3, '}', false)
    } else if rest.starts_with(r"\g<") {
        (3, '>', true)
    } else if rest.starts_with(r"\g'") {
        (3, '\'', true)
    } else if rest.starts_with("(?&") {
        (3, ')', true)
    } else if rest.starts_with("(?P>") {
        (4, ')', true)
    } else if rest.starts_with("(?")
        && rest
            .as_bytes()
            .get(2)
            .is_some_and(|b| b.is_ascii_digit() || *b == b'-')
    {
        (2, ')', true)
    } else {
        let s = rest.strip_prefix(r"\g")?;
        let digits = s.strip_prefix('-').unwrap_or(s);
        let count = digits.bytes().take_while(u8::is_ascii_digit).count();
        let len = s.len() - digits.len() + count;
        return (count != 0).then(|| (len + 2, &s[..len], false));
    };
    let stop = offset + rest[offset..].find(close)?;
    let token = &rest[offset..stop];
    if offset == 2 && token.parse::<isize>().is_err() {
        return None;
    }
    Some((stop + 1, token, call))
}

fn scan(
    source: &str,
    mut layout: Option<&mut Layout>,
    caseless: bool,
    utf8: bool,
) -> Result<(), Diagnostic> {
    if source.len() > 128 * 1024 || !source.contains(['\\', '(']) {
        return Ok(());
    }
    let mut names = BTreeMap::new();
    let mut unresolved = Vec::new();
    let has_reset = source.contains("(?|");
    let mut numbered = BTreeMap::new();
    let mut references = Vec::new();
    let mut stack = Vec::new();
    let mut scope = Scope {
        flags: Flags::new(caseless),
        body: None,
        assertion: false,
        behind: None,
        reset: None,
    };
    let mut count = 0usize;
    let bytes = source.as_bytes();
    let mut at = startup_settings(source).end;
    let mut budget = source.len().saturating_mul(2);
    while at < source.len() {
        let rest = &source[at..];
        if let Some((len, target, call)) = reference(rest) {
            let end = at + len;
            let id = if let Some(relative) = target.strip_prefix('-') {
                if !relative.is_empty() && relative.bytes().all(|b| b == b'0') {
                    let offset = if rest.starts_with("(?") {
                        end - 1
                    } else if rest.starts_with(r"\g-") {
                        end
                    } else {
                        at + 2
                    };
                    return Err(("a relative value of zero is not allowed".into(), offset));
                }
                relative
                    .parse::<usize>()
                    .ok()
                    .and_then(|n| (count + 1).checked_sub(n))
                    .filter(|&n| n > 0)
                    .ok_or_else(|| (MISSING.into(), at + 2))?
            } else if let Ok(n) = target.parse::<usize>() {
                if n == 0 {
                    if !call {
                        return Err((MISSING.into(), end));
                    }
                    return Ok(());
                }
                n
            } else if let Some(&n) = names.get(target) {
                n
            } else {
                references.push((target, at + len - 1 - target.len()));
                at = end;
                continue;
            };
            unresolved.push((id, end - usize::from(rest.starts_with("(?"))));
            if let Some(layout) = &mut layout {
                layout.edits.push((
                    at,
                    end,
                    if call {
                        Edit::Call(id)
                    } else {
                        Edit::Reference(id)
                    },
                ));
            }
            at = end;
            continue;
        }
        match bytes[at] {
            b'#' if scope.flags.extended() => at += rest.find('\n').unwrap_or(rest.len()),
            b'[' => at = scan_class(bytes, at)?,
            b'\\' if rest.starts_with(r"\Q") => at = quote_end(source, at + 2).1,
            b'\\' if at + 1 < source.len() => {
                let escaped = bytes[at + 1];
                if layout.is_none()
                    && let Some(err) = super::codepoint_error(bytes, at, utf8)
                {
                    return Err(err);
                }
                if let Some(error) = super::escape_error(escaped, at + 2) {
                    return Err(error);
                }
                if escaped == b'x'
                    && !bytes
                        .get(at + 2)
                        .is_some_and(|b| *b == b'{' || b.is_ascii_hexdigit())
                {
                    return Err((
                        r"digits missing after \x or in \x{} or \o{} or \N{U+}".into(),
                        at + 2,
                    ));
                }
                if escaped.is_ascii_digit() {
                    let n = rest[1..].bytes().take_while(u8::is_ascii_digit).count();
                    let id = rest[1..1 + n].parse::<usize>().unwrap_or(usize::MAX);
                    if escaped == b'0' || (n >= 2 && id > count && escaped <= b'7') {
                        let digits = rest[1..]
                            .bytes()
                            .take(3)
                            .take_while(|b| *b <= b'7' && b.is_ascii_digit())
                            .count();
                        let end = at + 1 + digits;
                        if let Some(layout) = &mut layout {
                            let value = u32::from_str_radix(&source[at + 1..end], 8)
                                .map_err(|_| (MISSING.into(), end))?;
                            layout.edits.push((at, end, Edit::Octal(value)));
                        }
                        at = end;
                    } else {
                        let end = at + 1 + n;
                        if let Some(layout) = &mut layout
                            && has_reset
                        {
                            layout.edits.push((at, end, Edit::Reference(id)));
                        }
                        at = end;
                    }
                    continue;
                }
                if escaped == b'K' && scope.assertion {
                    return Err((r"\K is not allowed in lookarounds (but see PCRE2_EXTRA_ALLOW_LOOKAROUND_BSK)".into(),source.len()));
                }
                if utf8
                    && escaped == b'C'
                    && let Some(open) = scope.behind
                {
                    return Err((
                        r"\C is not allowed in a lookbehind assertion in UTF-8 mode".into(),
                        open,
                    ));
                }
                if escaped == b'X'
                    && let Some(open) = scope.behind
                {
                    return Err((UNLIMITED.into(), open));
                }
                if escaped == b'k'
                    && let Some(close) = match bytes.get(at + 2) {
                        Some(b'<') => Some(b'>'),
                        Some(b'{') => Some(b'}'),
                        Some(b'\'') => Some(b'\''),
                        _ => None,
                    }
                {
                    let end = name_end(source, at + 3, close)?;
                    references.push((&source[at + 3..end], at + 3));
                    at = end + 1;
                } else {
                    at = scalar_end(source, at + 1);
                }
            }
            b'(' if rest.starts_with("(?#") || rest.starts_with("(*") => {
                at += rest.find(')').map_or(rest.len(), |i| i + 1)
            }
            b'(' => {
                if let Some((next, scoped, flags)) = parse_flags(source, at, scope.flags) {
                    if scoped {
                        stack.push(scope);
                        scope.reset = None;
                        scope.body = None;
                    }
                    scope.flags = flags;
                    at = next;
                    continue;
                }
                if rest.starts_with("(?P=") || rest.starts_with("(?&") {
                    let i = at + if rest.starts_with("(?P=") { 4 } else { 3 };
                    let end = name_end(source, i, b')')?;
                    references.push((&source[i..end], i));
                    at = end + 1;
                    continue;
                }
                stack.push(scope);
                scope.reset = None;
                scope.body = None;
                if rest.starts_with("(?<=") || rest.starts_with("(?<!") {
                    scope.assertion = true;
                    scope.behind = Some(at);
                    at += 4;
                } else if rest.starts_with("(?=") || rest.starts_with("(?!") {
                    scope.assertion = true;
                    scope.behind = None;
                    at += 3;
                } else if rest.starts_with("(?|") {
                    if let Some(layout) = &mut layout {
                        layout.edits.push((at, at + 3, Edit::Reset));
                    }
                    scope.reset = Some((count, count));
                    at += 3;
                } else if rest.starts_with("(?<")
                    || rest.starts_with("(?P<")
                    || rest.starts_with("(?'")
                {
                    let start = at + if rest.starts_with("(?P<") { 4 } else { 3 };
                    let end = name_end(
                        source,
                        start,
                        if rest.starts_with("(?'") { b'\'' } else { b'>' },
                    )?;
                    let name = &source[start..end];
                    count += 1;
                    if let Some(layout) = &mut layout {
                        layout.edits.push((at, end + 1, Edit::Capture));
                        layout.groups.capture(count, Some(name));
                        scope.body = Some((count, end + 1, scope.flags));
                        layout.duplicate |= scope.flags.duplicate_names;
                    }
                    if numbered.insert(count, name).is_some_and(|old| old != name) {
                        return Err((
                            "different names for subpatterns of the same number are not allowed"
                                .into(),
                            end + 1,
                        ));
                    }
                    if names.insert(name, count).is_some_and(|n| n != count)
                        && !scope.flags.duplicate_names
                    {
                        return Err((
                            "two named subpatterns have the same name (PCRE2_DUPNAMES not set)"
                                .into(),
                            end + 1,
                        ));
                    }
                    at = end + 1;
                } else if rest.starts_with("(?") {
                    let mut j = at + 2;
                    while bytes.get(j).is_some_and(|b| b"imsxUJ-^".contains(b)) {
                        j += 1
                    }
                    if bytes
                        .get(j)
                        .is_some_and(|b| b"bcefhjklopqtuvwyzZ".contains(b))
                    {
                        return Err(("unrecognized character after (? or (?-".into(), j + 1));
                    }
                    at += 2;
                } else {
                    count += 1;
                    if let Some(layout) = &mut layout {
                        layout.edits.push((at, at + 1, Edit::Capture));
                        layout.groups.capture(count, None);
                        scope.body = Some((count, at + 1, scope.flags));
                    }
                    at += 1;
                }
            }
            b'|' => {
                if let Some((base, largest)) = &mut scope.reset {
                    *largest = (*largest).max(count);
                    count = *base;
                }
                at += 1;
            }
            b')' => {
                let Some(parent) = stack.pop() else {
                    return Ok(());
                };
                if let Some((_, largest)) = scope.reset {
                    count = count.max(largest)
                }
                if let Some(open) = scope.behind
                    && parent.behind != Some(open)
                    && at >= open + 4
                    && at - open <= budget
                {
                    budget -= at - open;
                    check_behind(&source[open + 4..at], open)?;
                }
                if let Some(layout) = &mut layout
                    && let Some((id, start, flags)) = scope.body
                {
                    layout.bodies.entry(id).or_insert((start, at, flags));
                }
                scope = parent;
                at += 1;
            }
            _ => at = scalar_end(source, at),
        }
    }
    for (id, offset) in unresolved {
        if id > count {
            return Err((MISSING.into(), offset));
        }
    }
    for (name, offset) in references {
        if !names.contains_key(name) {
            return Err((MISSING.into(), offset));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapping_and_diagnostics_observe_the_original_session_budget() {
        let mut heap = Heap::new();
        let base = heap.payload_bytes();
        let pattern = r"(?|(?<v>a)|(?<v>b))\1";
        let invalid = || EvalError::TypeError("invalid pattern");
        heap.limits.memory_cap_bytes = Some(base + 64);
        assert!(reserve_scan(&mut heap, pattern, false).is_err());
        assert!(groups(&mut heap, pattern, false, invalid).is_err());
        assert_eq!(heap.payload_bytes(), base);
        assert!(!heap.limits.memory_cap_tripped);
        heap.limits.memory_cap_bytes = None;
        let mapped = groups(&mut heap, pattern, false, invalid).unwrap().unwrap();
        assert_eq!(mapped.groups.slots[1], [1, 2]);
        let retained = mapped.groups.retained();
        assert_eq!(heap.payload_bytes(), base + retained + mapped.source.len());
        let captures = mapped.groups.clone();
        drop(mapped);
        let owner = std::mem::take(&mut heap);
        assert_eq!(owner.payload_bytes(), base + retained);
        drop(captures);
        assert_eq!(owner.payload_bytes(), base);
        assert_eq!(heap.payload_bytes(), base);
    }

    #[test]
    fn oversized_mapping_or_inlining_rolls_back_before_publication() {
        let mut heap = Heap::new();
        let base = heap.payload_bytes();
        let invalid = || EvalError::TypeError("invalid pattern");
        let many = format!("(?|{})", "()".repeat(32_768));
        assert!(groups(&mut heap, &many, false, invalid).is_err());
        let expanded = format!("({}){}", "a".repeat(8192), "(?1)".repeat(20));
        assert!(groups(&mut heap, &expanded, false, invalid).is_err());
        assert_eq!(heap.payload_bytes(), base);
    }
}
