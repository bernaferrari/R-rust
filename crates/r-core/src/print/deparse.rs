//! Source reconstruction for language objects and attributed values — GNU's
//! deparse lattice.

use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::RObject;

use super::number::format_real_scalar_d;

/// GNU's deparse digit lattice exactly as deparse.c: R_print.digits pins
/// to DBL_DIG — 15 significant digits — for the whole deparse walk, each
/// real element formatting through the per-element formatReal/EncodeReal0
/// arrangement at that precision. The shared scalar machinery carries the
/// correctly-rounded digit generation subnormal magnitudes require.
fn deparse_real(v: f64) -> String {
    format_real_scalar_d(v, 15)
}

/// Deparse a language object into R source text exactly as GNU's
/// print.language — infix operators render infix, calls parenthesize
/// comma-space-separated arguments, missing arguments print empty, and
/// atomic literals carry their literal form.
/// GNU's syntactic-name test exactly as make.names' inverse: letters,
/// digits, dot and underscore, never leading with a digit or a digit
/// after an initial dot, and never a reserved word.
fn is_syntactic_name(text: &str) -> bool {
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
    let first = chars.next().unwrap();
    // GNU's iswalpha first-character lattice exactly as gram.y's isValidName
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
fn infix_precedence(op: &str) -> u8 {
    // GNU's gram.y ordering exactly — higher binds tighter: assignments
    // lowest, then the formula operator, the logical lattice, comparisons,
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

/// The outermost operator precedence of an expression — None for atoms
/// and calls, which bind tightest and never parenthesize.
fn expression_precedence(
    heap: &Heap,
    interner: &SymbolInterner,
    v: crate::id::ValueId,
) -> Option<(u8, bool)> {
    if let Some(RObject::Language { car, cdr, .. }) = heap.object(v)
        && let Some(RObject::Symbol { name, .. }) = heap.object(*car)
    {
        let op = interner.symbol_name(*name).to_string();
        // count operands
        let mut n = 0usize;
        let mut cursor = *cdr;
        while let Some(RObject::Pairlist { cdr: next, .. }) = heap.object(cursor) {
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
            "^" if n == 2 => Some((12, true)),
            "-" | "+" if n == 1 => Some((11, false)),
            ":" if n == 2 => Some((10, false)),
            _ if n == 2 && op.starts_with('%') => Some((9, false)),
            "*" | "/" if n == 2 => Some((8, false)),
            "+" | "-" if n == 2 => Some((7, false)),
            "<" | ">" | "<=" | ">=" | "==" | "!=" if n == 2 => Some((6, false)),
            "&" | "&&" if n == 2 => Some((4, false)),
            "|" | "||" if n == 2 => Some((3, false)),
            "~" if n == 2 => Some((2, false)),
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
fn deparse_operand(
    heap: &Heap,
    interner: &SymbolInterner,
    v: crate::id::ValueId,
    parent_prec: u8,
    is_left_of_power: bool,
    equal_needs_parens: bool,
    depth: u32,
) -> String {
    let inner = deparse_at_depth(heap, interner, v, depth + 1);
    match expression_precedence(heap, interner, v) {
        Some((child_prec, _)) => {
            // The exponent's unary minus never parenthesizes exactly as
            // GNU's grammar arranges — x^-0.5 parses unambiguously.
            if parent_prec == 12 && child_prec == 11 {
                return inner;
            }
            let needs = if is_left_of_power || equal_needs_parens {
                child_prec <= parent_prec
            } else {
                child_prec < parent_prec
            };
            if needs { format!("({})", inner) } else { inner }
        }
        None => inner,
    }
}

/// Deparse a name exactly as GNU: syntactic names render bare,
/// non-syntactic names backtick-quote.
/// GNU's deparse string escaping exactly — embedded quotes, backslashes
/// and control characters render as their escape sequences exactly as
/// deparse.c arranges.
fn deparse_escape_string(text: &str) -> String {
    text.replace('\u{5c}', "\u{5c}\u{5c}")
        .replace('\u{22}', "\u{5c}\u{22}")
        .replace('\u{a}', "\u{5c}n")
        .replace('\u{9}', "\u{5c}t")
        .replace('\u{d}', "\u{5c}r")
}

/// GNU's keepNA string lattice: the missing-string sentinel never deparses
/// as its interior NUL-prefixed bytes. A scalar answers the typed constant
/// NA_character_, while an element inside a c() construction answers the
/// missing-value literal NA exactly as deparse.c arranges.
fn deparse_string_literal(text: &str, scalar: bool) -> String {
    if text == "\0NA" {
        if scalar {
            "NA_character_".to_string()
        } else {
            "NA".to_string()
        }
    } else {
        format!("\"{}\"", deparse_escape_string(text))
    }
}

pub fn deparse_name(text: &str) -> String {
    if is_syntactic_name(text) {
        text.to_string()
    } else {
        format!("`{}`", text)
    }
}

/// GNU's width.cutoff line breaking exactly as deparse.c arranges:
/// tokens accumulate until the line passes the cutoff — default 60
/// exactly as deparse's width.cutoff — then the next comma boundary
/// emits its space and breaks. Continuation lines carry no indent.
fn deparse_wrap_cutoff(flat: &str, cutoff: usize) -> String {
    if flat.len() <= cutoff {
        return flat.to_string();
    }
    let mut out = String::with_capacity(flat.len() + 8);
    let mut width = 0usize;
    let mut in_string = false;
    let chars: Vec<char> = flat.chars().collect();
    let mut i = 0usize;
    // GNU's indentation discipline exactly as deparse.c arranges: a
    // break inside a call's argument list — linebreak() in args2buff —
    // indents the continuation one level of four spaces, while a break
    // inside a vector's c() construction — writeline() in vec2buff —
    // carries no indentation of its own. The paren stack tracks the
    // innermost enclosing construction to tell the two commas apart.
    // GNU's construction lattice exactly — the opener's identifier
    // riding the paren stack: c( vectors break without indentation,
    // structure( attribute commas never breaking exactly as deparse.c's
    // attribute loop arranges.
    let mut paren_stack: Vec<String> = Vec::new();
    while i < chars.len() {
        let c = chars[i];
        if c == '"' {
            in_string = !in_string;
        }
        if !in_string && c == '(' {
            let before: String = out
                .chars()
                .rev()
                .take_while(|ch| ch.is_alphanumeric() || *ch == '.' || *ch == '_')
                .collect();
            let before: String = before.chars().rev().collect();
            paren_stack.push(before);
        } else if !in_string && c == ')' {
            paren_stack.pop();
        }
        out.push(c);
        width += 1;
        if !in_string && c == ',' && width >= cutoff {
            let innermost = paren_stack.last().cloned().unwrap_or_default();
            if innermost == "structure" {
                i += 1;
                continue;
            }
            // The comma's trailing space writes before the break exactly
            // as GNU — the golden lines end in that space.
            if i + 1 < chars.len() && chars[i + 1] == ' ' {
                out.push(' ');
                i += 1;
            }
            out.push('\n');
            if innermost == "c" {
                width = 0;
            } else {
                out.push_str("    ");
                width = 4;
            }
        }
        i += 1;
    }
    out
}

/// GNU's deparse discipline for attributed objects: names alone inline
/// into the c() construction as `name = value` entries; any further
/// attribute wraps the data rendering in structure() with every
/// attribute deparsed in chain order exactly as deparse.c arranges.
pub fn deparse(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> String {
    deparse_at_depth(heap, interner, value, 0)
}

/// Deparse with the user-facing `backtick` control applied to a bare
/// top-level symbol. Nested non-syntactic names keep their independent
/// quoting lattice exactly as GNU — x$`a b` remains quoted even when the
/// bare-symbol control is FALSE.
pub fn deparse_with_backtick(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    backtick: bool,
) -> String {
    deparse_with_width(heap, interner, value, backtick, 60)
}

pub fn deparse_with_width(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    backtick: bool,
    cutoff: usize,
) -> String {
    if !backtick && let Some(RObject::Symbol { name, .. }) = heap.object(value) {
        return interner.symbol_name(*name).to_string();
    }
    deparse_wrap_cutoff(&deparse_attributed(heap, interner, value, 0), cutoff)
}

/// The consumption one deparse level can add below the deepest guard
/// check — the chain from deparse_at_depth through the attributed and
/// operand walkers down to the next entry. Deparse recurses natively per
/// nesting level exactly as the evaluator does per evaluation level, so
/// machine-generated deep input — a thousand-level arithmetic chain
/// surfacing in an error's call context — must degrade rather than
/// overflow the host thread: the error composition the depth-2000
/// flatarith crash took deparsed the offending call outside every eval
/// budget. GNU never faces the shape because its own error rendering
/// reads the same measured C stack; here the funnel measures the
/// thread's real remainder and truncates exactly as the parser's
/// measured guard treats machine-generated deep input. Depths this
/// shallow never fire for realistic input — the reserve prices dozens of
/// levels below the last passing checkpoint — so the corpus lattice is
/// untouched. Debug frames in the walker chain measure several KiB per
/// nesting level; release frames slim to a fraction.
#[cfg(debug_assertions)]
const DEPARSE_STACK_RESERVE: usize = 192 * 1024;
#[cfg(not(debug_assertions))]
const DEPARSE_STACK_RESERVE: usize = 24 * 1024;

fn deparse_at_depth(heap: &Heap, interner: &SymbolInterner, value: ValueId, depth: u32) -> String {
    // The measured-stack guard exactly as eval's CStackThreshold
    // arrangement: when the thread's remainder can no longer price one
    // more level's worst segment, the deep tail degrades to an ellipsis
    // rather than crashing the host. Width-cut renderings — the error
    // composition's cutoff-sixty call — discard the truncated tail either
    // way, and deep-enough input to fire here is machine-generated
    // exactly as the parser's guard arranges.
    if depth > 0 && stacker::remaining_stack().is_some_and(|r| r < DEPARSE_STACK_RESERVE) {
        return "...".to_string();
    }
    let flat = deparse_attributed(heap, interner, value, depth);
    if depth == 0 {
        deparse_wrap_cutoff(&flat, 60)
    } else {
        flat
    }
}

fn deparse_base_ignoring_names(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    depth: u32,
) -> String {
    if let Some(RObject::List(items)) = heap.object(value) {
        let items = items.clone();
        let parts: Vec<String> = items
            .iter()
            .map(|item| deparse_at_depth(heap, interner, *item, depth + 1))
            .collect();
        return format!("list({})", parts.join(", "));
    }
    deparse_base(heap, interner, value, depth)
}

fn deparse_attributed(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    depth: u32,
) -> String {
    let attrib = heap
        .get(value)
        .map(|slot| slot.attrib)
        .unwrap_or(crate::id::ValueId::NIL);
    // Collect the chain in insertion order — (name, value) pairs.
    let mut entries: Vec<(String, crate::id::ValueId)> = Vec::new();
    let mut cursor = attrib;
    for _ in 0..1000 {
        if cursor == crate::id::ValueId::NIL {
            break;
        }
        match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => {
                if let Some(RObject::Symbol { name, .. }) = heap.object(*tag) {
                    entries.push((interner.symbol_name(*name).to_string(), *car));
                }
                cursor = *cdr;
            }
            _ => break,
        }
    }
    let atomic = matches!(
        heap.object(value),
        Some(RObject::Real(_))
            | Some(RObject::Integer(_))
            | Some(RObject::Logical(_))
            | Some(RObject::String(_))
            | Some(RObject::Complex(_))
            | Some(RObject::Raw(_))
            | Some(RObject::List(_))
    );
    // S4 objects own their rendering entirely — the new() construction
    // already accounts for class and slots, so the generic attribute
    // wrap never applies exactly as GNU's object-aware deparse arranges.
    if !atomic || entries.is_empty() || s4_class_of(heap, interner, value).is_some() {
        return deparse_base(heap, interner, value, depth);
    }
    let inline_named = |names: Vec<String>| -> Option<String> {
        let elems = if let Some(RObject::List(items)) = heap.object(value) {
            items
                .iter()
                .map(|item| deparse_at_depth(heap, interner, *item, depth + 1))
                .collect()
        } else {
            deparse_elements(heap, interner, value)
        };
        if elems.is_empty() || elems.len() != names.len() || names.iter().any(|n| n == "\0NA") {
            return None;
        }
        let parts: Vec<String> = elems
            .iter()
            .zip(names.iter())
            .map(|(v, n)| {
                if n == "NA" || n.is_empty() {
                    v.clone()
                } else if n
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '.' || c == '_')
                    && !n
                        .chars()
                        .next()
                        .map(|c| c.is_ascii_digit())
                        .unwrap_or(false)
                {
                    format!("{n} = {v}")
                } else {
                    format!("`{n}` = {v}")
                }
            })
            .collect();
        let ctor = if matches!(heap.object(value), Some(RObject::List(_))) {
            "list"
        } else {
            "c"
        };
        Some(format!("{}({})", ctor, parts.join(", ")))
    };
    // Names-only chains inline into their c()/list() construction exactly
    // as GNU when every name is representable there. A missing name cannot
    // label an element, so that lattice falls through to structure() with
    // the names attribute deparsed as data rather than inventing a NUL-
    // byte backtick label.
    let only_names = entries.iter().all(|(n, _)| n == "names");
    if only_names {
        let names: Vec<String> = match heap.object(entries[0].1) {
            Some(RObject::String(vals)) => vals
                .iter()
                .map(|v| interner.string_text(*v).to_string())
                .collect(),
            _ => Vec::new(),
        };
        if let Some(inline) = inline_named(names) {
            return inline;
        }
    }
    // GNU's absorption lattice exactly — representable names never print
    // among the trailing structure arguments, the base rendering carrying
    // them inline exactly as c()/list() arrange. Unrepresentable (missing)
    // names stay a trailing attribute instead.
    let mut names_absorbed = false;
    let base = if let Some((_, names_id)) = entries.iter().find(|(n, _)| n == "names") {
        let names: Vec<String> = match heap.object(*names_id) {
            Some(RObject::String(vals)) => vals
                .iter()
                .map(|v| interner.string_text(*v).to_string())
                .collect(),
            _ => Vec::new(),
        };
        if let Some(inline) = inline_named(names) {
            names_absorbed = true;
            inline
        } else {
            deparse_base_ignoring_names(heap, interner, value, depth)
        }
    } else {
        deparse_base(heap, interner, value, depth)
    };
    let mut parts: Vec<String> = vec![base];
    for (name, attr_value) in &entries {
        if name == "names" && names_absorbed {
            continue;
        }
        let rendered = deparse_at_depth(heap, interner, *attr_value, depth + 1);
        parts.push(format!("{name} = {rendered}"));
    }
    format!("structure({})", parts.join(", "))
}

/// Element-wise deparse of an atomic vector for the named-inline
/// construction — scalar renderings exactly as GNU's c() entries.
fn deparse_elements(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Vec<String> {
    match heap.object(value) {
        Some(RObject::Real(vals)) => vals.iter().map(|v| deparse_real(*v)).collect(),
        Some(RObject::Integer(vals)) => vals
            .iter()
            .map(|&v| {
                if v == crate::object::NA_INTEGER {
                    "NA_integer_".to_string()
                } else {
                    format!("{v}L")
                }
            })
            .collect(),
        Some(RObject::Logical(vals)) => vals
            .iter()
            .map(|&v| {
                if v == crate::object::NA_INTEGER {
                    "NA".to_string()
                } else if v != 0 {
                    "TRUE".to_string()
                } else {
                    "FALSE".to_string()
                }
            })
            .collect(),
        Some(RObject::String(vals)) => vals
            .iter()
            .map(|v| deparse_string_literal(interner.string_text(*v), false))
            .collect(),
        _ => Vec::new(),
    }
}

fn deparse_base(heap: &Heap, interner: &SymbolInterner, value: ValueId, depth: u32) -> String {
    // Promises deparse as their source expression exactly as GNU's call
    // lattice arranges — method dispatch forwarding carries the forced
    // promise in the visible call, and the original symbol answers the
    // attribution rendering `print.zz(x)` exactly as the oracle deparses.
    if let Some(RObject::Promise { expr, .. }) = heap.object(value) {
        let expr = *expr;
        return deparse_at_depth(heap, interner, expr, depth + 1);
    }

    // S4 objects deparse as their constructing new() call exactly as GNU —
    // class name first, slots in definition order with deparsed values.
    if let Some(class_text) = s4_class_of(heap, interner, value)
        && let Some(RObject::List(items)) = heap.object(value)
    {
        let items = items.clone();
        let slot_names: Vec<String> = crate::attrib::attrib_names(heap, interner, value);
        let mut parts: Vec<String> = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let name = slot_names.get(index).cloned().unwrap_or_default();
            let value_text = deparse_at_depth(heap, interner, *item, depth + 1);
            if name.is_empty() {
                parts.push(value_text);
            } else {
                parts.push(format!("{} = {}", name, value_text));
            }
        }
        // GNU's .Data discipline exactly: a class containing list
        // carries its payload as the object's own elements, rendered
        // back through the .Data pseudo-slot as a list() call.
        let contains_list = {
            let mut current = Some(class_text.clone());
            let mut found = false;
            while let Some(name) = current {
                if name == "list" {
                    found = true;
                    break;
                }
                current = match heap.eval.s4_classes.get(&name) {
                    Some((_, parent, _validity)) => parent.clone(),
                    None => None,
                };
            }
            found
        };
        if contains_list && !items.is_empty() && slot_names.iter().all(|n| n.is_empty()) {
            let element_text: Vec<String> = items
                .iter()
                .map(|item| deparse_at_depth(heap, interner, *item, depth + 1))
                .collect();
            parts = vec![format!(".Data = list({})", element_text.join(", "))];
        }
        return format!(
            "new(\"{}\"{}{})",
            class_text,
            if parts.is_empty() { "" } else { ", " },
            parts.join(", ")
        );
    }
    match heap.object(value) {
        // Non-syntactic names quote through backticks exactly as GNU's
        // deparse validity discipline.
        Some(RObject::Symbol { name, .. }) => deparse_name(interner.symbol_name(*name)),
        // Expression vectors deparse inside the expression() wrapper with
        // each element comma-separated exactly as GNU's print shape.
        Some(RObject::Expression(items)) => {
            if items.is_empty() {
                return "expression()".to_string();
            }
            let parts: Vec<String> = items
                .iter()
                .map(|item| deparse_at_depth(heap, interner, *item, depth + 1))
                .collect();
            format!("expression({})", parts.join(", "))
        }
        Some(RObject::Language { car, cdr, .. }) => {
            let op_text = match heap.object(*car) {
                Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
                _ => return deparse_at_depth(heap, interner, *car, depth + 1),
            };
            // Collect the argument expressions in order.
            let mut items: Vec<ValueId> = Vec::new();
            let mut item_tags: Vec<Option<String>> = Vec::new();
            let mut cursor = *cdr;
            for _ in 0..100_000 {
                if cursor == ValueId::NIL {
                    break;
                }
                match heap.object(cursor) {
                    Some(RObject::Pairlist { car, cdr, tag, .. }) => {
                        items.push(*car);
                        let tag_text = match heap.object(*tag) {
                            Some(RObject::Symbol { name, .. }) => {
                                let text = interner.symbol_name(*name).to_string();
                                if text.is_empty() { None } else { Some(text) }
                            }
                            _ => None,
                        };
                        item_tags.push(tag_text);
                        cursor = *cdr;
                    }
                    _ => break,
                }
            }
            // GNU's control-flow forms exactly as deparse.c's PP sheets:
            // if renders with its parenthesized predicate and the else
            // arm inline; braces join their statements with semicolons;
            // the loop forms carry their headers verbatim.
            if op_text == "if" && (items.len() == 2 || items.len() == 3) {
                let cond = deparse_at_depth(heap, interner, items[0], depth + 1);
                let yes = deparse_at_depth(heap, interner, items[1], depth + 1);
                if items.len() == 3 {
                    let no = deparse_at_depth(heap, interner, items[2], depth + 1);
                    return format!("if ({}) {} else {}", cond, yes, no);
                }
                return format!("if ({}) {}", cond, yes);
            }
            if op_text == "{" {
                if items.is_empty() {
                    return "{ }".to_string();
                }
                let parts: Vec<String> = items
                    .iter()
                    .map(|item| deparse_at_depth(heap, interner, *item, depth + 1))
                    .collect();
                return format!("{{  {} }}", parts.join("; "));
            }
            if op_text == "while" && items.len() == 2 {
                return format!(
                    "while ({}) {}",
                    deparse_at_depth(heap, interner, items[0], depth + 1),
                    deparse_at_depth(heap, interner, items[1], depth + 1)
                );
            }
            if op_text == "for" && items.len() == 3 {
                return format!(
                    "for ({} in {}) {}",
                    deparse_at_depth(heap, interner, items[0], depth + 1),
                    deparse_at_depth(heap, interner, items[1], depth + 1),
                    deparse_at_depth(heap, interner, items[2], depth + 1)
                );
            }
            if op_text == "repeat" && items.len() == 1 {
                return format!(
                    "repeat {}",
                    deparse_at_depth(heap, interner, items[0], depth + 1)
                );
            }
            if op_text == "function" && items.len() == 2 {
                return format!(
                    "function ({}) {}",
                    deparse_at_depth(heap, interner, items[0], depth + 1),
                    deparse_at_depth(heap, interner, items[1], depth + 1)
                );
            }
            if op_text == "(" && items.len() == 1 {
                return format!(
                    "({})",
                    deparse_at_depth(heap, interner, items[0], depth + 1)
                );
            }
            // GNU's subset forms exactly as deparse.c arranges — the
            // bracket renders suffix with comma-separated indices,
            // missing arguments rendering empty exactly as m[, 1].
            // GNU's missing-argument rendering exactly — the empty
            // subscript position printing as nothing exactly as the
            // arrangement arranges.
            let missing_or_empty = |heap: &Heap,
                                    interner: &SymbolInterner,
                                    item: crate::id::ValueId|
             -> String {
                if item == ValueId::NIL || matches!(heap.object(item), Some(RObject::Nil) | None) {
                    return String::new();
                }
                if let Some(RObject::Symbol { name, .. }) = heap.object(item) {
                    let text = interner.symbol_name(*name).to_string();
                    if text.is_empty() {
                        return String::new();
                    }
                }
                deparse_at_depth(heap, interner, item, depth + 1)
            };
            if op_text == "[" && !items.is_empty() {
                let target = deparse_at_depth(heap, interner, items[0], depth + 1);
                let indices: Vec<String> = items[1..]
                    .iter()
                    .enumerate()
                    .map(|(offset, item)| {
                        let text = missing_or_empty(heap, interner, *item);
                        match item_tags.get(offset + 1).cloned().flatten() {
                            Some(tag) => format!("{} = {}", deparse_name(&tag), text),
                            None => text,
                        }
                    })
                    .collect();
                return format!("{}[{}]", target, indices.join(", "));
            }
            if op_text == "[[" && !items.is_empty() {
                let target = deparse_at_depth(heap, interner, items[0], depth + 1);
                let indices: Vec<String> = items[1..]
                    .iter()
                    .enumerate()
                    .map(|(offset, item)| {
                        let text = missing_or_empty(heap, interner, *item);
                        match item_tags.get(offset + 1).cloned().flatten() {
                            Some(tag) => format!("{} = {}", deparse_name(&tag), text),
                            None => text,
                        }
                    })
                    .collect();
                return format!("{}[[{}]]", target, indices.join(", "));
            }
            if op_text == "$" && items.len() == 2 {
                let target = deparse_at_depth(heap, interner, items[0], depth + 1);
                let member = match heap.object(items[1]) {
                    Some(RObject::String(vals)) if !vals.is_empty() => {
                        let text = interner.string_text(vals[0]).to_string();
                        if is_syntactic_name(&text) {
                            text
                        } else {
                            format!("`{}`", text)
                        }
                    }
                    _ => deparse_at_depth(heap, interner, items[1], depth + 1),
                };
                return format!("{}${}", target, member);
            }
            // GNU's @ operator form exactly — the slot name rendering bare
            // exactly as the syntactic arrangement arranges.
            if op_text == "@" && items.len() == 2 {
                let target = deparse_at_depth(heap, interner, items[0], depth + 1);
                let member = match heap.object(items[1]) {
                    Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
                    Some(RObject::String(vals)) if !vals.is_empty() => {
                        interner.string_text(vals[0]).to_string()
                    }
                    _ => deparse_at_depth(heap, interner, items[1], depth + 1),
                };
                return format!("{}@{}", target, member);
            }
            const INFIX: &[&str] = &[
                "+", "-", "*", "/", "^", "%%", "<", ">", "<=", ">=", "==", "!=", "|", "&", "~",
                "=", "<-", ":=", "%in%", "|>", "||", "&&",
            ];
            // `:` renders infix without spaces exactly as GNU — 1:3 —
            // while the arithmetic and comparison operators pad.
            if op_text == ":" && items.len() == 2 {
                let left = deparse_at_depth(heap, interner, items[0], depth + 1);
                let right = deparse_at_depth(heap, interner, items[1], depth + 1);
                return format!("{}:{}", left, right);
            }
            if INFIX.contains(&op_text.as_str()) && items.len() == 2 {
                // GNU's spacing discipline exactly as deparse.c arranges:
                // the multiplicative-family operators split — * pads
                // while / and ^ hug — and the additive and comparison
                // operators pad.
                let spaced = !matches!(op_text.as_str(), "/" | "^");
                let prec = infix_precedence(&op_text);
                // Precedence parenthesization exactly as GNU arranges:
                // the left operand parenthesizes when its binding is
                // weaker than the operator's; the right operand
                // parenthesizes when its binding is weaker or equal for
                // the left-associative family, weaker alone for ^.
                let left =
                    deparse_operand(heap, interner, items[0], prec, op_text == "^", false, depth);
                let right =
                    deparse_operand(heap, interner, items[1], prec, false, op_text != "^", depth);
                if spaced {
                    return format!("{} {} {}", left, op_text, right);
                } else {
                    return format!("{}{}{}", left, op_text, right);
                }
            }
            // GNU's function form exactly as deparse.c arranges — the
            // formals pairlist rendering its tagged defaults exactly as
            // the argument arrangement arranges.
            if op_text == "function" && items.len() >= 2 {
                let mut formal_parts: Vec<String> = Vec::new();
                let mut cursor = items[0];
                for _ in 0..1000 {
                    if cursor == crate::id::ValueId::NIL {
                        break;
                    }
                    match heap.object(cursor) {
                        Some(RObject::Pairlist { car, cdr, tag }) => {
                            let name = match heap.object(*tag) {
                                Some(RObject::Symbol { name, .. }) => {
                                    interner.symbol_name(*name).to_string()
                                }
                                _ => String::new(),
                            };
                            let is_missing = *car == crate::id::ValueId::MISSING
                                || matches!(heap.object(*car), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty())
                                || matches!(heap.object(*car), Some(RObject::Nil));
                            if is_missing {
                                formal_parts.push(deparse_name(&name));
                            } else {
                                formal_parts.push(format!(
                                    "{} = {}",
                                    deparse_name(&name),
                                    deparse_at_depth(heap, interner, *car, depth + 1)
                                ));
                            }
                            cursor = *cdr;
                        }
                        _ => break,
                    }
                }
                let body = deparse_at_depth(heap, interner, items[1], depth + 1);
                return format!("function({}) {}", formal_parts.join(", "), body);
            }
            // Unary operators hug their operand exactly as GNU — -x,
            /// !x, ~x — no space intervening — with the operand
            // parenthesizing whenever its binding is weaker than the unary
            // level exactly as -(a/b) arranges.
            const UNARY: &[&str] = &["-", "+", "!", "~"];
            if UNARY.contains(&op_text.as_str()) && items.len() == 1 {
                let operand = deparse_operand(heap, interner, items[0], 11, false, true, depth);
                return format!("{}{}", op_text, operand);
            }
            if op_text == "(" {
                return format!(
                    "({})",
                    items
                        .first()
                        .map(|v| deparse_at_depth(heap, interner, *v, depth + 1))
                        .unwrap_or_default()
                );
            }
            if op_text == "{" {
                let inner: Vec<String> = items
                    .iter()
                    .map(|v| deparse_at_depth(heap, interner, *v, depth + 1))
                    .collect();
                return format!("{{{}}}", inner.join("; "));
            }
            let rendered: Vec<String> = items
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    // Tagged arguments render name = value exactly as GNU's
                    // deparse of a call object.
                    let value_text = if *v == crate::id::ValueId::MISSING {
                        String::new()
                    } else {
                        deparse_at_depth(heap, interner, *v, depth + 1)
                    };
                    match item_tags.get(i).cloned().flatten() {
                        Some(tag) => format!("{} = {}", deparse_name(&tag), value_text),
                        None => value_text,
                    }
                })
                .collect();
            format!("{}({})", deparse_name(&op_text), rendered.join(", "))
        }
        Some(RObject::Real(vals)) if vals.len() == 1 => deparse_real(vals[0]),
        Some(RObject::Integer(vals)) if vals.len() == 1 => {
            if vals[0] == crate::object::NA_INTEGER {
                "NA_integer_".to_string()
            } else {
                format!("{}L", vals[0])
            }
        }
        Some(RObject::Logical(vals)) if vals.len() == 1 => {
            if vals[0] == crate::object::NA_INTEGER {
                "NA".to_string()
            } else if vals[0] != 0 {
                "TRUE".to_string()
            } else {
                "FALSE".to_string()
            }
        }
        Some(RObject::String(vals)) if vals.len() == 1 => {
            deparse_string_literal(interner.string_text(vals[0]), true)
        }
        // Zero-length atomic vectors deparse through their typed
        // constructor exactly as GNU — integer(0), numeric(0) — the
        // roundtrip reconstructing the precise type.
        Some(RObject::Real(vals)) if vals.is_empty() => "numeric(0)".to_string(),
        Some(RObject::Integer(vals)) if vals.is_empty() => "integer(0)".to_string(),
        Some(RObject::Logical(vals)) if vals.is_empty() => "logical(0)".to_string(),
        Some(RObject::String(vals)) if vals.is_empty() => "character(0)".to_string(),
        Some(RObject::Complex(vals)) if vals.is_empty() => "complex(0)".to_string(),
        Some(RObject::Raw(vals)) if vals.is_empty() => "raw(0)".to_string(),
        Some(RObject::Nil) => "NULL".to_string(),
        // The NIL sentinel itself — parse produces it for the NULL literal
        // exactly as GNU's R_NilValue deparses.
        None => "NULL".to_string(),
        // Multi-element atomic vectors deparse to their c() construction
        // exactly as GNU — each element rendering through the scalar forms.
        Some(RObject::Real(vals)) if !vals.is_empty() => {
            let parts: Vec<String> = vals.iter().map(|v| deparse_real(*v)).collect();
            format!("c({})", parts.join(", "))
        }
        Some(RObject::Integer(vals)) if !vals.is_empty() => {
            // GNU's consecutive-sequence compaction exactly: integer
            // vectors stepping by one deparse through the colon
            // construction — dim = 2:3 rather than c(2L, 3L).
            let consecutive = vals.len() >= 2
                && vals.iter().all(|&v| v != crate::object::NA_INTEGER)
                && vals
                    .windows(2)
                    .all(|w| w[1] - w[0] == 1 || w[1] - w[0] == -1)
                && vals
                    .windows(2)
                    .map(|w| w[1] - w[0])
                    .collect::<std::collections::HashSet<_>>()
                    .len()
                    == 1;
            if consecutive {
                format!("{}:{}", vals[0], vals[vals.len() - 1])
            } else {
                let parts: Vec<String> = vals
                    .iter()
                    .map(|&v| {
                        if v == crate::object::NA_INTEGER {
                            "NA_integer_".to_string()
                        } else {
                            format!("{}L", v)
                        }
                    })
                    .collect();
                format!("c({})", parts.join(", "))
            }
        }
        Some(RObject::Logical(vals)) if !vals.is_empty() => {
            let parts: Vec<String> = vals
                .iter()
                .map(|&v| {
                    if v == crate::object::NA_INTEGER {
                        "NA".to_string()
                    } else if v != 0 {
                        "TRUE".to_string()
                    } else {
                        "FALSE".to_string()
                    }
                })
                .collect();
            format!("c({})", parts.join(", "))
        }
        Some(RObject::String(vals)) if !vals.is_empty() => {
            let parts: Vec<String> = vals
                .iter()
                .map(|v| deparse_string_literal(interner.string_text(*v), false))
                .collect();
            format!("c({})", parts.join(", "))
        }
        // Generic vectors deparse through their list() construction
        // exactly as GNU — each element deparsed comma-separated, NULL
        // rendering bare, names attaching as `name = value` entries.
        Some(RObject::List(items)) => {
            let items = items.clone();
            let names: Vec<String> = match crate::attrib::get_attrib(heap, interner, value, "names")
            {
                Some(n) => crate::attrib::string_vec_pub(heap, interner, n),
                None => Vec::new(),
            };
            let parts: Vec<String> = items
                .iter()
                .enumerate()
                .map(|(index, item)| {
                    let body = deparse_at_depth(heap, interner, *item, depth + 1);
                    match names.get(index) {
                        Some(n) if !n.is_empty() => format!("{} = {body}", deparse_name(n)),
                        _ => body,
                    }
                })
                .collect();
            format!("list({})", parts.join(", "))
        }
        _ => "?".to_string(),
    }
}

/// The object's class when it names a registered S4 class — the slice's
/// S4-bit reading exactly as the isS4 predicate computes it.
fn s4_class_of(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Option<String> {
    let attrib = crate::attrib::get_attrib_public(heap, interner, value, "class")?;
    if let Some(RObject::String(vals)) = heap.object(attrib) {
        for v in vals.iter() {
            let text = interner.string_text(*v).to_string();
            if heap.eval.s4_classes.contains_key(&text) {
                return Some(text);
            }
        }
    }
    None
}
