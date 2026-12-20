use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::{InternedStr, SymbolInterner};
use crate::object::RObject;

use super::context::DeparseCtx;
use super::core::deparse_at_depth;
use super::{KEEPNA, S_COMPAT};

/// GNU's syntactic-name test exactly as make.names' inverse: letters,
/// digits, dot and underscore, never leading with a digit or a digit
/// after an initial dot, and never a reserved word.
pub(super) fn is_syntactic_name(text: &str) -> bool {
    const RESERVED: &[&str] = &[
        "if",
        "else",
        "repeat",
        "while",
        "function",
        "for",
        "in",
        "next",
        "break",
        "TRUE",
        "FALSE",
        "NULL",
        "Inf",
        "NaN",
        "NA",
        "NA_integer_",
        "NA_real_",
        "NA_complex_",
        "NA_character_",
    ];
    if text.is_empty() || RESERVED.contains(&text) {
        return false;
    }
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    // GNU's iswalpha first-character rule exactly as gram.y's isValidName
    // in a multibyte locale: alphabetic covers every Unicode letter, never
    // merely the ASCII ones.
    if !(first.is_alphabetic() || first == '.') {
        return false;
    }
    // The digit veto after an initial dot reads one byte exactly as
    // isdigit(0xff & *p) — ASCII digits only, and never firing at the
    // string end, so a lone dot stays a valid name exactly as GNU.
    if first == '.' && chars.next().is_some_and(|second| second.is_ascii_digit()) {
        return false;
    }
    text.chars()
        .all(|c| c.is_alphanumeric() || c == '.' || c == '_')
}

/// GNU's operator precedence exactly as gram.y arranges — higher binds
/// tighter: assignments lowest, then ~, |, &, the comparisons, additive,
/// multiplicative, the %x% specials, the colon, the unary level, and the
/// power operator. Non-operator expressions never need parentheses.
pub(super) fn percent_infix(op: &str, named: bool) -> bool {
    matches!(op, "%%" | "%/%" | "%*%")
        || (!named && op.len() >= 2 && op.starts_with('%') && op.ends_with('%'))
}

pub(super) fn infix_precedence(op: &str) -> u8 {
    // GNU's gram.y ordering exactly — higher binds tighter: assignments
    // lowest, then the formula operator, the logical operators, comparisons,
    // additive, multiplicative, the %x% specials, the colon, the unary
    // level, and the power operator highest.
    match op {
        "^" => 12,
        ":" => 10,
        "*" | "/" => 8,
        "+" | "-" => 7,
        "<" | ">" | "<=" | ">=" | "==" | "!=" => 6,
        "&" | "&&" => 4,
        "|" | "||" => 3,
        "~" => 2,
        "<-" | "=" | "<<-" | "->" | "->>" | ":=" => 1,
        _ if op.starts_with('%') => 9,
        _ => 7,
    }
}

/// Whether the operator is one of deparse.c's spaced PP_BINARY forms —
/// the only forms whose trailing operator space performs a width check.
/// Assignment operators share some of the same spelling characters but are
/// PP_ASSIGN and never break; `%%`/`%/%` are PP_BINARY2 and carry no
/// surrounding spaces at all. User-style percent operators are PP_BINARY
/// unless they name those two compact primitives.
pub(super) fn spaced_pp_binary_width_breaks(op: &str) -> bool {
    matches!(
        op,
        "+" | "-"
            | "*"
            | "<"
            | ">"
            | "<="
            | ">="
            | "=="
            | "!="
            | "|"
            | "&"
            | "||"
            | "&&"
            | "~"
            | "%*%"
    ) || (op.starts_with('%') && op.ends_with('%') && !matches!(op, "%%" | "%/%"))
}

// deparse.c parenthesizeCaller and names.c PPinfo. Literal heads and
// ordinary calls bind directly, even when they would fail at evaluation.
pub(super) fn parenthesize_caller(heap: &Heap, interner: &SymbolInterner, caller: ValueId) -> bool {
    match heap.object(caller) {
        Some(RObject::Closure { .. }) => true,
        Some(RObject::Language { car, .. }) => {
            let Some(RObject::Symbol { name, .. }) = heap.object(*car) else {
                return true;
            };
            let op = interner.symbol_name(*name);
            (op.starts_with('%') && op.ends_with('%'))
                || matches!(
                    op,
                    "if" | "while"
                        | "for"
                        | "repeat"
                        | "break"
                        | "next"
                        | "return"
                        | "function"
                        | "<-"
                        | "="
                        | "<<-"
                        | "[<-"
                        | "[[<-"
                        | "$<-"
                        | "@<-"
                        | "+"
                        | "-"
                        | "*"
                        | "/"
                        | "^"
                        | "=="
                        | "!="
                        | "<"
                        | "<="
                        | ">"
                        | ">="
                        | "&"
                        | "&&"
                        | "|"
                        | "||"
                        | "!"
                        | ":"
                        | "~"
                        | ".C"
                        | ".Fortran"
                        | ".External"
                        | ".External2"
                        | ".Call"
                        | ".External.graphics"
                        | ".Call.graphics"
                )
        }
        _ => false,
    }
}

