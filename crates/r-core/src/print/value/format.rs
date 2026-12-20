use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::{NA_INTEGER, RObject};
use crate::prim::pairlist_parts;

use super::super::deparse::{USESOURCE, deparse_with_control};
use super::super::number::{
    format_complex, format_complex_scalar_with_scipen, format_real, format_real_scalar_with_scipen,
};
use super::array::{ArrayPrintOptions, format_array_value};
use super::data_frame::format_data_frame;
use super::env::{display_identity, encode_environment, format_closure, format_primitive_value};
use super::list::{format_list_items, format_list_matrix};
use super::options::{
    PRINT_LANGUAGE, atomic_len_for_print, dim_attribute, is_data_frame, is_difftime, is_factor,
    is_summary_default, logical_option, numeric_option,
};
use super::s3::{
    format_condition, format_date, format_difftime, format_factor, format_posixct,
    format_summary_default,
};
use super::string::encode_character_field;
use super::vector::format_atomic_vector;

/// One element's display text — the per-type shapes GNU's print uses.
pub(super) fn format_element(
    heap: &Heap,
    interner: &SymbolInterner,
    value: &RObject,
    index: usize,
) -> String {
    let Some(object_read) = crate::altrep::read_object(value) else {
        return "?".to_string();
    };
    let value = object_read.as_object();
    match value {
        RObject::Real(values) => format_real(values[index]),
        RObject::Integer(values) | RObject::Logical(values) => {
            let v = values[index];
            if v == NA_INTEGER {
                "NA".to_string()
            } else if matches!(value, RObject::Logical(_)) {
                if v != 0 {
                    "TRUE".to_string()
                } else {
                    "FALSE".to_string()
                }
            } else {
                v.to_string()
            }
        }
        RObject::Complex(values) => format_complex(values[index]),
        RObject::Raw(values) => format!("{:02x}", values[index]),
        RObject::String(values) => {
            encode_character_field(interner, values[index], Some('"'), heap.io.native_encoding).0
        }
        _ => "?".to_string(),
    }
}

fn printed_language(heap: &Heap, names: &SymbolInterner, value: ValueId) -> String {
    let cutoff = numeric_option(heap, "deparse.cutoff")
        .map(|n| n as usize)
        .filter(|n| (20..=500).contains(n))
        .unwrap_or(60);
    let use_source = heap
        .eval
        .options
        .iter()
        .find(|(key, _)| key == "print.use_source")
        .is_none_or(|_| logical_option(heap, "print.use_source"));
    let control = PRINT_LANGUAGE | if use_source { USESOURCE } else { 0 };
    let flat = super::super::deparse::deparse_with_width_control(
        heap, names, value, true, cutoff, control,
    );
    if !flat.contains("{  ") {
        return flat;
    }
    let mut text = String::new();
    let mut quote = None;
    let mut escaped = false;
    let mut indent = 0usize;
    let mut chars = flat.chars().peekable();
    while let Some(c) = chars.next() {
        if let Some(delimiter) = quote {
            text.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == delimiter {
                quote = None;
            }
            continue;
        }
        if matches!(c, '"' | '\'' | '`') {
            quote = Some(c);
            text.push(c);
            continue;
        }
        if c == '{' {
            indent += 1;
            text.push(c);
        } else if c == '}' && indent > 0 {
            indent -= 1;
            while text.ends_with(' ') {
                text.pop();
            }
            text.push('\n');
            text.push_str(&"    ".repeat(indent));
            text.push('}');
            continue;
        } else if !(c == ';' && indent > 0) {
            text.push(c);
            continue;
        }
        while chars.peek() == Some(&' ') {
            chars.next();
        }
        text.push('\n');
        text.push_str(&"    ".repeat(indent));
    }
    text
}

