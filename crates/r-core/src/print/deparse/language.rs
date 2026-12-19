use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::RObject;

use super::context::{
    DeparseCtx, LAYOUT_BIN_DEC, LAYOUT_BIN_INC, LAYOUT_BIN_OP, LAYOUT_DEC, LAYOUT_INC, LAYOUT_NL,
};
use super::core::deparse_at_depth;
use super::names::{
    deparse_name, deparse_operand, deparse_operand_mode, infix_precedence, is_infix_dollar,
    is_syntactic_name, parenthesize_caller, percent_infix, spaced_pp_binary_width_breaks,
};

/// GNU base-environment primitive bindings exactly — the symbols whose
/// base binding is BUILTINSXP/SPECIALSXP at deparse time (cat/paste and
/// their fellow R-level wrappers deliberately absent), deciding
/// PP_FUNCALL's inlist frame against user closure calls exactly as
/// deparse.c arranges.
static GNU_PRIMITIVE_NAMES: &[&str] = &[
    "!",
    "!=",
    "$",
    "$<-",
    "%%",
    "%*%",
    "%/%",
    "&",
    "&&",
    "(",
    "*",
    "+",
    "-",
    "...elt",
    "...length",
    "...names",
    ".C",
    ".Call",
    ".Call.graphics",
    ".External",
    ".External.graphics",
    ".External2",
    ".Fortran",
    ".Internal",
    ".Primitive",
    ".cache_class",
    ".class2",
    ".isMethodsDispatchOn",
    ".primTrace",
    ".primUntrace",
    ".subset",
    ".subset2",
    "/",
    ":",
    "::",
    ":::",
    "<",
    "<-",
    "<<-",
    "<=",
    "=",
    "==",
    ">",
    ">=",
    "@",
    "@<-",
    "Arg",
    "Conj",
    "Exec",
    "Im",
    "Mod",
    "Re",
    "Tailcall",
    "UseMethod",
    "[",
    "[<-",
    "[[",
    "[[<-",
    "^",
    "abs",
    "acos",
    "acosh",
    "all",
    "any",
    "anyNA",
    "as.call",
    "as.character",
    "as.complex",
    "as.double",
    "as.environment",
    "as.integer",
    "as.logical",
    "as.numeric",
    "as.raw",
    "asin",
    "asinh",
    "atan",
    "atanh",
    "attr",
    "attr<-",
    "attributes",
    "attributes<-",
    "baseenv",
    "break",
    "browser",
    "c",
    "call",
    "ceiling",
    "class",
    "class<-",
    "cos",
    "cosh",
    "cospi",
    "crossprod",
    "cummax",
    "cummin",
    "cumprod",
    "cumsum",
    "cumvar",
    "declare",
    "digamma",
    "dim",
    "dim<-",
    "dimnames",
    "dimnames<-",
    "emptyenv",
    "enc2native",
    "enc2utf8",
    "environment<-",
    "exp",
    "expm1",
    "expression",
    "floor",
    "for",
    "forceAndCall",
    "function",
    "gamma",
    "gc.time",
    "globalenv",
    "if",
    "interactive",
    "invisible",
    "is.array",
    "is.atomic",
    "is.call",
    "is.character",
    "is.complex",
    "is.double",
    "is.environment",
    "is.expression",
    "is.finite",
    "is.function",
    "is.infinite",
    "is.integer",
    "is.language",
    "is.list",
    "is.logical",
    "is.matrix",
    "is.na",
    "is.name",
    "is.nan",
    "is.null",
    "is.numeric",
    "is.object",
    "is.pairlist",
    "is.raw",
    "is.recursive",
    "is.single",
    "is.symbol",
    "isS4",
    "lazyLoadDBfetch",
    "length",
    "length<-",
    "levels<-",
    "lgamma",
    "list",
    "log",
    "log10",
    "log1p",
    "log2",
    "max",
    "min",
    "missing",
    "names",
    "names<-",
    "nargs",
    "next",
    "nzchar",
    "oldClass",
    "oldClass<-",
    "on.exit",
    "pos.to.env",
    "proc.time",
    "prod",
    "quote",
    "range",
    "rep",
    "repeat",
    "retracemem",
    "return",
    "round",
    "seq.int",
    "seq_along",
    "seq_len",
    "sign",
    "signif",
    "sin",
    "sinh",
    "sinpi",
    "sqrt",
    "standardGeneric",
    "storage.mode<-",
    "substitute",
    "sum",
    "switch",
    "tan",
    "tanh",
    "tanpi",
    "tcrossprod",
    "tracemem",
    "trigamma",
    "trunc",
    "unCfillPOSIXlt",
    "unclass",
    "untracemem",
    "while",
    "xtfrm",
    "{",
    "|",
    "||",
    "~",
];