pub(super) fn is_control_flow(heap: &Heap, interner: &SymbolInterner, v: ValueId) -> bool {
    matches!(heap.object(v), Some(RObject::Language { car, .. })
        if matches!(heap.object(*car), Some(RObject::Symbol { name, .. })
            if matches!(interner.symbol_name(*name), "if" | "for" | "while" | "repeat")))
}

fn ends_with_control_flow(heap: &Heap, interner: &SymbolInterner, v: ValueId) -> bool {
    if is_control_flow(heap, interner, v) {
        return true;
    }
    let Some(RObject::Language { car, cdr, .. }) = heap.object(v) else {
        return false;
    };
    let Some(RObject::Symbol { name, .. }) = heap.object(*car) else {
        return false;
    };
    let op = interner.symbol_name(*name);
    if matches!(op, "(" | "{" | "[" | "[[" | "function") {
        return false;
    }
    let mut last = None;
    let mut cursor = *cdr;
    let mut count = 0usize;
    while let Some(RObject::Pairlist {
        car: item,
        cdr: next,
        ..
    }) = heap.object(cursor)
    {
        last = Some(*item);
        count += 1;
        if *next == ValueId::NIL || count > 4 {
            break;
        }
        cursor = *next;
    }
    match last {
        Some(rhs) if count <= 2 => ends_with_control_flow(heap, interner, rhs),
        _ => false,
    }
}

pub(super) fn is_infix_dollar(heap: &Heap, interner: &SymbolInterner, items: &[ValueId]) -> bool {
    if items.len() != 2 || ends_with_control_flow(heap, interner, items[0]) {
        return false;
    }
    match heap.object(items[1]) {
        Some(RObject::Symbol { name, .. }) => !interner.symbol_name(*name).is_empty(),
        Some(RObject::String(vals)) => vals.len() == 1 && interner.string_bytes(vals[0]) != b"\0NA",
        _ => false,
    }
}

/// The outermost operator precedence of an expression — None for atoms
/// and calls, which bind tightest and never parenthesize.
fn expression_precedence(
    heap: &Heap,
    interner: &SymbolInterner,
    v: crate::id::ValueId,
) -> Option<(u8, bool)> {
    // A complex scalar prints as a sum (a+bi), so GNU deparse.c
    // gives it additive precedence even when the real part is zero.
    if matches!(heap.object(v), Some(RObject::Complex(vals)) if vals.len() == 1) {
        return Some((infix_precedence("+"), false));
    }
    if let Some(RObject::Language { car, cdr, .. }) = heap.object(v)
        && let Some(RObject::Symbol { name, .. }) = heap.object(*car)
    {
        let op = interner.symbol_name(*name).to_string();
        // count operands
        let mut n = 0usize;
        let mut named = false;
        let mut items = [ValueId::NIL; 2];
        let mut cursor = *cdr;
        while let Some(RObject::Pairlist {
            car: item,
            cdr: next,
            tag,
        }) = heap.object(cursor)
        {
            named |= *tag != ValueId::NIL;
            if n < 2 {
                items[n] = *item;
            }
            n += 1;
            if *next == crate::id::ValueId::NIL {
                break;
            }
            cursor = *next;
            if n > 4 {
                break;
            }
        }
        return match op.as_str() {
            "$" if n == 2 && is_infix_dollar(heap, interner, &items) => Some((14, false)),
            "@" if n == 2 => Some((14, false)),
            "[" | "[[" if n >= 1 => Some((14, false)),
            "^" if n == 2 => Some((12, false)),
            "-" | "+" if n == 1 => Some((11, true)),
            ":" if n == 2 => Some((10, false)),
            _ if n == 2 && percent_infix(&op, named) => Some((9, false)),
            "*" | "/" if n == 2 => Some((8, false)),
            "+" | "-" if n == 2 => Some((7, false)),
            "<" | ">" | "<=" | ">=" | "==" | "!=" if n == 2 => Some((6, false)),
            "!" if n == 1 => Some((5, true)),
            "&" | "&&" if n == 2 => Some((4, false)),
            "|" | "||" if n == 2 => Some((3, false)),
            "~" if n == 1 => Some((2, true)),
            "~" if n == 2 => Some((2, false)),
            "<-" | "=" | "<<-" | ":=" if n == 2 => Some((1, false)),
            _ => None,
        };
    }
    None
}