pub fn format_value(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> String {
    format_value_in_context(heap, interner, value, "")
}

/// Print one value under GNU print.c's tagbuf context. The context is the
/// accumulated list/attribute path exactly as tagbuf arranges: list headers
/// extend it with `$name`/`[[i]]`, and attribute headers extend it only when
/// the inherited context already names an attribute (its trailing `)` is the
/// signal printAttributes uses). Attributes of ordinary list elements start
/// from an empty context exactly as printAttributes' reset rule arranges.
pub(super) fn format_value_in_context(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    tag_context: &str,
) -> String {
    // The empty environment is a sentinel rather than a heap object; GNU's
    // ENVSXP case still prints it through EncodeEnvironment exactly as every
    // heap-backed environment does.
    if value == ValueId::EMPTY_ENV {
        return "<environment: R_EmptyEnv>".to_string();
    }
    // R_MissingArg is the symbol with the empty print name.
    if value == ValueId::MISSING {
        return String::new();
    }
    let Some(raw_object) = heap.object(value) else {
        return "NULL".to_string();
    };
    let Some(object_read) = crate::altrep::read_object(raw_object) else {
        return "<object>".to_string();
    };
    let object = object_read.as_object();
    // GNU's PrintDispatch recursion resets tagbuf for every classed
    // object: reaching print() again — even when no method exists and the
    // object falls through to print.default — restarts the attribute
    // context from scratch exactly as do_printdefault's tagbuf
    // reset arranges.
    let tag_context = if crate::attrib::get_attrib(heap, interner, value, "class").is_some() {
        ""
    } else {
        tag_context
    };
    // print.default is structurally class-blind exactly as PrintValueRec:
    // the method-shaped renderings below belong to print()'s dispatch
    // surface, never to the default renderer's atomic storage walk.
    let class_blind = logical_option(heap, "print.class_blind");
    // Language objects and bare symbols print deparsed — the source
    // reconstruction exactly as GNU's print.language, no [1] prefix.
    // PrintValueRec still walks the attribute chain afterward, so a
    // classed call carries its attr(,) blocks exactly as GNU arranges.
    if matches!(object, RObject::Language { .. } | RObject::Symbol { .. }) {
        let mut text = printed_language(heap, interner, value);
        text.push_str(&format_attribute_blocks_in_context(
            heap,
            interner,
            value,
            tag_context,
        ));
        return text;
    }
    // Builtin and special primitives print through GNU's PrintSpecial
    // path: the formals prototype out of base's .ArgsEnv (then
    // .GenericArgsEnv) deparsed first-line, one space, then the
    // .Primitive("name") suffix — nameless entries like `if` printing
    // the suffix alone.
    if let RObject::Primitive(id) = object {
        let mut text = format_primitive_value(heap, interner, *id);
        text.push_str(&format_attribute_blocks_in_context(
            heap,
            interner,
            value,
            tag_context,
        ));
        return text;
    }
    // Expression vectors print inside the expression() wrapper with each
    // element deparsed comma-separated exactly as GNU's print.expression.
    if let RObject::Expression(items) = object {
        if items.is_empty() {
            return "expression()".to_string();
        }
        let parts: Vec<String> = items
            .iter()
            .map(|item| deparse_with_control(heap, interner, *item, PRINT_LANGUAGE))
            .collect();
        return format!("expression({})", parts.join(", "));
    }
    // factor printing: classed integer codes display as their level labels
    // unquoted, with the Levels line trailing exactly as print.factor.
    if !class_blind && matches!(object, RObject::Integer(_)) && is_factor(heap, interner, value) {
        return format_factor(heap, interner, value);
    }
    // Condition printing exactly as print.condition: the angle-bracket
    // rendering `<class in <call>: message>` — the call clause dropping
    // when NULL exactly as GNU — the class answering the first class.
    if !class_blind && let RObject::List(_) = object {
        let classes: Vec<String> = match crate::attrib::get_attrib(heap, interner, value, "class") {
            Some(id) => crate::attrib::string_vec(heap, interner, id),
            None => Vec::new(),
        };
        if classes.iter().any(|c| c == "condition") {
            return format_condition(heap, interner, value, &classes);
        }
    }
    // summaryDefault printing: GNU's two-row table — statistic names as
    // the header row, formatted values below, every column right-justified
    // to a uniform table-wide width with single-space separators.
    if !class_blind
        && matches!(
            object,
            RObject::Real(_) | RObject::Integer(_) | RObject::String(_)
        )
        && is_summary_default(heap, interner, value)
    {
        return format_summary_default(heap, interner, value, object);
    }
    // POSIXct printing: classed epoch seconds display as quoted datetimes
    // carrying the tzone suffix exactly as print.POSIXct.
    if !class_blind
        && matches!(object, RObject::Real(_) | RObject::Integer(_))
        && crate::attrib::is_posixct_classed(heap, interner, value)
    {
        return format_posixct(heap, interner, value, object);
    }
    // Date printing: classed day counts display as quoted ISO strings
    // exactly as print.Date — a character-vector rendering of the civil
    // dates.
    if !class_blind
        && matches!(object, RObject::Real(_) | RObject::Integer(_))
        && crate::attrib::is_date_classed(heap, interner, value)
    {
        return format_date(heap, interner, value, object);
    }
    // difftime printing: the unclassed numeric prints inside the "Time
    // difference of N units" phrasing exactly as print.difftime.
    if !class_blind
        && matches!(object, RObject::Real(_) | RObject::Integer(_))
        && is_difftime(heap, interner, value)
    {
        return format_difftime(heap, interner, value, object);
    }
    // data.frame printing: classed lists lay out as tables — column names
    // right-justified over per-column widths, row names on the left,
    // character cells unquoted exactly as print.data.frame.
    if !class_blind && matches!(object, RObject::List(_)) && is_data_frame(heap, interner, value) {
        return format_data_frame(heap, interner, value);
    }
    // GNU PrintGenericVector handles array-like lists before the ordinary
    // recursive [[i]] layout: dimensions convert the cells into their
    // compact character matrix spellings.
    if let RObject::List(items) = object
        && let Some(dim) = dim_attribute(heap, interner, value)
        && dim.len() == 2
        && let Some(text) = format_list_matrix(heap, interner, value, items, &dim)
    {
        return text;
    }
    let length = match object {
        RObject::Real(v) => v.len(),
        RObject::Integer(v) => v.len(),
        RObject::Logical(v) => v.len(),
        RObject::String(v) => v.len(),
        RObject::Complex(v) => v.len(),
        RObject::Raw(v) => v.len(),
        RObject::Nil => return "NULL".to_string(),
        RObject::List(items) if items.is_empty() && !is_data_frame(heap, interner, value) => {
            // GNU prints the bare empty list as list() exactly — no
            // recursion layout applies to zero elements.
            let mut out = if crate::attrib::get_attrib(heap, interner, value, "names").is_some() {
                "named list()"
            } else {
                "list()"
            }
            .to_string();
            out.push_str(&format_attribute_blocks_in_context(
                heap,
                interner,
                value,
                tag_context,
            ));
            return out;
        }
        RObject::List(items) => {
            // List printing in GNU is a recursive [[i]] layout — the slice
            // prints the flat element count shape for scalarness checks.
            // Named elements print under `$name` headers; unnamed ones keep
            // the positional [[i]] form — GNU's mixed-header rule.
            let names = crate::attrib::get_attrib(heap, interner, value, "names");
            let names_vec: Option<Vec<String>> = names.and_then(|id| match heap.object(id) {
                Some(RObject::String(values)) => Some(
                    values
                        .iter()
                        .map(|v| interner.string_text(*v).to_string())
                        .collect(),
                ),
                _ => None,
            });
            let mut out = String::new();
            format_list_items(
                heap,
                interner,
                items,
                names_vec.as_deref(),
                tag_context,
                &mut out,
            );
            // GNU's trailing newline rule exactly — element blocks end with
            // their blank line; exactly one trailing newline drops here
            // since the print driver supplies the final one.
            if out.ends_with('\n') {
                out.pop();
            }
            out.push_str(&format_attribute_blocks_in_context(
                heap,
                interner,
                value,
                tag_context,
            ));
            return out;
        }
        RObject::Pairlist { .. } if heap.is_dots(value) => return "<...>".to_string(),
        RObject::Pairlist { .. } => {
            // GNU's printList recursion: tagged entries take `$name` headers,
            // untagged entries positional `[[i]]` headers, every element
            // formatting through the same recursive PrintValueRec path.
            let mut items: Vec<ValueId> = Vec::new();
            let mut tags: Vec<Option<String>> = Vec::new();
            let mut cursor = value;
            while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
                items.push(car);
                let tag_text = match heap.object(tag) {
                    Some(RObject::Symbol { name, .. }) => {
                        let text = interner.symbol_name(*name).to_string();
                        if text.is_empty() { None } else { Some(text) }
                    }
                    _ => None,
                };
                tags.push(tag_text);
                if cdr == ValueId::NIL {
                    break;
                }
                cursor = cdr;
            }
            let names: Vec<String> = tags.iter().map(|t| t.clone().unwrap_or_default()).collect();
            let mut out = String::new();
            format_list_items(heap, interner, &items, Some(&names), tag_context, &mut out);
            if out.ends_with('\n') {
                out.pop();
            }
            out.push_str(&format_attribute_blocks_in_context(
                heap,
                interner,
                value,
                tag_context,
            ));
            return out;
        }
        RObject::Closure { env, .. } => {
            let mut out = format_closure(heap, interner, value, *env);
            out.push_str(&format_attribute_blocks_in_context(
                heap,
                interner,
                value,
                tag_context,
            ));
            return out;
        }
        RObject::Environment { .. } => {
            let mut out = encode_environment(heap, interner, value);
            out.push_str(&format_attribute_blocks_in_context(
                heap,
                interner,
                value,
                tag_context,
            ));
            return out;
        }
        RObject::External(payload) => {
            // Never expose an Rc allocation address. GNU's connection IDs
            // are serials, and deserialized pointers have no live address.
            let identity = if let Some(connection) =
                payload.downcast_ref::<crate::object::ConnectionIdentity>()
            {
                connection.serial
            } else if payload.is::<crate::object::ExternalPointer>() {
                0
            } else {
                display_identity(value)
            };
            return format!("<pointer: 0x{identity:x}>");
        }
        _ => return "<object>".to_string(),
    };
    // Zero-extent tables have no printable cells; print.table's descriptive
    // sentence is the whole surface exactly as GNU. Auto-print reaches this
    // formatter directly rather than invoking the R-level print method, so
    // the table-specific empty case lives here as well.
    let is_table = match crate::attrib::get_attrib(heap, interner, value, "class") {
        Some(id) => match heap.object(id) {
            Some(RObject::String(values)) => {
                values.iter().any(|v| interner.string_text(*v) == "table")
            }
            _ => false,
        },
        None => false,
    };
    if is_table
        && let Some(dim) = dim_attribute(heap, interner, value)
        && !dim.is_empty()
        && dim.contains(&0)
    {
        let extents: Vec<String> = dim.iter().map(|d| d.to_string()).collect();
        return format!("< table of extent {} >", extents.join(" x "));
    }
    if length == 0
        && dim_attribute(heap, interner, value).is_none_or(|d| {
            d.is_empty() || d.iter().map(|x| *x as usize).product::<usize>() != 0 || d.len() < 2
        })
    {
        // GNU prefixes "named" when the empty vector carries a names
        // attribute exactly as print.default's empty-shape rendering.
        // Zero-extent ARRAYS of rank two and beyond skip this shape
        // entirely — printArray lays out their empty slices with slice
        // headers and column labels exactly as printarray.c arranges.
        let named = crate::attrib::get_attrib(heap, interner, value, "names").is_some();
        let prefix = if named { "named " } else { "" };
        let base = match object {
            RObject::Real(_) => format!("{prefix}numeric(0)"),
            RObject::Integer(_) => format!("{prefix}integer(0)"),
            RObject::Logical(_) => format!("{prefix}logical(0)"),
            RObject::String(_) => format!("{prefix}character(0)"),
            RObject::Complex(_) => format!("{prefix}complex(0)"),
            RObject::Raw(_) => format!("{prefix}raw(0)"),
            RObject::List(_) => return "list()".to_string(),
            _ => "NULL".to_string(),
        };
        // Attributes print after the empty shape exactly as GNU's
        // attr-bearing vectors — the chain walks in insertion order under
        // the same recursive tagbuf convention as every other object.
        let attrs = format_attribute_blocks_in_context(heap, interner, value, tag_context);
        if attrs.is_empty() {
            return base;
        }
        return format!("{base}{attrs}");
    }
    // Arrays and matrices lay out through GNU's printarray.c layout:
    // per-column formatReal parameters, dimnames corner labels, and slice
    // headers for dimension three and beyond.
    if let Some(dim) = dim_attribute(heap, interner, value)
        && !dim.is_empty()
        && dim.iter().all(|d| *d >= 0)
        && dim.iter().map(|d| *d as usize).product::<usize>() == length
    {
        let mut options = ArrayPrintOptions::default();
        options.digits = heap
            .eval
            .options
            .iter()
            .find(|(name, _)| name == "digits")
            .and_then(|(_, id)| match heap.object(*id) {
                Some(RObject::Real(vals)) => vals.first().copied(),
                Some(RObject::Integer(vals)) => vals.first().map(|v| *v as f64),
                _ => None,
            })
            .map(|v| (v as i32).clamp(1, 22))
            .unwrap_or(7);
        if let Some(text) = format_array_value(heap, interner, value, object, &dim, options) {
            let mut text = text;
            text.push_str(&format_attribute_blocks_in_context(
                heap,
                interner,
                value,
                tag_context,
            ));
            return text;
        }
    }
    format_atomic_vector(heap, interner, value, object, length, tag_context)
}