pub(super) fn deparse_language(
    ctx: DeparseCtx<'_>,
    heap: &Heap,
    interner: &SymbolInterner,
    car: ValueId,
    cdr: ValueId,
    depth: u32,
) -> String {
    let inherited = ctx;
    let ctx = DeparseCtx {
        right_op_prec: None,
        ..ctx
    };
    let op_text = match heap.object(car) {
        Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
        _ => None,
    };
    // Collect the argument expressions in order.
    let mut items: Vec<ValueId> = Vec::new();
    let mut item_tags: Vec<Option<String>> = Vec::new();
    let mut cursor = cdr;
    let len = ctx.spine_len(heap, cursor);
    if !ctx.hold(
        heap,
        len.saturating_mul(size_of::<ValueId>() + size_of::<Option<String>>()),
    ) {
        return String::new();
    }
    for _ in 0..len {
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
    // GNU's inlist rule exactly as deparse.c arranges: only PP_FUNCALL
    // and PP_FOREIGN frames — builtin/special-headed calls — increment
    // inlist; user closure calls leave it clear, so a nested `if` inside a
    // closure call's arguments still takes the structural curly line
    // break exactly as cat()/paste() arrange against c()/list().
    let head_is_primitive = match &op_text {
        Some(name) => GNU_PRIMITIVE_NAMES.binary_search(&name.as_str()).is_ok(),
        None => false,
    };
    let render_call_items = |items: &[ValueId], item_tags: &[Option<String>]| {
        let item_ctx = if head_is_primitive {
            ctx.enter_inlist()
        } else {
            ctx
        };
        items
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let value_text = if *v == crate::id::ValueId::MISSING {
                    String::new()
                } else {
                    deparse_at_depth(item_ctx, heap, interner, *v, depth + 1)
                };
                match item_tags.get(i).cloned().flatten() {
                    Some(tag) => format!("{} = {}", ctx.tag(&tag), value_text),
                    None => value_text,
                }
            })
            .collect::<Vec<String>>()
    };
    if op_text.is_none() {
        let head = deparse_at_depth(ctx, heap, interner, car, depth + 1);
        let arguments = render_call_items(&items, &item_tags).join(", ");
        return if parenthesize_caller(heap, interner, car) {
            format!("({head})({arguments})")
        } else {
            format!("{head}({arguments})")
        };
    }
    let op_text = op_text.expect("symbol-headed language object");
    if matches!(op_text.as_str(), "break" | "next") {
        return op_text;
    }
    if op_text == "if" && (items.len() == 2 || items.len() == 3) {
        let cond = deparse_at_depth(ctx, heap, interner, items[0], depth + 1);
        let breakable = ctx.inside_curly() && !ctx.inside_inlist();
        let brace_body = |item: crate::id::ValueId| -> bool {
            match heap.object(item) {
                Some(RObject::Language { car, .. }) => match heap.object(*car) {
                    Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name) == "{",
                    _ => false,
                },
                _ => false,
            }
        };
        let lookahead = brace_body(items[1]);
        if !breakable {
            let yes = deparse_at_depth(ctx, heap, interner, items[1], depth + 1);
            if items.len() == 3 {
                let no = deparse_at_depth(ctx, heap, interner, items[2], depth + 1);
                return format!("if ({}) {} else {}", cond, yes, no);
            }
            return format!("if ({}) {}", cond, yes);
        }
        let mut out = format!("if ({cond}) ");
        if !lookahead {
            out.push(LAYOUT_NL);
            out.push(LAYOUT_INC);
        }
        out.push_str(&deparse_at_depth(ctx, heap, interner, items[1], depth + 1));
        if items.len() == 3 {
            out.push(LAYOUT_NL);
            if !lookahead {
                out.push(LAYOUT_DEC);
            }
            out.push_str("else ");
            out.push_str(&deparse_at_depth(ctx, heap, interner, items[2], depth + 1));
        } else if !lookahead {
            out.push(LAYOUT_DEC);
        }
        return out;
    }
    if op_text == "{" {
        if items.is_empty() {
            return format!("{{{LAYOUT_INC}{LAYOUT_NL}{LAYOUT_DEC}}}");
        }
        let mut out = String::from("{");
        out.push(LAYOUT_INC);
        out.push(LAYOUT_NL);
        let item_ctx = ctx.enter_curly();
        for item in &items {
            let rendered = deparse_at_depth(item_ctx, heap, interner, *item, depth + 1);
            out.push_str(&rendered);
            out.push(LAYOUT_NL);
        }
        out.push(LAYOUT_DEC);
        out.push('}');
        return out;
    }
    if op_text == "while" && items.len() == 2 {
        return format!(
            "while ({}) {}",
            deparse_at_depth(ctx, heap, interner, items[0], depth + 1),
            deparse_at_depth(ctx, heap, interner, items[1], depth + 1)
        );
    }
    if op_text == "for" && items.len() == 3 {
        return format!(
            "for ({} in {}) {}",
            deparse_at_depth(ctx, heap, interner, items[0], depth + 1),
            deparse_at_depth(ctx, heap, interner, items[1], depth + 1),
            deparse_at_depth(ctx, heap, interner, items[2], depth + 1)
        );
    }
    if op_text == "repeat" && items.len() == 1 {
        return format!(
            "repeat {}",
            deparse_at_depth(ctx, heap, interner, items[0], depth + 1)
        );
    }
    if op_text == "(" && items.len() == 1 {
        return format!(
            "({})",
            deparse_at_depth(ctx, heap, interner, items[0], depth + 1)
        );
    }
    let missing_or_empty =
        |heap: &Heap, interner: &SymbolInterner, item: crate::id::ValueId| -> String {
            if item == ValueId::NIL
                || item == ValueId::MISSING
                || matches!(heap.object(item), Some(RObject::Nil))
            {
                return String::new();
            }
            if let Some(RObject::Symbol { name, .. }) = heap.object(item) {
                let text = interner.symbol_name(*name).to_string();
                if text.is_empty() {
                    return String::new();
                }
            }
            deparse_at_depth(ctx, heap, interner, item, depth + 1)
        };
    if op_text == "[" && !items.is_empty() {
        let target = deparse_operand(ctx, heap, interner, items[0], 13, false, depth);
        let indices: Vec<String> = items[1..]
            .iter()
            .enumerate()
            .map(|(offset, item)| {
                let text = missing_or_empty(heap, interner, *item);
                match item_tags.get(offset + 1).cloned().flatten() {
                    Some(tag) => format!("{} = {}", ctx.tag(&tag), text),
                    None => text,
                }
            })
            .collect();
        return format!("{}[{}]", target, indices.join(", "));
    }
    if op_text == "[[" && !items.is_empty() {
        let target = deparse_operand(ctx, heap, interner, items[0], 13, false, depth);
        let indices: Vec<String> = items[1..]
            .iter()
            .enumerate()
            .map(|(offset, item)| {
                let text = missing_or_empty(heap, interner, *item);
                match item_tags.get(offset + 1).cloned().flatten() {
                    Some(tag) => format!("{} = {}", ctx.tag(&tag), text),
                    None => text,
                }
            })
            .collect();
        return format!("{}[[{}]]", target, indices.join(", "));
    }
    if op_text == "$" && is_infix_dollar(heap, interner, &items) {
        let target = deparse_operand(ctx, heap, interner, items[0], 14, false, depth);
        let member = match heap.object(items[1]) {
            Some(RObject::String(vals)) if !vals.is_empty() => {
                let text = interner.string_text(vals[0]).to_string();
                if is_syntactic_name(&text) {
                    text
                } else {
                    format!("`{}`", text)
                }
            }
            _ => deparse_at_depth(ctx, heap, interner, items[1], depth + 1),
        };
        return format!("{}${}", target, member);
    }
    if op_text == "@" && items.len() == 2 {
        let target = deparse_operand(ctx, heap, interner, items[0], 14, false, depth);
        let member = match heap.object(items[1]) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
            Some(RObject::String(vals)) if !vals.is_empty() => {
                interner.string_text(vals[0]).to_string()
            }
            _ => deparse_at_depth(ctx, heap, interner, items[1], depth + 1),
        };
        return format!("{}@{}", target, member);
    }
    if matches!(op_text.as_str(), "::" | ":::") && items.len() == 2 {
        let pkg = match heap.object(items[0]) {
            Some(RObject::Symbol { name, .. }) => ctx.symbol(interner.symbol_name(*name)),
            Some(RObject::String(vals)) if !vals.is_empty() => {
                ctx.symbol(interner.string_text(vals[0]))
            }
            _ => deparse_at_depth(ctx, heap, interner, items[0], depth + 1),
        };
        let member = match heap.object(items[1]) {
            Some(RObject::Symbol { name, .. }) => ctx.symbol(interner.symbol_name(*name)),
            Some(RObject::String(vals)) if !vals.is_empty() => {
                ctx.symbol(interner.string_text(vals[0]))
            }
            _ => deparse_at_depth(ctx, heap, interner, items[1], depth + 1),
        };
        return format!("{pkg}{op_text}{member}");
    }
    const INFIX: &[&str] = &[
        ":", "+", "-", "*", "/", "^", "<", ">", "<=", ">=", "==", "!=", "|", "&", "~", "=", "<-",
        "<<-", ":=", "|>", "||", "&&",
    ];
    if op_text == "%*%" && items.len() == 1 {
        return format!(
            "%*%{}",
            deparse_operand(ctx, heap, interner, items[0], 9, false, depth)
        );
    }
    if items.len() == 2
        && (INFIX.contains(&op_text.as_str())
            || percent_infix(&op_text, item_tags.iter().any(Option::is_some)))
    {
        let spaced = !matches!(op_text.as_str(), ":" | "/" | "^" | "%%" | "%/%");
        let prec = infix_precedence(&op_text);
        let left = deparse_operand_mode(
            DeparseCtx {
                right_op_prec: Some(prec),
                ..ctx
            },
            heap,
            interner,
            items[0],
            prec,
            op_text == "^",
            false,
            false,
            depth,
        );
        let rhs_is_eq = matches!(op_text.as_str(), "<-" | "<<-")
            && matches!(heap.object(items[1]), Some(RObject::Language { car, .. })
                if matches!(heap.object(*car), Some(RObject::Symbol { name, .. })
                    if interner.symbol_name(*name) == "="));
        let right = if rhs_is_eq {
            format!(
                "({})",
                deparse_at_depth(ctx, heap, interner, items[1], depth + 1)
            )
        } else {
            deparse_operand_mode(
                inherited,
                heap,
                interner,
                items[1],
                prec,
                !matches!(op_text.as_str(), "^" | "=" | "~" | "<-" | "<<-"),
                false,
                true,
                depth,
            )
        };
        if spaced {
            let width_mark = if spaced_pp_binary_width_breaks(&op_text) {
                LAYOUT_BIN_OP.to_string()
            } else {
                String::new()
            };
            return format!("{LAYOUT_BIN_INC}{left} {op_text}{width_mark} {right}{LAYOUT_BIN_DEC}");
        } else {
            return format!(
                "{LAYOUT_BIN_INC}{}{}{}{LAYOUT_BIN_DEC}",
                left, op_text, right
            );
        }
    }
    if op_text == "function" && items.len() >= 2 {
        let mut formal_parts: Vec<String> = Vec::new();
        let mut cursor = items[0];
        let len = ctx.spine_len(heap, cursor);
        if !ctx.hold(heap, len.saturating_mul(size_of::<String>())) {
            return String::new();
        }
        for _ in 0..len {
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
                        formal_parts.push(ctx.tag(&name));
                    } else {
                        formal_parts.push(format!(
                            "{} = {}",
                            ctx.tag(&name),
                            deparse_at_depth(ctx, heap, interner, *car, depth + 1)
                        ));
                    }
                    cursor = *cdr;
                }
                _ => break,
            }
        }
        let body = deparse_at_depth(ctx, heap, interner, items[1], depth + 1);
        return format!("function({}) {}", formal_parts.join(", "), body);
    }
    const UNARY: &[&str] = &["-", "+", "!", "~"];
    if UNARY.contains(&op_text.as_str()) && items.len() == 1 {
        let unary_prec = match op_text.as_str() {
            "-" | "+" => 11,
            "!" => 5,
            "~" => 2,
            _ => unreachable!("operator membership checked above"),
        };
        let operand = deparse_operand_mode(
            inherited, heap, interner, items[0], unary_prec, false, true, false, depth,
        );
        return format!("{}{}", op_text, operand);
    }
    if op_text == "?" && items.len() == 2 && item_tags.iter().all(Option::is_none) {
        let wrap_assign = |id: ValueId| {
            matches!(heap.object(id), Some(RObject::Language { car, .. })
                if matches!(heap.object(*car), Some(RObject::Symbol { name, .. })
                    if interner.symbol_name(*name) == "="))
        };
        let mut lhs = deparse_at_depth(ctx, heap, interner, items[0], depth + 1);
        let mut rhs = deparse_at_depth(ctx, heap, interner, items[1], depth + 1);
        if wrap_assign(items[0]) {
            lhs = format!("({lhs})");
        }
        if wrap_assign(items[1]) {
            rhs = format!("({rhs})");
        }
        return format!("`?`({lhs}, {rhs})");
    }
    if op_text == "(" {
        return format!(
            "({})",
            items
                .first()
                .map(|v| deparse_at_depth(ctx, heap, interner, *v, depth + 1))
                .unwrap_or_default()
        );
    }
    if op_text == "{" {
        let inner: Vec<String> = items
            .iter()
            .map(|v| deparse_at_depth(ctx, heap, interner, *v, depth + 1))
            .collect();
        return format!("{{{}}}", inner.join("; "));
    }
    let rendered = render_call_items(&items, &item_tags);
    format!("{}({})", deparse_name(&op_text), rendered.join(", "))
}

/// The closure-body rendering exactly as deparse.c's writeline layout
/// arranges — the general control-form layout carries brace blocks one
/// statement per indented line, the signature's line break already
/// emitted exactly as the CLOSXP case arranges.
pub(super) fn deparse_closure_body(
    ctx: DeparseCtx<'_>,
    heap: &Heap,
    interner: &SymbolInterner,
    body: ValueId,
    depth: u32,
) -> String {
    deparse_at_depth(ctx, heap, interner, body, depth + 1)
}