/// Deparse an operand with GNU's precedence parenthesization: the child
/// wraps in parentheses when its outermost operator binds too weakly for
/// the position — strictly weaker everywhere, equal-or-weaker on the
/// right of left-associative operators and the left of ^, with the
/// exponent's unary minus exempt exactly as x^-0.5 arranges.
pub(super) fn deparse_operand(
    ctx: DeparseCtx<'_>,
    heap: &Heap,
    interner: &SymbolInterner,
    v: crate::id::ValueId,
    parent_prec: u8,
    equal_needs_parens: bool,
    depth: u32,
) -> String {
    deparse_operand_mode(
        ctx,
        heap,
        interner,
        v,
        parent_prec,
        equal_needs_parens,
        false,
        false,
        depth,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn deparse_operand_mode(
    ctx: DeparseCtx<'_>,
    heap: &Heap,
    interner: &SymbolInterner,
    v: crate::id::ValueId,
    parent_prec: u8,
    equal_needs_parens: bool,
    parent_is_unary: bool,
    parent_is_binary_rhs: bool,
    depth: u32,
) -> String {
    // An if/loop body absorbs any infix operator following it. This
    // includes the rightmost child of an ungrouped left operand.
    let control = ctx.right_op_prec.is_some() && is_control_flow(heap, interner, v);
    let needs = control
        || expression_precedence(heap, interner, v).is_some_and(|(prec, is_unary)| {
            if is_unary && parent_is_unary {
                ctx.right_op_prec.is_some_and(|rp| prec < rp)
            } else if is_unary && parent_is_binary_rhs && parent_prec == 12 && prec == 11 {
                ctx.right_op_prec.is_some_and(|rp| prec < rp)
            } else if is_unary && parent_is_binary_rhs && matches!(prec, 2 | 5) {
                ctx.right_op_prec.is_some_and(|rp| prec < rp)
            } else {
                prec < parent_prec || (equal_needs_parens && prec == parent_prec)
            }
        });
    let child = DeparseCtx {
        right_op_prec: if needs { None } else { ctx.right_op_prec },
        ..ctx
    };
    let inner = deparse_at_depth(child, heap, interner, v, depth + 1);
    if needs { format!("({inner})") } else { inner }
}

// Count and emit through the same writer. Native conversion visits either
// the borrowed input or a single translated unit, so admission never needs
// a second string proportional to the input (or to its escaped form).
#[derive(Default)]
struct LiteralSize(usize);

impl std::fmt::Write for LiteralSize {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.0 = self.0.saturating_add(text.len());
        Ok(())
    }
}

pub(super) fn literal_length(heap: &Heap, interner: &SymbolInterner, id: InternedStr) -> usize {
    let mut size = LiteralSize::default();
    super::super::value::write_character_literal(&mut size, interner, id, heap.io.native_encoding);
    size.0
}

pub(super) fn character_literal(heap: &Heap, interner: &SymbolInterner, id: InternedStr) -> String {
    let mut result = String::with_capacity(literal_length(heap, interner, id));
    super::super::value::write_character_literal(
        &mut result,
        interner,
        id,
        heap.io.native_encoding,
    );
    result
}

// Count the escaped byte length before allocating, then write directly
// into the final buffer. Chaining replacements holds two large strings
// at once, even when every character can pass straight through.
fn escaped_length(text: &str) -> usize {
    text.len()
        .saturating_add(text.matches(['\\', '"', '\n', '\t', '\r']).count())
}

fn push_escaped(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\x0b' => out.push_str("\\v"),
            '\x0c' => out.push_str("\\f"),
            other => out.push(other),
        }
    }
}

pub(super) fn deparse_quoted_string(text: &str) -> String {
    let mut out = String::with_capacity(escaped_length(text).saturating_add(2));
    out.push('"');
    push_escaped(&mut out, text);
    out.push('"');
    out
}

pub(super) fn deparse_escape_string(text: &str) -> String {
    let mut out = String::with_capacity(escaped_length(text));
    push_escaped(&mut out, text);
    out
}

pub(super) fn scalar_missing_string(control: u32) -> &'static str {
    if control & KEEPNA == 0 {
        "NA"
    } else if control & S_COMPAT != 0 {
        "as.character(NA)"
    } else {
        "NA_character_"
    }
}

pub fn deparse_name(text: &str) -> String {
    if is_syntactic_name(text) {
        text.to_string()
    } else {
        // quotify() routes invalid names through EncodeString with the
        // backtick as its quote character: backslashes always double, and
        // an embedded backtick escapes so the printed name reparses.
        format!("`{}`", deparse_escape_string(text).replace('`', "\\`"))
    }
}