/// The trailing attr(,) blocks of a printed object — the attribute chain in
/// order, skipping the attributes the value layout consumes structurally
/// (names/dim/dimnames, and class/levels on factors).
pub(super) fn format_attribute_blocks(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> String {
    format_attribute_blocks_in_context(heap, interner, value, "")
}

/// GNU print.c's recursive attribute printing under one tagbuf context.
/// Attribute names concatenate when the inherited context is itself an
/// attribute — `attr(,"foo")attr(,"bar")` — while attributes reached
/// through a list element discard that list path exactly as
/// printAttributes' non-`)` reset arranges.
pub(super) fn format_attribute_blocks_in_context(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    tag_context: &str,
) -> String {
    let chain = heap
        .get(value)
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    if chain == ValueId::NIL {
        return String::new();
    }
    let factor = is_factor(heap, interner, value);
    let inherited = if tag_context.is_empty() || tag_context.ends_with(')') {
        tag_context
    } else {
        ""
    };
    let mut out = String::new();
    let mut cursor = chain;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
            _ => String::new(),
        };
        let consumed = matches!(
            name.as_str(),
            "names" | "dim" | "dimnames" | "comment" | "srcref" | "wholeSrcref" | "srcfile"
        ) || (factor && matches!(name.as_str(), "class" | "levels"));
        if !consumed && !name.is_empty() {
            let mut escaped = String::with_capacity(name.len());
            for ch in name.chars() {
                match ch {
                    '\\' => escaped.push_str("\\\\"),
                    '\n' => escaped.push_str("\\n"),
                    '\r' => escaped.push_str("\\r"),
                    '\t' => escaped.push_str("\\t"),
                    '\x07' => escaped.push_str("\\a"),
                    '\x08' => escaped.push_str("\\b"),
                    '\x0c' => escaped.push_str("\\f"),
                    '\x0b' => escaped.push_str("\\v"),
                    _ => escaped.push(ch),
                }
            }
            let label = format!("{inherited}attr(,\"{escaped}\")");
            out.push('\n');
            out.push_str(&label);
            out.push('\n');
            out.push_str(&format_value_in_context(heap, interner, car, &label));
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    out
}

/// format_value with explicit print.default controls. The array/matrix
/// branches honor quote and right directly; all other values share the
/// standard path, with digits, print.gap, and quote read through the
/// temporary option overrides exactly as GNU's internal print defaults arrange.
pub fn format_value_with_array_options(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    quote: bool,
    right: bool,
    gap: usize,
) -> String {
    if let Some(object) = heap.object(value)
        && let Some(dim) = dim_attribute(heap, interner, value)
        && !dim.is_empty()
        && dim.iter().all(|d| *d >= 0)
        && dim.iter().map(|d| *d as usize).product::<usize>() == atomic_len_for_print(object)
    {
        let mut options = ArrayPrintOptions::default();
        options.quote = quote;
        options.right = right;
        options.gap = gap;
        options.digits = heap
            .eval
            .options
            .iter()
            .find(|(name, _)| name == "digits")
            .and_then(|(_, id)| match heap.object(*id) {
                Some(RObject::Real(vals)) => vals.first().copied(),
                Some(RObject::Integer(vals)) => vals.first().map(|v| *v as f64),
                _ => None,
            })
            .map(|v| (v as i32).clamp(1, 22))
            .unwrap_or(7);
        if let Some(text) = format_array_value(heap, interner, value, object, &dim, options) {
            let mut text = text;
            text.push_str(&format_attribute_blocks(heap, interner, value));
            return text;
        }
    }
    format_value(heap, interner, value)
}

pub fn format_cat_element(
    interner: &SymbolInterner,
    value: &RObject,
    index: usize,
    digits: i32,
) -> String {
    format_cat_element_with_scipen(interner, value, index, digits, 0)
}

pub fn format_cat_element_with_scipen(
    interner: &SymbolInterner,
    value: &RObject,
    index: usize,
    digits: i32,
    scipen: i32,
) -> String {
    let Some(object_read) = crate::altrep::read_object(value) else {
        return "?".to_string();
    };
    let value = object_read.as_object();
    let digits = digits.max(1);
    match value {
        RObject::Real(values) => format_real_scalar_with_scipen(values[index], digits, scipen),
        RObject::Integer(values) | RObject::Logical(values) => {
            let v = values[index];
            if v == NA_INTEGER {
                "NA".to_string()
            } else if matches!(value, RObject::Logical(_)) {
                if v != 0 {
                    "TRUE".to_string()
                } else {
                    "FALSE".to_string()
                }
            } else {
                v.to_string()
            }
        }
        RObject::String(values) => {
            let text = interner.string_text(values[index]);
            if text == "\0NA" {
                "NA".to_string()
            } else {
                text.to_string()
            }
        }
        RObject::Complex(values) => {
            format_complex_scalar_with_scipen(values[index], digits, scipen)
        }
        RObject::Symbol { name, .. } => interner.symbol_name(*name).to_string(),
        RObject::Raw(values) => format!("{:02x}", values[index]),
        _ => "?".to_string(),
    }
}
