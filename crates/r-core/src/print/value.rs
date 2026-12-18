//! Whole-value print formatting — vectors, matrices, attributes, tables,
//! factors, data frames, and cat elements.

use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::{EncMark, InternedStr, SymbolInterner};
use crate::locale::{NativeEncoding, decode_utf8_unit_strict, translate_char_to_native};
use crate::object::{NA_INTEGER, RObject};
use crate::prim::pairlist_parts;
use crate::unicode_width::display_width;

use super::deparse::{
    KEEPINTEGER, KEEPNA, NICE_NAMES, deparse, deparse_name, deparse_with_control,
};
use super::number::{
    decimals_used, encode_real, fixed_exact, format_complex, format_complex_scalar_with_scipen,
    format_real, format_real_params_d, format_real_scalar_with_scipen,
};

/// One element's display text — the per-type shapes GNU's print uses.
fn format_element(heap: &Heap, interner: &SymbolInterner, value: &RObject, index: usize) -> String {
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

/// PrintGenericVector limits a string cell by its translated byte
/// length, before the character matrix printer escapes the cell. Read
/// only enough input to decide truncation, even for a very long string.
fn list_matrix_string(
    interner: &SymbolInterner,
    id: InternedStr,
    native: NativeEncoding,
) -> String {
    const LIMIT: usize = 100;
    if string_is_na(interner.string_text(id)) {
        return "\"NA\"".to_owned();
    }
    let bytes = interner.string_bytes(id);
    let mark = interner.enc_mark(id);
    let mut prefix = Vec::with_capacity(LIMIT);
    if mark == EncMark::Bytes {
        // Keep the non-fallible formatter's byte projection bounded too.
        prefix = bytes_print_projection(&bytes[..bytes.len().min(LIMIT)]);
    } else {
        crate::locale::visit_native_bytes(bytes, mark, native, |chunk| {
            let take = chunk.len().min(LIMIT - prefix.len());
            prefix.extend_from_slice(&chunk[..take]);
            prefix.len() < LIMIT
        })
        .expect("byte-marked input was handled separately");
    }
    let truncated = prefix.len() >= LIMIT;
    if truncated {
        // The opening quote occupies one byte in Rsnprintf_mbcs.
        prefix.truncate(LIMIT - 1);
        if native == NativeEncoding::Utf8
            && let Err(error) = std::str::from_utf8(&prefix)
            && error.error_len().is_none()
        {
            prefix.truncate(error.valid_up_to());
        }
    }
    let mut cell = String::from("\"");
    write_native_print_bytes(&mut cell, &prefix, native, None, false);
    cell.push('"');
    if truncated {
        cell.push_str(" [truncated]");
    }
    cell
}

/// One cell of GNU PrintGenericVector's array-like-list conversion. Each
/// cell becomes the compact scalar spelling when possible; non-scalar or
/// unprintable payloads fall back to their `type,length` or `?` summary.
fn format_list_array_cell(heap: &Heap, interner: &SymbolInterner, item: ValueId) -> String {
    if item == ValueId::NIL {
        return "NULL".to_string();
    }
    let Some(object) = heap.object(item) else {
        return "?".to_string();
    };
    match object {
        RObject::Nil => "NULL".to_string(),
        RObject::Logical(values) => {
            if values.len() == 1 {
                let v = values[0];
                if v == NA_INTEGER {
                    "NA".to_string()
                } else if v != 0 {
                    "TRUE".to_string()
                } else {
                    "FALSE".to_string()
                }
            } else {
                format!("logical,{}", values.len())
            }
        }
        RObject::Integer(values) => {
            if is_factor(heap, interner, item) {
                if values.len() == 1 {
                    let v = values[0];
                    if v == NA_INTEGER || v <= 0 {
                        "NA".to_string()
                    } else if let Some(levels_id) =
                        crate::attrib::get_attrib(heap, interner, item, "levels")
                        && let Some(RObject::String(levels)) = heap.object(levels_id)
                        && let Some(&sid) = levels.get((v - 1) as usize)
                    {
                        let text = interner.string_text(sid);
                        if text == "\0NA" {
                            "NA".to_string()
                        } else {
                            text.to_string()
                        }
                    } else {
                        "NA".to_string()
                    }
                } else {
                    format!("factor,{}", values.len())
                }
            } else if values.len() == 1 {
                let v = values[0];
                if v == NA_INTEGER {
                    "NA".to_string()
                } else {
                    v.to_string()
                }
            } else {
                format!("integer,{}", values.len())
            }
        }
        RObject::Real(values) => {
            if values.len() == 1 {
                format_real(values[0])
            } else {
                format!("numeric,{}", values.len())
            }
        }
        RObject::Complex(values) => {
            if values.len() == 1 {
                format_complex(values[0])
            } else {
                format!("complex,{}", values.len())
            }
        }
        RObject::String(values) => {
            if values.len() == 1 {
                list_matrix_string(interner, values[0], heap.io.native_encoding)
            } else {
                format!("character,{}", values.len())
            }
        }
        RObject::Raw(values) => format!("raw,{}", values.len()),
        RObject::List(values) => format!("list,{}", values.len()),
        RObject::Language { .. } => "expression".to_string(),
        _ => "?".to_string(),
    }
}

/// GNU PrintGenericVector's special array-like-list surface: the list is
/// first converted cell-wise to a character matrix, then laid out through
/// printStringMatrix's quote-free left-adjusted lattice.
fn format_list_matrix(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    items: &[ValueId],
    dim: &[i32],
) -> Option<String> {
    if dim.len() != 2 || dim.iter().any(|d| *d < 0) {
        return None;
    }
    let nrow = dim[0] as usize;
    let ncol = dim[1] as usize;
    if nrow.checked_mul(ncol) != Some(items.len()) {
        return None;
    }
    if nrow == 0 && ncol == 0 {
        return Some("<0 x 0 matrix>\n".to_string());
    }
    let cells: Vec<String> = items
        .iter()
        .map(|item| format_list_array_cell(heap, interner, *item))
        .collect();
    let (dn, _) = dimnames_full(heap, interner, value, 2);
    let row_names = dn.first().and_then(|x| x.as_deref());
    let col_names = dn.get(1).and_then(|x| x.as_deref());
    let row_labels: Vec<String> = (0..nrow)
        .map(|i| {
            row_names
                .and_then(|names| names.get(i))
                .map(|name| escape_print_string(name, false))
                .unwrap_or_else(|| format!("[{},]", i + 1))
        })
        .collect();
    let headers: Vec<String> = (0..ncol)
        .map(|j| {
            col_names
                .and_then(|names| names.get(j))
                .map(|name| escape_print_string(name, false))
                .unwrap_or_else(|| format!("[,{}]", j + 1))
        })
        .collect();
    let rlabw = if row_names.is_some() {
        row_labels
            .iter()
            .map(|label| display_width(label))
            .max()
            .unwrap_or(0)
    } else {
        index_width(nrow + 1) + 3
    };
    let widths: Vec<usize> = (0..ncol)
        .map(|j| {
            let data = (0..nrow)
                .map(|i| display_width(&cells[i + j * nrow]))
                .max()
                .unwrap_or(0);
            data.max(display_width(&headers[j]))
        })
        .collect();
    let mut out = String::new();
    out.push_str(&" ".repeat(rlabw));
    for j in 0..ncol {
        out.push(' ');
        out.push_str(&headers[j]);
        out.push_str(&" ".repeat(widths[j].saturating_sub(display_width(&headers[j]))));
    }
    for i in 0..nrow {
        out.push('\n');
        let label = &row_labels[i];
        if row_names.is_some() {
            out.push_str(label);
            out.push_str(&" ".repeat(rlabw.saturating_sub(display_width(label))));
        } else {
            out.push_str(&" ".repeat(rlabw.saturating_sub(display_width(label))));
            out.push_str(label);
        }
        for j in 0..ncol {
            let cell = &cells[i + j * nrow];
            out.push(' ');
            out.push_str(cell);
            out.push_str(&" ".repeat(widths[j].saturating_sub(display_width(cell))));
        }
    }
    // format_value's matrix convention carries no final newline; the
    // printer supplies exactly one exactly as printarray.c does.
    Some(out)
}

/// GNU's recursive list-print lattice exactly — nested list elements
/// print their components under the combined header path, `$name` for
/// named entries and `[[i]]` for positional ones exactly as
/// print.default arranges.
fn format_list_items(
    heap: &Heap,
    interner: &SymbolInterner,
    items: &[ValueId],
    names: Option<&[String]>,
    prefix: &str,
    out: &mut String,
) {
    for (i, item) in items.iter().enumerate() {
        // GNU's print.c VECSXP lattice exactly: an empty or absent name
        // falls back to the positional [[i]] header; a missing-string name
        // prints $<NA> distinguishing character NA from the "NA" string;
        // every other name quotes through the syntactic-name rule — bare
        // when valid, backticked when not, each path component independent
        // exactly as the nested-tag recursion arranges.
        // GNU's TAGBUFLEN (= 256) overflow truncation (print.c:583-608):
        // once `taglen + component_width > TAGBUFLEN`, append `$...` if
        // `taglen <= TAGBUFLEN`, otherwise keep `prefix` unchanged. Note
        // GNU's `IndexWidth(i)` (printutils.c:1084) is
        // `(int)(log10((double)i + 0.5) + 1)` which yields 0 for `i == 0`.
        const TAGBUFLEN: usize = 256;
        let taglen = prefix.len();
        let name = names.and_then(|v| v.get(i)).filter(|n| !n.is_empty());
        let header = match name {
            Some(n) => {
                if taglen + n.len() > TAGBUFLEN {
                    if taglen <= TAGBUFLEN {
                        format!("{prefix}$...")
                    } else {
                        prefix.to_string()
                    }
                } else if string_is_na(n) {
                    format!("{prefix}$<NA>")
                } else {
                    format!("{prefix}${}", deparse_name(n))
                }
            }
            None => {
                let index_width = ((i as f64 + 0.5).log10() + 1.0) as usize;
                if taglen + index_width > TAGBUFLEN {
                    if taglen <= TAGBUFLEN {
                        format!("{prefix}$...")
                    } else {
                        prefix.to_string()
                    }
                } else {
                    format!("{prefix}[[{}]]", i + 1)
                }
            }
        };
        out.push_str(&header);
        out.push('\n');
        // Nested plain lists recurse into the combined-header lattice
        // exactly as GNU; classed lists print through their own surface.
        let nested_plain = match heap.object(*item) {
            Some(RObject::List(inner))
                if !inner.is_empty()
                    && crate::attrib::get_attrib(heap, interner, *item, "class").is_none() =>
            {
                Some(inner.clone())
            }
            _ => None,
        };
        match nested_plain {
            Some(inner) => {
                let inner_names = crate::attrib::get_attrib(heap, interner, *item, "names")
                    .and_then(|id| match heap.object(id) {
                        Some(RObject::String(values)) => Some(
                            values
                                .iter()
                                .map(|v| interner.string_text(*v).to_string())
                                .collect::<Vec<String>>(),
                        ),
                        _ => None,
                    });
                format_list_items(heap, interner, &inner, inner_names.as_deref(), &header, out);
                // GNU's PrintGenericVector arrangement exactly — a nested
                // list's own attribute blocks follow its components, the
                // tagbuf reset rule inside dropping the list path. The
                // components already end with their separator blank; the
                // attribute block's leading newline reinstates exactly
                // that blank, so one trailing newline drops here.
                let attr_blocks =
                    format_attribute_blocks_in_context(heap, interner, *item, &header);
                if !attr_blocks.is_empty() && out.ends_with('\n') {
                    out.pop();
                }
                out.push_str(&attr_blocks);
                // GNU's group separator exactly — a nested list's own
                // blank line following its components. printList's
                // trailing newline after printAttributes arranges one
                // further line end when attribute blocks closed the
                // object, their value text carrying no newline of its
                // own.
                out.push('\n');
                if !attr_blocks.is_empty() {
                    out.push('\n');
                }
            }
            None => {
                out.push_str(&format_value_in_context(heap, interner, *item, &header));
                out.push_str("\n\n");
            }
        }
    }
}

// PrintLanguage uses DEFAULTDEPARSE. Only explicit deparse() includes
// showAttributes, which would wrap evaluated arguments in structure().
const PRINT_LANGUAGE: u32 = KEEPINTEGER | KEEPNA | NICE_NAMES;

fn printed_language(heap: &Heap, names: &SymbolInterner, value: ValueId) -> String {
    let cutoff = numeric_option(heap, "deparse.cutoff")
        .map(|n| n as usize)
        .filter(|n| (20..=500).contains(n))
        .unwrap_or(60);
    let flat = super::deparse::deparse_with_width_control(
        heap,
        names,
        value,
        true,
        cutoff,
        PRINT_LANGUAGE,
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
fn format_value_in_context(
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
    // lattice from an empty context exactly as do_printdefault's tagbuf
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
    // lattice: the formals prototype out of base's .ArgsEnv (then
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
            Some(id) => crate::attrib::string_vec_pub(heap, interner, id),
            None => Vec::new(),
        };
        if classes.iter().any(|c| c == "condition") {
            let field = |name: &str| -> Option<ValueId> {
                let names_id = crate::attrib::get_attrib(heap, interner, value, "names")?;
                let names = crate::attrib::string_vec_pub(heap, interner, names_id);
                let index = names.iter().position(|n| n == name)?;
                match heap.object(value) {
                    Some(RObject::List(items)) => items.get(index).copied(),
                    _ => None,
                }
            };
            let message = field("message")
                .and_then(|id| match heap.object(id) {
                    Some(RObject::String(vals)) if !vals.is_empty() => {
                        Some(interner.string_text(vals[0]).to_string())
                    }
                    _ => None,
                })
                .unwrap_or_default();
            let call_clause = match field("call") {
                Some(id)
                    if id != ValueId::NIL && !matches!(heap.object(id), Some(RObject::Nil)) =>
                {
                    format!(" in {}", deparse(heap, interner, id))
                }
                _ => String::new(),
            };
            let class = classes
                .first()
                .cloned()
                .unwrap_or_else(|| "condition".to_string());
            return format!("<{}{}: {}>", class, call_clause, message);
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
        let headers: Vec<String> = match crate::attrib::get_attrib(heap, interner, value, "names") {
            Some(n) => crate::attrib::string_vec_pub(heap, interner, n),
            None => Vec::new(),
        };
        // Numeric cells format as a uniform-decimal group exactly as GNU's
        // zapsmall-printed statistics; a trailing NAs count stays integer,
        // and character-valued cells (the logical mode row) pass through.
        let cells: Vec<String> = match object {
            RObject::Real(vals) => {
                let stat_len = if headers.last().map(|h| h == "NAs").unwrap_or(false) {
                    vals.len().saturating_sub(1)
                } else {
                    vals.len()
                };
                let stats = &vals[..stat_len.min(vals.len())];
                // Decimals needed: the maximum minimal decimal count across
                // finite statistics, trailing zeros trimmed per value.
                let decimals_needed = |v: f64, digits: usize| -> usize {
                    for d in 0..digits {
                        if (v * 10f64.powi(d as i32)).fract().abs() < 1e-9 {
                            return d;
                        }
                    }
                    digits
                };
                let max_decimals = stats
                    .iter()
                    .filter(|v| v.is_finite())
                    .map(|v| decimals_needed(*v, 4))
                    .max()
                    .unwrap_or(0);
                let mut out: Vec<String> = stats
                    .iter()
                    .map(|v| {
                        if v.is_nan() {
                            if crate::object::is_na_real(*v) {
                                "NA".to_string()
                            } else {
                                "NaN".to_string()
                            }
                        } else if v.is_infinite() {
                            if *v > 0.0 {
                                "Inf".to_string()
                            } else {
                                "-Inf".to_string()
                            }
                        } else {
                            format!("{:.*}", max_decimals, v)
                        }
                    })
                    .collect();
                for v in &vals[stat_len.min(vals.len())..] {
                    out.push(if v.is_nan() {
                        "NA".to_string()
                    } else {
                        format!("{}", *v as i64)
                    });
                }
                out
            }
            RObject::Integer(vals) => vals
                .iter()
                .map(|v| {
                    if *v == crate::object::NA_INTEGER {
                        "NA".to_string()
                    } else {
                        v.to_string()
                    }
                })
                .collect(),
            RObject::String(vals) => vals
                .iter()
                .map(|v| interner.string_text(*v).to_string())
                .collect(),
            _ => Vec::new(),
        };
        let width = headers
            .iter()
            .chain(cells.iter())
            .map(|s| s.len())
            .max()
            .unwrap_or(0);
        let header_row: Vec<String> = headers
            .iter()
            .map(|h| format!("{:>width$}", h, width = width))
            .collect();
        let value_row: Vec<String> = cells
            .iter()
            .map(|c| format!("{:>width$}", c, width = width))
            .collect();
        return format!("{}\n{}", header_row.join(" "), value_row.join(" "));
    }
    // POSIXct printing: classed epoch seconds display as quoted datetimes
    // carrying the tzone suffix exactly as print.POSIXct.
    if !class_blind
        && matches!(object, RObject::Real(_) | RObject::Integer(_))
        && crate::attrib::is_posixct_classed(heap, interner, value)
    {
        let secs: Vec<f64> = match object {
            RObject::Real(vals) => vals.clone(),
            RObject::Integer(vals) => vals
                .iter()
                .map(|&v| {
                    if v == crate::object::NA_INTEGER {
                        f64::from_bits(crate::object::NA_REAL_BITS)
                    } else {
                        v as f64
                    }
                })
                .collect(),
            _ => Vec::new(),
        };
        if secs.is_empty() {
            return "POSIXct of length 0".to_string();
        }
        let tz = crate::attrib::get_attrib(heap, interner, value, "tzone")
            .and_then(|id| match heap.object(id) {
                Some(RObject::String(vals)) if !vals.is_empty() => {
                    Some(interner.string_text(vals[0]).to_string())
                }
                _ => None,
            })
            .unwrap_or_else(|| "UTC".to_string());
        // GNU drops the time component only when every finite element is
        // exactly midnight — a single non-midnight renders all times
        // exactly as format.POSIXct's collective omission rule.
        let all_midnight = secs
            .iter()
            .filter(|s| s.is_finite())
            .all(|&s| (s as i64).rem_euclid(86400) == 0);
        let elements: Vec<String> = secs
            .iter()
            .map(|&s| {
                if s.is_nan() {
                    "NA".to_string()
                } else {
                    let full = crate::civil::format_iso_datetime(s as i64);
                    let rendered = if all_midnight && full.ends_with(" 00:00:00") {
                        full[..10].to_string()
                    } else {
                        full
                    };
                    format!("\"{} {}\"", rendered, tz)
                }
            })
            .collect();
        let width = elements.iter().map(|e| e.len()).max().unwrap_or(0);
        let mut out = String::from("[1]");
        for element in &elements {
            out.push(' ');
            out.push_str(&" ".repeat(width.saturating_sub(element.len())));
            out.push_str(element);
        }
        return out;
    }
    // Date printing: classed day counts display as quoted ISO strings
    // exactly as print.Date — a character-vector rendering of the civil
    // dates.
    if !class_blind
        && matches!(object, RObject::Real(_) | RObject::Integer(_))
        && crate::attrib::is_date_classed(heap, interner, value)
    {
        let days: Vec<f64> = match object {
            RObject::Real(vals) => vals.clone(),
            RObject::Integer(vals) => vals
                .iter()
                .map(|&v| {
                    if v == crate::object::NA_INTEGER {
                        f64::from_bits(crate::object::NA_REAL_BITS)
                    } else {
                        v as f64
                    }
                })
                .collect(),
            _ => Vec::new(),
        };
        let elements: Vec<String> = days
            .iter()
            .map(|&d| {
                if d.is_nan() {
                    "NA".to_string()
                } else {
                    format!("\"{}\"", crate::civil::format_iso(d as i64))
                }
            })
            .collect();
        if elements.is_empty() {
            return "Date of length 0".to_string();
        }
        let width = elements.iter().map(|e| e.len()).max().unwrap_or(0);
        let mut out = String::from("[1]");
        for element in &elements {
            out.push(' ');
            out.push_str(&" ".repeat(width.saturating_sub(element.len())));
            out.push_str(element);
        }
        return out;
    }
    // difftime printing: the unclassed numeric prints inside the "Time
    // difference of N units" phrasing exactly as print.difftime.
    if !class_blind
        && matches!(object, RObject::Real(_) | RObject::Integer(_))
        && is_difftime(heap, interner, value)
    {
        let nums: Vec<f64> = match object {
            RObject::Real(vals) => vals.clone(),
            RObject::Integer(vals) => vals.iter().map(|&v| v as f64).collect(),
            _ => Vec::new(),
        };
        let first = nums.first().copied().unwrap_or(0.0);
        let unit = crate::attrib::get_attrib(heap, interner, value, "units")
            .and_then(|id| match heap.object(id) {
                Some(RObject::String(vals)) if !vals.is_empty() => {
                    Some(interner.string_text(vals[0]).to_string())
                }
                _ => None,
            })
            .unwrap_or_else(|| "days".to_string());
        let amount = if first.fract() == 0.0 && !first.is_nan() {
            format!("{}", first as i64)
        } else {
            format_real(first)
        };
        return format!("Time difference of {amount} {unit}");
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
            // GNU's trailing lattice exactly — element blocks end with
            // their blank line; exactly one trailing newline drops here
            // since the print lattice supplies the final one.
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
            // formatting through the same recursive PrintValueRec lattice.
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
        // the same recursive tagbuf lattice as every other object.
        let attrs = format_attribute_blocks_in_context(heap, interner, value, tag_context);
        if attrs.is_empty() {
            return base;
        }
        return format!("{base}{attrs}");
    }
    // Arrays and matrices lay out through GNU's printarray.c lattice:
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
    // GNU right-justifies every element to the widest element text so the
    // columnar reading holds — NA padding is the visible consequence.
    // Real vectors share one decimal count across all elements — GNU's
    // format.c uniformity rule: the maximum decimals any fixed-window
    // element needs applies to all, so 100.5 drags 200 into 200.0.
    let uniform_decimals: Option<usize> = match object {
        RObject::Real(values) => {
            let mut max_dec = 0usize;
            let mut all_fixed = true;
            for v in values.iter() {
                if v.is_nan() || v.is_infinite() {
                    continue;
                }
                match decimals_used(*v) {
                    Some(d) => max_dec = max_dec.max(d),
                    None => {
                        all_fixed = false;
                        break;
                    }
                }
            }
            if all_fixed && max_dec > 0 {
                Some(max_dec)
            } else {
                None
            }
        }
        _ => None,
    };
    // GNU's digits option exactly as print.c: options(digits) pins the
    // significant digits of every real and complex print, clamped into
    // the 1..22 range, defaulting 7.
    let print_digits: i32 = heap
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
    let print_gap: usize = heap
        .eval
        .options
        .iter()
        .find(|(name, _)| name == "print.gap")
        .and_then(|(_, id)| match heap.object(*id) {
            Some(RObject::Real(vals)) => vals.first().copied(),
            Some(RObject::Integer(vals)) => vals.first().map(|v| *v as f64),
            _ => None,
        })
        .map(|v| v.max(0.0) as usize)
        .unwrap_or(1);
    let print_quote: bool = heap
        .eval
        .options
        .iter()
        .find(|(name, _)| name == "print.quote")
        .and_then(|(_, id)| match heap.object(*id) {
            Some(RObject::Logical(vals)) => vals.first().map(|v| *v != 0 && *v != NA_INTEGER),
            _ => None,
        })
        .unwrap_or(true);
    // GNU's max.print lattice exactly: vectors print at most max entries,
    // except that length max+1 still prints in full — the omission message
    // exists only when at least two entries would disappear.
    let max_print = numeric_option(heap, "max.print")
        .filter(|v| v.is_finite() && *v >= 0.0)
        .map(|v| v as usize)
        .unwrap_or(99999);
    let n_print = if length <= max_print.saturating_add(1) {
        length
    } else {
        max_print
    };
    let na_override = string_option(heap, interner, "na.print");
    let na_text = na_override.as_deref().unwrap_or("NA");
    let mut string_widths = Vec::new();
    let mut string_encoded_widths = Vec::new();
    let elements: Vec<String> = match object {
        // GNU's printvector discipline exactly: real vectors format
        // through one uniform (width, decimals, scientific) triple
        // computed across the printed vector — fixed notation keeping its
        // trailing zeros, the width comparison deciding scientific.
        RObject::Real(values) => {
            let printed = &values[..n_print.min(values.len())];
            let (w, d, e) = format_real_params_d(printed, print_digits);
            printed
                .iter()
                .map(|&v| {
                    if crate::object::is_na_real(v) {
                        na_text.to_string()
                    } else {
                        encode_real(v, w, d, e).trim_start().to_string()
                    }
                })
                .collect()
        }
        // GNU's formatComplex exactly: two independent formatReal passes —
        // the real parts as one vector, the imaginary magnitudes as
        // another — the sign printing explicitly between them.
        RObject::Complex(values) => {
            let printed = &values[..n_print.min(values.len())];
            let finite: Vec<&crate::object::RComplex> = printed
                .iter()
                .filter(|z| !crate::object::is_na_real(z.r) && !crate::object::is_na_real(z.i))
                .collect();
            let re_parts: Vec<f64> = finite.iter().map(|z| z.r).collect();
            let im_parts: Vec<f64> = finite.iter().map(|z| z.i.abs()).collect();
            let (wr, dr, er) = format_real_params_d(&re_parts, print_digits);
            let (wi, di, ei) = format_real_params_d(&im_parts, print_digits);
            printed
                .iter()
                .map(|z| {
                    if crate::object::is_na_real(z.r) || crate::object::is_na_real(z.i) {
                        na_text.to_string()
                    } else {
                        let re_text = encode_real(z.r, wr, dr, er);
                        let im_text = encode_real(z.i.abs(), wi, di, ei);
                        let sign = if z.i < 0.0 { "-" } else { "+" };
                        format!("{}{}{}i", re_text, sign, im_text)
                    }
                })
                .collect()
        }
        RObject::String(values) => values
            .iter()
            .take(n_print)
            .map(|&id| {
                let (text, width) = match &na_override {
                    Some(custom) if string_is_na(interner.string_text(id)) => {
                        (custom.clone(), display_width(custom))
                    }
                    _ => encode_character_field(
                        interner,
                        id,
                        print_quote.then_some('"'),
                        heap.io.native_encoding,
                    ),
                };
                string_encoded_widths.push(width);
                string_widths.push(if string_is_na(interner.string_text(id)) {
                    width
                } else {
                    character_format_width(
                        interner,
                        id,
                        print_quote.then_some('"'),
                        heap.io.native_encoding,
                    )
                });
                text
            })
            .collect(),
        _ => (0..n_print)
            .map(|i| {
                if let (Some(dec), RObject::Real(values)) = (uniform_decimals, object) {
                    let v = values[i];
                    if crate::object::is_na_real(v) {
                        na_text.to_string()
                    } else if v.is_nan() || v.is_infinite() {
                        format_real(v)
                    } else {
                        fixed_exact(v, dec)
                    }
                } else {
                    match object {
                        RObject::Integer(values) => {
                            let v = values[i];
                            if v == NA_INTEGER {
                                na_text.to_string()
                            } else {
                                v.to_string()
                            }
                        }
                        RObject::Logical(values) => {
                            let v = values[i];
                            if v == NA_INTEGER {
                                na_text.to_string()
                            } else if v != 0 {
                                "TRUE".to_string()
                            } else {
                                "FALSE".to_string()
                            }
                        }
                        _ => format_element(heap, interner, object, i),
                    }
                }
            })
            .collect(),
    };
    let element_width = |index: usize| {
        string_widths
            .get(index)
            .copied()
            .unwrap_or_else(|| display_width(&elements[index]))
    };
    let width = (0..elements.len()).map(element_width).max().unwrap_or(0);
    // GNU named-vector layout: the names print as a header row over the
    // values, each column right-justified to the wider of name and value,
    // with no [1] tags — the two-row reading is the tell.
    let names_id = crate::attrib::get_attrib(heap, interner, value, "names");
    let names_vec: Option<Vec<String>> = names_id.and_then(|id| match heap.object(id) {
        Some(RObject::String(values)) if values.len() == length => Some(
            values
                .iter()
                .map(|v| interner.string_text(*v).to_string())
                .collect(),
        ),
        _ => None,
    });
    let width_opt = numeric_option(heap, "width")
        .filter(|v| v.is_finite() && *v >= 1.0)
        .map(|v| v as usize)
        .unwrap_or(80);
    let mut out = String::new();
    match names_vec {
        Some(names) => {
            // GNU's printNamedVector: one uniform width across every name
            // and value, each cell right-justified and followed by print.gap.
            let encoded_names: Vec<String> = names
                .iter()
                .take(n_print)
                .map(|name| escape_print_string(name, false))
                .collect();
            let uniform = width.max(
                encoded_names
                    .iter()
                    .map(|name| display_width(name))
                    .max()
                    .unwrap_or(0),
            );
            let nperline = (width_opt / (uniform + print_gap).max(1)).max(1);
            let mut pos = 0usize;
            let mut first_band = true;
            while pos < n_print {
                if !first_band {
                    out.push('\n');
                }
                first_band = false;
                let end = (pos + nperline).min(n_print);
                for name in &encoded_names[pos..end] {
                    out.push_str(&" ".repeat(uniform.saturating_sub(display_width(name))));
                    out.push_str(name);
                    out.push_str(&" ".repeat(print_gap));
                }
                out.push('\n');
                for (i, element) in elements.iter().enumerate().take(end).skip(pos) {
                    if let RObject::Complex(values) = object {
                        // Complex values use component widths, with the
                        // name width applied to missing values only.
                        if i != pos {
                            out.push_str(&" ".repeat(print_gap));
                        }
                        let z = values[i];
                        if crate::object::is_na_real(z.r) || crate::object::is_na_real(z.i) {
                            out.push_str(&" ".repeat(uniform.saturating_sub(element_width(i))));
                        }
                        out.push_str(element);
                    } else {
                        let encoded_width = string_encoded_widths
                            .get(i)
                            .copied()
                            .unwrap_or_else(|| display_width(element));
                        out.push_str(&" ".repeat(uniform.saturating_sub(encoded_width)));
                        out.push_str(element);
                        out.push_str(&" ".repeat(print_gap));
                    }
                }
                pos = end;
            }
        }
        None => {
            let is_string = matches!(object, RObject::String(_));
            // GNU's printvector width lattice exactly: line width is
            // measured as printing proceeds rather than pre-divided, the
            // line-start label occupying IndexWidth(n)+2 columns.
            let labwidth = if n_print == 0 {
                4
            } else {
                index_width(n_print) + 2
            };
            let mut line_width = labwidth;
            let label = format!("[{}]", 1);
            out.push_str(&" ".repeat(labwidth.saturating_sub(label.len())));
            out.push_str(&label);
            for (i, element) in elements.iter().enumerate() {
                let increment = width + print_gap;
                let breaks = i > 0 && line_width + increment > width_opt;
                if breaks {
                    out.push('\n');
                    let label = format!("[{}]", i + 1);
                    out.push_str(&" ".repeat(labwidth.saturating_sub(label.len())));
                    out.push_str(&label);
                    line_width = labwidth;
                }
                out.push_str(&" ".repeat(print_gap));
                if is_string {
                    // Character vectors print left-adjusted by default, the
                    // terminal padding contributing to the measured width.
                    out.push_str(element);
                    let encoded_width = string_encoded_widths
                        .get(i)
                        .copied()
                        .unwrap_or_else(|| display_width(element));
                    out.push_str(&" ".repeat(width.saturating_sub(encoded_width)));
                } else {
                    out.push_str(&" ".repeat(width.saturating_sub(element_width(i))));
                    out.push_str(element);
                }
                line_width += increment;
            }
        }
    }
    if n_print < length {
        out.push_str(&format!(
            "\n [ reached 'max' / getOption(\"max.print\") -- omitted {} entries ]",
            length - n_print
        ));
    }
    // GNU attribute blocks: every attribute the layout itself did not
    // consume prints as attr(,"name") followed by its own formatted body.
    out.push_str(&format_attribute_blocks_in_context(
        heap,
        interner,
        value,
        tag_context,
    ));
    out
}

/// The trailing attr(,) blocks of a printed object — the attribute chain in
/// order, skipping the attributes the value layout consumes structurally
/// (names/dim/dimnames, and class/levels on factors).
fn format_attribute_blocks(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> String {
    format_attribute_blocks_in_context(heap, interner, value, "")
}

/// GNU print.c's recursive attribute lattice under one tagbuf context.
/// Attribute names concatenate when the inherited context is itself an
/// attribute — `attr(,"foo")attr(,"bar")` — while attributes reached
/// through a list element discard that list path exactly as
/// printAttributes' non-`)` reset arranges.
fn format_attribute_blocks_in_context(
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

/// The dim attribute of an object as integer extents, when present.
/// Print options which change array and matrix rendering. `right` follows
/// GNU's print.default argument for two-dimensional character matrices;
/// higher-dimensional slices use the hard-coded left adjustment inside
/// GNU's printArray exactly as printarray.c arranges.
#[derive(Clone, Copy)]
pub struct ArrayPrintOptions {
    pub digits: i32,
    pub quote: bool,
    pub right: bool,
    pub gap: usize,
}

impl Default for ArrayPrintOptions {
    fn default() -> Self {
        Self {
            digits: 7,
            quote: true,
            right: false,
            gap: 1,
        }
    }
}

fn index_width(n: usize) -> usize {
    (((n as f64) + 0.5).log10() + 1.0) as usize
}

fn string_is_na(text: &str) -> bool {
    text == "\0NA"
}

/// One string option's first element — the temporary print controls share
/// the session option store exactly as GNU's R_PrintData initialization
/// and print.default override lattice arrange.
fn string_option(heap: &Heap, interner: &SymbolInterner, name: &str) -> Option<String> {
    heap.eval
        .options
        .iter()
        .find(|(key, _)| key == name)
        .and_then(|(_, id)| match heap.object(*id) {
            Some(RObject::String(values)) => values.first().copied(),
            _ => None,
        })
        .map(|v| interner.string_text(v).to_string())
}

fn logical_option(heap: &Heap, name: &str) -> bool {
    heap.eval
        .options
        .iter()
        .find(|(key, _)| key == name)
        .and_then(|(_, id)| match heap.object(*id) {
            Some(RObject::Logical(values)) | Some(RObject::Integer(values)) => {
                values.first().copied()
            }
            _ => None,
        })
        .map(|v| v != 0 && v != NA_INTEGER)
        .unwrap_or(false)
}

fn numeric_option(heap: &Heap, name: &str) -> Option<f64> {
    heap.eval
        .options
        .iter()
        .find(|(key, _)| key == name)
        .and_then(|(_, id)| match heap.object(*id) {
            Some(RObject::Real(values)) => values.first().copied(),
            Some(RObject::Integer(values)) => values.first().map(|v| *v as f64),
            _ => None,
        })
}

fn escape_print_string(text: &str, quote: bool) -> String {
    escape_character_text(text, quote.then_some('"'))
}

fn escape_character_text(text: &str, quote: Option<char>) -> String {
    if string_is_na(text) {
        return if quote.is_some() { "NA" } else { "<NA>" }.to_string();
    }
    let mut escaped = String::with_capacity(text.len());
    if let Some(quote) = quote {
        escaped.push(quote);
    }
    for ch in text.chars() {
        push_escaped_character(&mut escaped, ch, quote);
    }
    if let Some(quote) = quote {
        escaped.push(quote);
    }
    escaped
}

fn push_escaped_character(body: &mut impl std::fmt::Write, ch: char, quote: Option<char>) {
    match ch {
        '\\' => body.write_str("\\\\").unwrap(),
        '\n' => body.write_str("\\n").unwrap(),
        '\t' => body.write_str("\\t").unwrap(),
        '\r' => body.write_str("\\r").unwrap(),
        '\0' => body.write_str("\\0").unwrap(),
        '\x07' => body.write_str("\\a").unwrap(),
        '\x08' => body.write_str("\\b").unwrap(),
        '\x0b' => body.write_str("\\v").unwrap(),
        '\x0c' => body.write_str("\\f").unwrap(),
        c if c.is_ascii_control() => write!(body, "\\{:03o}", c as u32).unwrap(),
        c => {
            if Some(c) == quote {
                body.write_char('\\').unwrap();
            }
            body.write_char(c).unwrap();
        }
    }
}

/// Strict UTF-8 unit decode for the byte-wise print lattice — the same
/// validation the converter arranges, rejecting overlongs, surrogates,
/// out-of-range values, and truncation.
fn decode_utf8_unit_print(bytes: &[u8], pos: usize) -> Option<(u32, usize)> {
    decode_utf8_unit_strict(bytes, pos)
}

/// Bytes encoding's printable projection exactly as EncodeString arranges:
/// every byte outside printable ASCII first becomes the four ASCII bytes of
/// its `\xhh` spelling. Print escaping then doubles the introduced backslash
/// when the field is quoted — the intentionally visible bytes marker.
fn bytes_print_projection(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    for &byte in bytes {
        if (0x20..0x80).contains(&byte) {
            out.push(byte);
        } else {
            out.extend_from_slice(format!("\\x{byte:02x}").as_bytes());
        }
    }
    out
}

/// The printable half of GNU's internal wide-character classification for
/// the scalars the print lattice can encounter. The complete table is large;
/// the decisive nonprintable surface outside the Unicode-character database
/// ranges is the control and separator lattice: C0/C1 controls, line and
/// paragraph separators, and the noncharacter terminal scalars. Format
/// characters such as U+200B and private-use scalars print literally in
/// GNU's table, so they remain printable here.
fn unicode_scalar_prints(scalar: u32) -> bool {
    !(scalar < 0x20
        || (0x7f..0xa0).contains(&scalar)
        || matches!(scalar, 0x2028 | 0x2029)
        || (scalar & 0xfffe) == 0xfffe)
}

fn push_unicode_escape(body: &mut impl std::fmt::Write, scalar: u32) {
    if scalar > 0xffff {
        write!(body, "\\U{{{:06x}}}", scalar).unwrap();
    } else {
        write!(body, "\\u{:04x}", scalar).unwrap();
    }
}

fn push_native_singlebyte_character(
    body: &mut impl std::fmt::Write,
    byte: u8,
    quote: Option<char>,
    native: NativeEncoding,
) {
    if byte < 0x80 {
        push_escaped_character(body, char::from(byte), quote);
    } else if native == NativeEncoding::Latin1 && byte >= 0xa0 {
        // ISO-8859-1's printable supplement. The pure output lane is UTF-8
        // text internally; keeping the scalar here preserves the character
        // for embedders even though a byte-faithful latin1 terminal lane is
        // outside the current print substrate.
        body.write_char(char::from(byte)).unwrap();
    } else {
        write!(body, "\\{byte:03o}").unwrap();
    }
}

/// Encode already-native bytes exactly as EncodeString arranges: an MBCS
/// locale decodes strict UTF-8 and writes invalid bytes as `\xhh`, while a
/// single-byte locale writes nonprintable high bytes in octal. Printable
/// non-ASCII scalars pass through literally; nonprintable Unicode scalars
/// use GNU's `\u`/`\U{}` escapes.
fn render_native_print_bytes(
    bytes: &[u8],
    native: NativeEncoding,
    quote: Option<char>,
    escape_wide: bool,
) -> String {
    let mut body = String::new();
    if let Some(quote) = quote {
        body.push(quote);
    }
    write_native_print_bytes(&mut body, bytes, native, quote, escape_wide);
    if let Some(quote) = quote {
        body.push(quote);
    }
    body
}

fn write_native_print_bytes(
    body: &mut impl std::fmt::Write,
    bytes: &[u8],
    native: NativeEncoding,
    quote: Option<char>,
    escape_wide: bool,
) {
    match native {
        NativeEncoding::Utf8 => {
            let mut pos = 0usize;
            while pos < bytes.len() {
                if let Some((scalar, len)) = decode_utf8_unit_print(bytes, pos) {
                    if scalar < 0x80 {
                        push_escaped_character(body, char::from(scalar as u8), quote);
                    } else if !escape_wide && unicode_scalar_prints(scalar) {
                        let ch = char::from_u32(scalar).expect("validated UTF-8 scalar");
                        body.write_char(ch).unwrap();
                    } else {
                        push_unicode_escape(body, scalar);
                    }
                    pos += len;
                } else {
                    write!(body, "\\x{:02x}", bytes[pos]).unwrap();
                    pos += 1;
                }
            }
        }
        NativeEncoding::Ascii | NativeEncoding::Latin1 => {
            for &byte in bytes {
                push_native_singlebyte_character(body, byte, quote, native);
            }
        }
    }
}

// Like EncodeElement for a quoted CHARSXP. The sink can count the literal
// before the deparser commits space for it. Each translated piece contains
// whole characters, including for a multibyte native locale.
pub(super) fn write_character_literal(
    body: &mut impl std::fmt::Write,
    interner: &SymbolInterner,
    id: InternedStr,
    native: NativeEncoding,
) {
    let bytes = interner.string_bytes(id);
    let mark = interner.enc_mark(id);
    body.write_char('"').unwrap();
    if mark == EncMark::Bytes {
        // EncodeString projects high bytes and controls through \xhh first,
        // then escapes the introduced backslashes. Its quoted byte count
        // also includes one trailing NUL for each embedded double quote.
        let mut extra = 0;
        for &byte in bytes {
            if (0x20..0x80).contains(&byte) {
                push_escaped_character(body, char::from(byte), Some('"'));
                extra += usize::from(byte == b'"');
            } else {
                write!(body, "\\\\x{byte:02x}").unwrap();
            }
        }
        for _ in 0..extra {
            body.write_str("\\0").unwrap();
        }
    } else {
        crate::locale::visit_native_bytes(bytes, mark, native, |piece| {
            write_native_print_bytes(body, piece, native, Some('"'), false);
            true
        })
        .expect("byte-marked input was handled separately");
    }
    body.write_char('"').unwrap();
}

/// Encode a character field and measure it in display columns. This is the
/// print-time composition of GNU's `translateChar` and `EncodeString`:
/// marked input first crosses into the session's native encoding, bytes
/// input projects through visible `\xhh` spellings, and unmarked native
/// input reaches the locale-sensitive byte renderer unchanged.
pub fn encode_character_field(
    interner: &SymbolInterner,
    id: InternedStr,
    quote: Option<char>,
    native: NativeEncoding,
) -> (String, usize) {
    if string_is_na(interner.string_text(id)) {
        let body = escape_character_text(interner.string_text(id), quote);
        let width = display_width(&body);
        return (body, width);
    }
    let mark = interner.enc_mark(id);
    let original = interner.string_bytes(id);
    let native_bytes = if mark == EncMark::Bytes {
        bytes_print_projection(original)
    } else {
        translate_char_to_native(original, mark, native).unwrap_or_else(|_| original.to_vec())
    };
    let body = render_native_print_bytes(&native_bytes, native, quote, false);
    let width = if mark == EncMark::Utf8 && native == NativeEncoding::Utf8 {
        // In a UTF-8 locale no translation occurs for UTF-8-marked input,
        // and GNU measures the original bytes with its historical UTF-8
        // decoder rather than the strict renderer's byte-wise lattice.
        marked_utf8_width(original, quote, native, false)
    } else {
        display_width(&body)
    };
    (body, width)
}

/// encodeString returns character data rather than printing to a device.
/// UTF-8-marked strings keep their bytes and bypass native translation.
/// The second width is for Rstrlen's automatic field size, which can
/// differ from the padding applied to NA and byte-marked elements.
pub fn encode_string_field(
    interner: &SymbolInterner,
    id: InternedStr,
    quote: Option<char>,
    native: NativeEncoding,
) -> (String, usize, usize) {
    let quotes = usize::from(quote.is_some()) * 2;
    let bytes = interner.string_bytes(id);
    let mark = interner.enc_mark(id);
    if mark == EncMark::Utf8 {
        let escape_wide =
            cfg!(all(target_os = "linux", target_env = "gnu")) && native == NativeEncoding::Ascii;
        let text = render_native_print_bytes(bytes, NativeEncoding::Utf8, quote, escape_wide);
        let width = marked_utf8_width(bytes, quote, native, true);
        return (text, width, width);
    }
    let (text, width) = encode_character_field(interner, id, quote, native);
    if bytes == b"\0NA" {
        return (text, width, 2 + quotes);
    }
    if mark == EncMark::Bytes {
        // Rstrlen counts the initial byte projection, before escaping its
        // backslashes. EncodeString also counts embedded double quotes.
        let measured = quotes
            + bytes
                .iter()
                .map(|&b| if (0x20..0x80).contains(&b) { 1 } else { 4 })
                .sum::<usize>();
        let extra = if quote.is_some() {
            bytes.iter().filter(|&&b| b == b'"').count()
        } else {
            0
        };
        return (text, measured + extra, measured);
    }
    (text, width, width)
}

/// The field-measurement half of GNU's character-vector layout. `formatString`
/// measures UTF-8-marked elements through `Rstrlen` before print translation,
/// so the original scalar widths decide the uniform field even when native
/// translation later renders longer `<U+....>` substitutions. Other encodings
/// measure through the same native rendering `EncodeString` pads against.
pub fn character_format_width(
    interner: &SymbolInterner,
    id: InternedStr,
    quote: Option<char>,
    native: NativeEncoding,
) -> usize {
    if string_is_na(interner.string_text(id)) {
        return display_width(&escape_character_text(interner.string_text(id), quote));
    }
    if interner.enc_mark(id) == EncMark::Utf8 {
        marked_utf8_width(interner.string_bytes(id), quote, native, false)
    } else {
        encode_character_field(interner, id, quote, native).1
    }
}

fn marked_utf8_width(
    bytes: &[u8],
    quote: Option<char>,
    native: NativeEncoding,
    returned: bool,
) -> usize {
    let mut pos = 0;
    let mut width = usize::from(quote.is_some()) * 2;
    let mut unit = String::new();
    while let Some(&byte) = bytes.get(pos) {
        if let Some((scalar, len)) = decode_utf8_unit_print(bytes, pos) {
            let ch = char::from_u32(scalar).expect("validated UTF-8 scalar");
            // glibc's C locale treats non-ASCII wide characters as
            // unprintable. Rstrlen measures their Unicode escape before
            // translateChar emits its longer native substitution.
            if !ch.is_ascii()
                && ((returned && !unicode_scalar_prints(scalar))
                    || (cfg!(all(target_os = "linux", target_env = "gnu"))
                        && native == NativeEncoding::Ascii))
            {
                width += if scalar <= 0xffff { 6 } else { 10 };
            } else {
                unit.clear();
                push_escaped_character(&mut unit, ch, quote);
                width += display_width(&unit);
            }
            pos += len;
            continue;
        }
        // GNU measures UTF-8-marked fields with its historical decoder.
        // Legacy four-to-six-byte forms can contribute one escape width
        // even though the renderer must write their individual bytes.
        let remaining = &bytes[pos..];
        let len = match byte {
            0xf0..=0xf7
                if remaining.get(1..4).is_some_and(|continuations| {
                    continuations.iter().all(|b| b & 0xc0 == 0x80)
                }) =>
            {
                4
            }
            0xf8..=0xfb if remaining.len() >= 5 => 5,
            0xfc..=0xff if remaining.len() >= 6 => 6,
            _ => 1,
        };
        width += if len == 1 { 4 } else { 10 };
        pos += len;
    }
    width
}

fn dimnames_full(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    ndim: usize,
) -> (Vec<Option<Vec<String>>>, Option<Vec<String>>) {
    let Some(id) = crate::attrib::get_attrib(heap, interner, value, "dimnames") else {
        return (vec![None; ndim], None);
    };
    let items = match heap.object(id) {
        Some(RObject::List(items)) => items.clone(),
        _ => return (vec![None; ndim], None),
    };
    let labels = (0..ndim)
        .map(|idx| {
            let item = items.get(idx)?;
            match heap.object(*item) {
                Some(RObject::String(values)) if !values.is_empty() => Some(
                    values
                        .iter()
                        .map(|v| interner.string_text(*v).to_string())
                        .collect(),
                ),
                _ => None,
            }
        })
        .collect();
    let dnn = crate::attrib::get_attrib(heap, interner, id, "names").and_then(|nid| {
        match heap.object(nid) {
            Some(RObject::String(values)) if !values.is_empty() => Some(
                values
                    .iter()
                    .map(|v| interner.string_text(*v).to_string())
                    .collect(),
            ),
            _ => None,
        }
    });
    (labels, dnn)
}

fn atomic_len_for_print(object: &RObject) -> usize {
    match object {
        RObject::Altrep(provider) => provider.len(),
        RObject::Real(v) => v.len(),
        RObject::Integer(v) => v.len(),
        RObject::Logical(v) => v.len(),
        RObject::String(v) => v.len(),
        RObject::Complex(v) => v.len(),
        RObject::Raw(v) => v.len(),
        _ => 0,
    }
}

type RealColumnParams = (usize, i32);
type ComplexColumnParams = Option<(usize, usize, i32, usize, usize, i32)>;
type ColumnWidthParams = (Vec<usize>, Vec<RealColumnParams>, Vec<ComplexColumnParams>);

#[allow(clippy::too_many_arguments)]
fn column_widths_and_params(
    heap: &Heap,
    interner: &SymbolInterner,
    object: &RObject,
    offset: usize,
    nrow: usize,
    ncol: usize,
    headers: &[String],
    quote: bool,
    gap: usize,
    digits: i32,
) -> ColumnWidthParams {
    let mut widths = Vec::with_capacity(ncol);
    let mut real_params = Vec::with_capacity(ncol);
    let mut complex_params = Vec::with_capacity(ncol);
    for j in 0..ncol {
        let base = offset + j * nrow;
        let mut complex_param = None;
        let (mut data_width, mut decimals, mut scientific) = match object {
            RObject::Real(values) => {
                let end = (base + nrow).min(values.len());
                let slice = if base < end { &values[base..end] } else { &[] };
                let (w, d, e) = format_real_params_d(slice, digits);
                (w, d, e)
            }
            RObject::Integer(values) => {
                let mut w = 1usize;
                for i in 0..nrow {
                    let v = values.get(base + i).copied().unwrap_or(NA_INTEGER);
                    w = w.max(if v == NA_INTEGER {
                        2
                    } else {
                        v.to_string().len()
                    });
                }
                (w, 0, 0)
            }
            RObject::Logical(values) => {
                let mut w = 1usize;
                for i in 0..nrow {
                    let v = values.get(base + i).copied().unwrap_or(NA_INTEGER);
                    w = w.max(if v == NA_INTEGER {
                        2
                    } else if v != 0 {
                        4
                    } else {
                        5
                    });
                }
                (w, 0, 0)
            }
            RObject::Complex(values) => {
                let end = (base + nrow).min(values.len());
                let slice = if base < end { &values[base..end] } else { &[] };
                // GNU printComplexMatrix exactly: formatComplex runs over
                // each matrix column, excluding elements either of whose
                // components carries the low-word NA payload and formatting
                // the real and imaginary-magnitude lanes independently.
                let finite: Vec<&crate::object::RComplex> = slice
                    .iter()
                    .filter(|z| !crate::object::is_na_real(z.r) && !crate::object::is_na_real(z.i))
                    .collect();
                let re_parts: Vec<f64> = finite.iter().map(|z| z.r).collect();
                let im_parts: Vec<f64> = finite.iter().map(|z| z.i.abs()).collect();
                let (wr, dr, er) = format_real_params_d(&re_parts, digits);
                let (wi, di, ei) = format_real_params_d(&im_parts, digits);
                complex_param = Some((wr, dr, er, wi, di, ei));
                (wr + wi + 2, 0, 0)
            }
            RObject::String(values) => {
                let mut w = 0usize;
                for i in 0..nrow {
                    w = w.max(values.get(base + i).map_or(2, |&id| {
                        encode_character_field(
                            interner,
                            id,
                            quote.then_some('"'),
                            heap.io.native_encoding,
                        )
                        .1
                    }));
                }
                (w, 0, 0)
            }
            _ => {
                let mut w = 0usize;
                for i in 0..nrow {
                    w = w.max(format_element(heap, interner, object, base + i).len());
                }
                (w, 0, 0)
            }
        };
        let header_width = headers.get(j).map_or(0, |h| display_width(h));
        if data_width < header_width {
            data_width = header_width;
        }
        // Numeric, logical, raw and complex columns fold print.gap into
        // the width after the header comparison. Character matrices keep
        // the width bare and emit the gap separately — the visible
        // trailing-padding distinction in GNU's printStringMatrix.
        if !matches!(object, RObject::String(_)) {
            data_width += gap;
        }
        widths.push(data_width);
        // Keep the real-format parameters before header-width widening;
        // widening affects only justification, never digit generation.
        if matches!(object, RObject::Real(_)) {
            real_params.push((decimals, scientific));
        } else {
            real_params.push((0, 0));
        }
        complex_params.push(complex_param);
        let _ = &mut decimals;
        let _ = &mut scientific;
    }
    (widths, real_params, complex_params)
}

#[allow(clippy::too_many_arguments)]
fn format_gnu_matrix(
    heap: &Heap,
    interner: &SymbolInterner,
    object: &RObject,
    offset: usize,
    nrow: usize,
    ncol: usize,
    row_names: Option<&[String]>,
    col_names: Option<&[String]>,
    rn: Option<&str>,
    cn: Option<&str>,
    options: ArrayPrintOptions,
) -> String {
    format_gnu_matrix_trunc(
        heap, interner, object, offset, nrow, ncol, row_names, col_names, rn, cn, options, None,
    )
}

/// printMatrix with caller-controlled truncation. `forced` carries
/// printArray's per-slice (rows, columns) budget exactly as the use_nr /
/// use_nc lattice arranges — the matrix-level max.print walk and the
/// omission message both belong to the calling slice loop then, never to
/// the individual matrix.
#[allow(clippy::too_many_arguments)]
fn format_gnu_matrix_trunc(
    heap: &Heap,
    interner: &SymbolInterner,
    object: &RObject,
    offset: usize,
    nrow: usize,
    ncol: usize,
    row_names: Option<&[String]>,
    col_names: Option<&[String]>,
    rn: Option<&str>,
    cn: Option<&str>,
    options: ArrayPrintOptions,
    forced: Option<(usize, usize)>,
) -> String {
    let (rows_shown, cols_shown) = if let Some((rows, cols)) = forced {
        (rows.min(nrow), cols.min(ncol))
    } else {
        let maximum = numeric_option(heap, "max.print")
            .unwrap_or(99999.0)
            .max(0.0) as usize;
        let cols_shown = ncol.min(maximum);
        let mut rows_shown = nrow.min(maximum.checked_div(ncol).unwrap_or(nrow));
        if cols_shown < ncol && nrow > 0 {
            rows_shown = rows_shown.max(1);
        }
        (rows_shown, cols_shown)
    };
    if nrow == 0 && ncol == 0 {
        return "<0 x 0 matrix>\n".to_string();
    }
    let positional_rows = row_names.is_none();
    let positional_cols = col_names.is_none();
    let row_labels: Vec<String> = match row_names {
        Some(names) => (0..nrow)
            .map(|i| {
                names
                    .get(i)
                    .map(|name| escape_print_string(name, false))
                    .unwrap_or_else(|| format!("[{},]", i + 1))
            })
            .collect(),
        None => (0..nrow).map(|i| format!("[{},]", i + 1)).collect(),
    };
    let headers: Vec<String> = match col_names {
        Some(names) => (0..ncol)
            .map(|j| {
                names
                    .get(j)
                    .map(|name| escape_print_string(name, false))
                    .unwrap_or_else(|| format!("[,{}]", j + 1))
            })
            .collect(),
        None => (0..ncol).map(|j| format!("[,{}]", j + 1)).collect(),
    };
    let mut rlabw = if let Some(names) = row_names {
        names
            .iter()
            .take(nrow)
            .map(|s| display_width(&escape_print_string(s, false)))
            .max()
            .unwrap_or(0)
    } else {
        index_width(nrow + 1) + 3
    };
    let mut lbloff = 0usize;
    if let Some(rn_text) = rn {
        let rnw = display_width(rn_text);
        if rnw < rlabw + 2 {
            lbloff = 2;
        } else {
            lbloff = rnw - rlabw;
        }
        rlabw += lbloff;
    }
    let (mut widths, real_params, complex_params) = column_widths_and_params(
        heap,
        interner,
        object,
        offset,
        nrow,
        ncol,
        &headers,
        options.quote,
        options.gap,
        options.digits,
    );
    let is_string = matches!(object, RObject::String(_));
    let missing_text = string_option(heap, interner, "na.print").map(|text| {
        if string_is_na(&text) {
            "NA".to_owned()
        } else {
            text
        }
    });
    let missing = |idx: usize| match object {
        RObject::Integer(v) | RObject::Logical(v) => v[idx] == NA_INTEGER,
        RObject::Real(v) => crate::object::is_na_real(v[idx]),
        RObject::Complex(v) => {
            crate::object::is_na_real(v[idx].r) || crate::object::is_na_real(v[idx].i)
        }
        RObject::String(v) => string_is_na(interner.string_text(v[idx])),
        _ => false,
    };
    if let Some(text) = &missing_text {
        for (j, width) in widths.iter_mut().enumerate() {
            if (0..nrow).any(|i| missing(offset + i + j * nrow)) {
                *width =
                    (*width).max(display_width(text) + if is_string { 0 } else { options.gap });
            }
        }
    }
    let width_limit = numeric_option(heap, "width").unwrap_or(80.0).max(1.0) as usize;
    let column_line_width = |j: usize| widths[j] + if is_string { options.gap } else { 0 };
    let mut blocks: Vec<(usize, usize)> = Vec::new();
    if cols_shown == 0 {
        blocks.push((0, 0));
    } else {
        let mut c_min = 0usize;
        while c_min < cols_shown {
            let mut line_width = rlabw;
            let mut c_max = c_min;
            loop {
                line_width += column_line_width(c_max);
                c_max += 1;
                if c_max >= cols_shown || line_width + column_line_width(c_max) >= width_limit {
                    break;
                }
            }
            blocks.push((c_min, c_max));
            c_min = c_max;
        }
    }
    let mut out = String::new();
    for (c_min, c_max) in blocks {
        if let Some(cn_text) = cn {
            out.push_str(&" ".repeat(rlabw));
            out.push_str(cn_text);
            out.push('\n');
        }
        if let Some(rn_text) = rn {
            out.push_str(rn_text);
            out.push_str(&" ".repeat(rlabw.saturating_sub(display_width(rn_text))));
        } else {
            out.push_str(&" ".repeat(rlabw));
        }
        for j in c_min..c_max {
            let header = &headers[j];
            if is_string {
                out.push_str(&" ".repeat(options.gap));
                let padding = widths[j].saturating_sub(display_width(header));
                if options.right {
                    out.push_str(&" ".repeat(padding));
                    out.push_str(header);
                } else {
                    out.push_str(header);
                    out.push_str(&" ".repeat(padding));
                }
            } else {
                out.push_str(&" ".repeat(widths[j].saturating_sub(display_width(header))));
                out.push_str(header);
            }
        }
        let _ = positional_cols;
        for (i, label) in
            row_labels
                .iter()
                .enumerate()
                .take(if cols_shown == 0 { nrow } else { rows_shown })
        {
            out.push('\n');
            if positional_rows {
                out.push_str(&" ".repeat(rlabw.saturating_sub(display_width(label))));
                out.push_str(label);
            } else {
                out.push_str(&" ".repeat(lbloff));
                out.push_str(label);
                out.push_str(&" ".repeat(rlabw.saturating_sub(display_width(label) + lbloff)));
            }
            for j in c_min..c_max {
                let idx = offset + i + j * nrow;
                if let Some(text) = &missing_text
                    && missing(idx)
                {
                    if is_string {
                        out.push_str(&" ".repeat(options.gap));
                    }
                    let padding = widths[j].saturating_sub(display_width(text));
                    if !is_string || options.right {
                        out.push_str(&" ".repeat(padding));
                        out.push_str(text);
                    } else {
                        out.push_str(text);
                        out.push_str(&" ".repeat(padding));
                    }
                } else if is_string {
                    out.push_str(&" ".repeat(options.gap));
                    let RObject::String(values) = object else {
                        unreachable!()
                    };
                    let (body, width) = values.get(idx).map_or_else(
                        || {
                            let body = escape_print_string("\0NA", options.quote);
                            let width = display_width(&body);
                            (body, width)
                        },
                        |&id| {
                            encode_character_field(
                                interner,
                                id,
                                options.quote.then_some('"'),
                                heap.io.native_encoding,
                            )
                        },
                    );
                    let pad = " ".repeat(widths[j].saturating_sub(width));
                    if options.right {
                        out.push_str(&pad);
                        out.push_str(&body);
                    } else {
                        out.push_str(&body);
                        out.push_str(&pad);
                    }
                } else {
                    let cell = match object {
                        RObject::Real(values) => {
                            let v = values.get(idx).copied().unwrap_or(f64::NAN);
                            let (d, e) = real_params[j];
                            encode_real(v, widths[j], d, e)
                        }
                        RObject::Integer(values) => {
                            let v = values.get(idx).copied().unwrap_or(NA_INTEGER);
                            let body = if v == NA_INTEGER {
                                "NA".to_string()
                            } else {
                                v.to_string()
                            };
                            format!(
                                "{}{}",
                                " ".repeat(widths[j].saturating_sub(body.len())),
                                body
                            )
                        }
                        RObject::Logical(values) => {
                            let v = values.get(idx).copied().unwrap_or(NA_INTEGER);
                            let body = if v == NA_INTEGER {
                                "NA"
                            } else if v != 0 {
                                "TRUE"
                            } else {
                                "FALSE"
                            };
                            format!(
                                "{}{}",
                                " ".repeat(widths[j].saturating_sub(body.len())),
                                body
                            )
                        }
                        RObject::Complex(values) => {
                            let z = values.get(idx).copied().unwrap_or_default();
                            if crate::object::is_na_real(z.r) || crate::object::is_na_real(z.i) {
                                format!("{}{}", " ".repeat(widths[j].saturating_sub(2)), "NA")
                            } else if let Some((_, dr, er, wi, di, ei)) = complex_params[j] {
                                // The total column width includes print.gap and
                                // any header widening. GNU passes the surplus to
                                // the real lane as w[j] - wi[j] - 2, the imaginary
                                // lane retaining its own uniform width.
                                let wr = widths[j].saturating_sub(wi + 2);
                                let re_text = encode_real(z.r, wr, dr, er);
                                let im_magnitude = z.i.abs();
                                let im_text = encode_real(im_magnitude, wi, di, ei);
                                let negative = z.i < 0.0 && im_text.trim() != "0";
                                format!(
                                    "{}{}{}i",
                                    re_text,
                                    if negative { "-" } else { "+" },
                                    im_text
                                )
                            } else {
                                format_element(heap, interner, object, idx)
                            }
                        }
                        _ => {
                            let body = format_element(heap, interner, object, idx);
                            format!(
                                "{}{}",
                                " ".repeat(widths[j].saturating_sub(body.len())),
                                body
                            )
                        }
                    };
                    out.push_str(&cell);
                }
            }
        }
        out.push('\n');
    }
    if forced.is_none() && (rows_shown < nrow || cols_shown < ncol) {
        let mut omitted = Vec::new();
        for (count, unit) in [(nrow - rows_shown, "row"), (ncol - cols_shown, "column")] {
            if count > 0 {
                omitted.push(format!(
                    "{count} {unit}{}",
                    if count == 1 { "" } else { "s" }
                ));
            }
        }
        out.push_str(&format!(
            " [ reached 'max' / getOption(\"max.print\") -- omitted {} ]\n",
            omitted.join(" and ")
        ));
    }
    out
}

/// GNU's printNamedVector lattice for one-dimensional arrays: names and
/// values share one uniform cell width, each cell followed by print.gap.
/// The title is names(dimnames(x))[1] exactly as printarray.c arranges.
fn format_named_vector_gnu(
    heap: &Heap,
    interner: &SymbolInterner,
    object: &RObject,
    names: Option<&[String]>,
    title: Option<&str>,
    options: ArrayPrintOptions,
) -> String {
    let n = atomic_len_for_print(object);
    let mut out = String::new();
    if let Some(title) = title {
        out.push_str(title);
        out.push('\n');
    }
    if n == 0 {
        return out;
    }
    let mut real_d = 0usize;
    let mut real_e = 0i32;
    let value_width: usize;
    match object {
        RObject::Real(values) => {
            let (w, d, e) = format_real_params_d(values, options.digits);
            value_width = w;
            real_d = d;
            real_e = e;
        }
        RObject::Integer(values) => {
            value_width = values
                .iter()
                .map(|v| {
                    if *v == NA_INTEGER {
                        2
                    } else {
                        v.to_string().len()
                    }
                })
                .max()
                .unwrap_or(0);
        }
        RObject::Logical(values) => {
            value_width = values
                .iter()
                .map(|v| {
                    if *v == NA_INTEGER {
                        2
                    } else if *v != 0 {
                        4
                    } else {
                        5
                    }
                })
                .max()
                .unwrap_or(0);
        }
        RObject::String(values) => {
            value_width = values
                .iter()
                .map(|v| {
                    let text = interner.string_text(*v);
                    if string_is_na(text) && !options.quote {
                        4
                    } else {
                        display_width(&escape_print_string(text, options.quote))
                    }
                })
                .max()
                .unwrap_or(0);
        }
        _ => {
            value_width = (0..n)
                .map(|i| format_element(heap, interner, object, i).len())
                .max()
                .unwrap_or(0);
        }
    }
    // GNU's formatStringS(names, …, quote = 0) exactly: a missing name
    // measures na_width_noquote — the printed `<NA>` width of four — never
    // the quoted NA width, and escape_print_string answers precisely that
    // encoding for every name, missing or present.
    let name_width = names
        .map(|ns| {
            ns.iter()
                .map(|name| display_width(&escape_print_string(name, false)))
                .max()
                .unwrap_or(0)
        })
        .unwrap_or(0);
    let width = value_width.max(name_width);
    let width_total = width + options.gap;
    let print_width = numeric_option(heap, "width").unwrap_or(80.0) as usize;
    let nperline = (print_width / width_total.max(1)).max(1);
    let mut pos = 0usize;
    let mut first_band = true;
    while pos < n {
        if !first_band {
            out.push('\n');
        }
        first_band = false;
        let end = (pos + nperline).min(n);
        for i in pos..end {
            let name = names
                .and_then(|ns| ns.get(i))
                .map(String::as_str)
                .unwrap_or("");
            let body = escape_print_string(name, false);
            out.push_str(&" ".repeat(width.saturating_sub(display_width(&body))));
            out.push_str(&body);
            out.push_str(&" ".repeat(options.gap));
        }
        out.push('\n');
        for i in pos..end {
            let body = match object {
                RObject::Real(values) => encode_real(
                    values.get(i).copied().unwrap_or(f64::NAN),
                    width,
                    real_d,
                    real_e,
                ),
                RObject::Integer(values) => {
                    let v = values.get(i).copied().unwrap_or(NA_INTEGER);
                    let b = if v == NA_INTEGER {
                        "NA".to_string()
                    } else {
                        v.to_string()
                    };
                    format!("{}{}", " ".repeat(width.saturating_sub(b.len())), b)
                }
                RObject::Logical(values) => {
                    let v = values.get(i).copied().unwrap_or(NA_INTEGER);
                    let b = if v == NA_INTEGER {
                        "NA"
                    } else if v != 0 {
                        "TRUE"
                    } else {
                        "FALSE"
                    };
                    format!("{}{}", " ".repeat(width.saturating_sub(b.len())), b)
                }
                RObject::String(values) => {
                    let text = values
                        .get(i)
                        .map(|v| interner.string_text(*v))
                        .unwrap_or(" NA");
                    let b = if string_is_na(text) && !options.quote {
                        "<NA>".to_string()
                    } else {
                        escape_print_string(text, options.quote)
                    };
                    format!(
                        "{}{}",
                        " ".repeat(width.saturating_sub(display_width(&b))),
                        b
                    )
                }
                _ => {
                    let b = format_element(heap, interner, object, i);
                    format!("{}{}", " ".repeat(width.saturating_sub(b.len())), b)
                }
            };
            out.push_str(&body);
            out.push_str(&" ".repeat(options.gap));
        }
        pos = end;
    }
    out
}

/// Format a dim-bearing atomic object through GNU's printarray.c lattice.
/// The returned text follows the format_value convention: matrices carry
/// no final newline, while multi-slice arrays carry exactly one trailing
/// newline so the caller's final newline reproduces GNU's blank line after
/// the last slice.
pub fn format_array_value(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    object: &RObject,
    dims: &[i32],
    options: ArrayPrintOptions,
) -> Option<String> {
    let object_read = crate::altrep::read_object(object)?;
    let object = object_read.as_object();
    if dims.is_empty() || dims.iter().any(|d| *d < 0) {
        return None;
    }
    let dims_usize: Vec<usize> = dims.iter().map(|d| *d as usize).collect();
    let length = atomic_len_for_print(object);
    if (length == 0 && dims_usize.len() < 2) || dims_usize.iter().product::<usize>() != length {
        return None;
    }
    let (labels, dnn) = dimnames_full(heap, interner, value, dims_usize.len());
    if dims_usize.len() == 1 {
        // GNU prints a one-dimensional array as an ordinary indexed vector
        // unless dimnames[[1]] is non-NULL; only then does printNamedVector
        // take over, with names(dimnames)[1] as its title.
        let names = labels.first().and_then(|v| v.as_deref())?;
        let title = dnn.as_ref().and_then(|v| v.first().map(String::as_str));
        return Some(format_named_vector_gnu(
            heap,
            interner,
            object,
            Some(names),
            title,
            options,
        ));
    }
    if dims_usize.len() == 2 {
        let rn = dnn.as_ref().and_then(|v| v.first().map(String::as_str));
        let cn = dnn.as_ref().and_then(|v| v.get(1).map(String::as_str));
        let mut text = format_gnu_matrix(
            heap,
            interner,
            object,
            0,
            dims_usize[0],
            dims_usize[1],
            labels.first().and_then(|v| v.as_deref()),
            labels.get(1).and_then(|v| v.as_deref()),
            rn,
            cn,
            options,
        );
        // format_value supplies its final newline externally for the
        // two-dimensional case exactly as for vectors.
        if text.ends_with('\n') {
            text.pop();
        }
        return Some(text);
    }
    if dims_usize.len() < 3 {
        return None;
    }
    let nrow = dims_usize[0];
    let ncol = dims_usize[1];
    let slice_len = nrow * ncol;
    let nslices: usize = dims_usize[2..].iter().product();
    let rn = dnn.as_ref().and_then(|v| v.first().map(String::as_str));
    let cn = dnn.as_ref().and_then(|v| v.get(1).map(String::as_str));
    // GNU's printArray (src/main/printarray.c:500) forwards `right`
    // directly into each slice's matrix formatter (e.g., print.table calls
    // print(xx, quote = FALSE, right = TRUE) on character arrays).
    let slice_options = options;
    // GNU printArray's max.print budget exactly: the slices share one
    // element budget, the final printed slice absorbing the remainder as
    // truncated columns first and truncated rows after.
    let maximum = numeric_option(heap, "max.print")
        .unwrap_or(99999.0)
        .max(0.0) as usize;
    let b = slice_len;
    let nb = nslices;
    let max_reached = b > 0 && maximum / b < nb;
    let (nb_pr, nc_last, nr_last) = if max_reached {
        let mut nb_pr = maximum.div_ceil(b);
        let ne_last = maximum - b * (nb_pr - 1);
        let mut nc_last = if ne_last < ncol { ne_last } else { ncol };
        let mut nr_last = if ne_last < ncol {
            1
        } else {
            ne_last / ncol.max(1)
        };
        if nr_last == 0 {
            nb_pr -= 1;
            nc_last = ncol;
            nr_last = nrow;
        }
        (nb_pr, nc_last, nr_last)
    } else {
        (if nb > 0 { nb } else { 1 }, ncol, nrow)
    };
    let mut out = String::new();
    for slice in 0..nb_pr {
        if nslices > 0 {
            out.push_str(", ");
            let mut stride = 1usize;
            for (axis, &extent) in dims_usize.iter().enumerate().skip(2) {
                let index = if extent == 0 {
                    0
                } else {
                    (slice / stride) % extent
                };
                stride *= extent.max(1);
                if let Some(names) = labels.get(axis).and_then(|v| v.as_ref()) {
                    let label = names.get(index).map(String::as_str).unwrap_or("");
                    if let Some(axis_name) = dnn.as_ref().and_then(|v| v.get(axis)) {
                        out.push_str(&format!(", {axis_name} = {label}"));
                    } else {
                        out.push_str(&format!(", {label}"));
                    }
                } else {
                    out.push_str(&format!(", {}", index + 1));
                }
            }
            out.push_str("\n\n");
        } else {
            out.push_str(&format!(
                "<{} array>\n",
                dims_usize
                    .iter()
                    .map(|d| d.to_string())
                    .collect::<Vec<_>>()
                    .join(" x ")
            ));
        }
        let i_last = slice == nb_pr - 1;
        let use_nc = if i_last { nc_last } else { ncol };
        let use_nr = if i_last { nr_last } else { nrow };
        out.push_str(&format_gnu_matrix_trunc(
            heap,
            interner,
            object,
            slice * slice_len,
            nrow,
            ncol,
            labels.first().and_then(|v| v.as_deref()),
            labels.get(1).and_then(|v| v.as_deref()),
            rn,
            cn,
            slice_options,
            Some((use_nr, use_nc)),
        ));
        out.push('\n');
    }
    if max_reached {
        out.push_str(" [ reached 'max' / getOption(\"max.print\") -- omitted");
        if nb_pr < nb {
            let count = nb - nb_pr;
            out.push_str(&format!(
                " {count} slice{}",
                if count == 1 { "" } else { "s" }
            ));
        } else if nb_pr == nb {
            let rows = nrow.saturating_sub(nr_last);
            let cols = ncol.saturating_sub(nc_last);
            if rows > 0 {
                out.push_str(&format!(" {rows} row{}", if rows == 1 { "" } else { "s" }));
            }
            if cols > 0 {
                out.push_str(&format!(
                    " {cols} column{}",
                    if cols == 1 { "" } else { "s" }
                ));
            }
        }
        out.push_str(" ] \n");
    }
    // printMatrix already ended the last row with one newline and the
    // slice separator adds another. Drop the final separator newline so
    // the caller's universal final newline creates exactly GNU's blank
    // line rather than a doubled one.
    if out.ends_with('\n') {
        out.pop();
    }
    Some(out)
}

fn dim_attribute(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Option<Vec<i32>> {
    let dim_id = crate::attrib::get_attrib(heap, interner, value, "dim")?;
    match heap.object(dim_id) {
        Some(RObject::Integer(values)) => Some(values.clone()),
        Some(RObject::Real(values)) => Some(values.iter().map(|v| *v as i32).collect()),
        _ => None,
    }
}

/// format_value with explicit print.default controls. The array/matrix
/// branches honor quote and right directly; all other values share the
/// standard lattice, with digits, print.gap, and quote read through the
/// temporary option lattice exactly as GNU's internal print defaults arrange.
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

/// The class attribute holds data.frame — the object shape test.
fn is_data_frame(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    match crate::attrib::get_attrib(heap, interner, value, "class") {
        Some(id) => match heap.object(id) {
            Some(RObject::String(values)) => values
                .iter()
                .any(|v| interner.string_text(*v) == "data.frame"),
            _ => false,
        },
        None => false,
    }
}

/// Unquoted cell text for one column element — print.data.frame's shape.
fn format_cell(heap: &Heap, interner: &SymbolInterner, column: &RObject, index: usize) -> String {
    match column {
        RObject::String(values) => {
            let text = interner.string_text(values[index]);
            if text == "\0NA" {
                // Frame cells render character NA bracketed exactly as
                // GNU's format.char — distinct from the bare NA of
                // matrix and vector printing.
                "<NA>".to_string()
            } else {
                text.to_string()
            }
        }
        _ => format_element(heap, interner, column, index),
    }
}

/// One data.frame column's printable cells. Factor codes render through
/// their labels, and real columns share the vector-wide formatReal triple
/// exactly as print.data.frame's format() pass — the common trailing-zero
/// lattice is what makes c(0.5, 0.25) render 0.50/0.25.
fn format_column_cells(
    heap: &Heap,
    interner: &SymbolInterner,
    column_id: ValueId,
    nrow: usize,
) -> Vec<String> {
    let Some(column) = heap
        .object(column_id)
        .and_then(crate::altrep::read_object_copy)
    else {
        return vec!["?".to_string(); nrow];
    };
    if is_factor(heap, interner, column_id)
        && let RObject::Integer(codes) = &column
    {
        let levels: Vec<String> =
            match crate::attrib::get_attrib(heap, interner, column_id, "levels") {
                Some(id) => match heap.object(id) {
                    Some(RObject::String(values)) => values
                        .iter()
                        .map(|v| interner.string_text(*v).to_string())
                        .collect(),
                    _ => Vec::new(),
                },
                None => Vec::new(),
            };
        return (0..nrow)
            .map(|i| {
                let code = codes.get(i).copied().unwrap_or(NA_INTEGER);
                if code == NA_INTEGER {
                    "<NA>".to_string()
                } else {
                    levels.get((code - 1) as usize).cloned().unwrap_or_default()
                }
            })
            .collect();
    }
    if let RObject::Real(values) = &column {
        let print_digits: i32 = heap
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
        let (width, decimals, scientific) = format_real_params_d(values, print_digits);
        return (0..nrow)
            .map(|i| {
                values
                    .get(i)
                    .map(|v| {
                        encode_real(*v, width, decimals, scientific)
                            .trim_start()
                            .to_string()
                    })
                    .unwrap_or_else(|| "NA".to_string())
            })
            .collect();
    }
    (0..nrow)
        .map(|i| format_cell(heap, interner, &column, i))
        .collect()
}

/// Tabular layout: headers right-justified over per-column widths, row
/// names leftmost — column-major cell extraction over the list shape.
fn format_data_frame(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> String {
    let items = match heap.object(value) {
        Some(RObject::List(items)) => items.clone(),
        _ => return "<data.frame>".to_string(),
    };
    let col_names: Vec<String> = match crate::attrib::get_attrib(heap, interner, value, "names") {
        Some(id) => match heap.object(id) {
            Some(RObject::String(values)) => values
                .iter()
                .map(|v| interner.string_text(*v).to_string())
                .collect(),
            _ => Vec::new(),
        },
        None => Vec::new(),
    };
    let row_names: Vec<String> = match crate::attrib::get_attrib(heap, interner, value, "row.names")
    {
        Some(id) => match heap.object(id) {
            Some(RObject::String(values)) => values
                .iter()
                .map(|v| interner.string_text(*v).to_string())
                .collect(),
            Some(RObject::Integer(values)) => values.iter().map(|v| v.to_string()).collect(),
            _ => Vec::new(),
        },
        None => Vec::new(),
    };
    let _ncol = items.len();
    let nrow = items
        .first()
        .and_then(|c| heap.object(*c).and_then(crate::altrep::vector_len))
        .unwrap_or(0);
    let column_cells: Vec<Vec<String>> = items
        .iter()
        .map(|col| format_column_cells(heap, interner, *col, nrow))
        .collect();
    // Per-column widths: widest of header and every cell.
    let mut widths: Vec<usize> = Vec::new();
    for (j, cells) in column_cells.iter().enumerate() {
        let mut width = col_names.get(j).map(|n| n.len()).unwrap_or(0);
        for cell in cells {
            width = width.max(cell.len());
        }
        widths.push(width);
    }
    let label_width = row_names.iter().map(|n| n.len()).max().unwrap_or(0);
    let mut out = String::new();
    out.push_str(&" ".repeat(label_width + 1));
    for (j, name) in col_names.iter().enumerate() {
        if j > 0 {
            out.push(' ');
        }
        out.push_str(&" ".repeat(widths[j] - name.len()));
        out.push_str(name);
    }
    for i in 0..nrow {
        out.push('\n');
        let label = row_names
            .get(i)
            .cloned()
            .unwrap_or_else(|| (i + 1).to_string());
        out.push_str(&label);
        out.push_str(&" ".repeat(label_width - label.len() + 1));
        for (j, cells) in column_cells.iter().enumerate() {
            if j > 0 {
                out.push(' ');
            }
            let cell = cells.get(i).cloned().unwrap_or_else(|| "?".to_string());
            out.push_str(&" ".repeat(widths[j] - cell.len()));
            out.push_str(&cell);
        }
    }
    out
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

fn is_difftime(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    crate::attrib::get_attrib(heap, interner, value, "class")
        .and_then(|id| match heap.object(id) {
            Some(RObject::String(vals)) => {
                Some(vals.iter().any(|v| interner.string_text(*v) == "difftime"))
            }
            _ => None,
        })
        .unwrap_or(false)
}

fn is_summary_default(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    crate::attrib::get_attrib(heap, interner, value, "class")
        .and_then(|id| match heap.object(id) {
            Some(RObject::String(vals)) => Some(
                vals.iter()
                    .any(|v| interner.string_text(*v) == "summaryDefault"),
            ),
            _ => None,
        })
        .unwrap_or(false)
}

fn is_factor(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    match crate::attrib::get_attrib(heap, interner, value, "class") {
        Some(id) => match heap.object(id) {
            Some(RObject::String(values)) => {
                values.iter().any(|v| interner.string_text(*v) == "factor")
            }
            _ => false,
        },
        None => false,
    }
}

/// GNU PrintSpecial's primitive surface: the name is whichever base
/// binding carries this primitive id, the formals prototype comes out of
/// base's `.ArgsEnv` (then `.GenericArgsEnv`) exactly as do_args arranges.
/// A prototype's deparsed first line — `function (...) ` with its trailing
/// space — gains one more space before the `.Primitive("name")` suffix;
/// primitives without a prototype (`if`, `for`, `{`) print the suffix
/// alone.
fn format_primitive_value(
    heap: &Heap,
    interner: &SymbolInterner,
    id: crate::primitive_ids::PrimitiveId,
) -> String {
    let Some(base_id) = heap.packages.base_env_id else {
        return "<object>".to_string();
    };
    // The primitive's R name is the base binding holding this exact id.
    let mut found_name: Option<String> = None;
    if let Some(RObject::Environment { frame, .. }) = heap.object(base_id) {
        let mut check = |sym, val| {
            if found_name.is_none()
                && matches!(heap.object(val), Some(RObject::Primitive(pid)) if *pid == id)
            {
                found_name = Some(interner.symbol_name(sym).to_string());
            }
        };
        match frame {
            crate::object::EnvFrame::Hash(map) => {
                for (sym, binding) in map.entries() {
                    check(sym, binding.value);
                }
            }
            other => {
                if let Some(entries) = other.ordered_bindings() {
                    for (sym, binding) in entries {
                        check(*sym, binding.value);
                    }
                }
            }
        }
    }
    let Some(name) = found_name else {
        return "<object>".to_string();
    };
    // The formals prototype lives in `.ArgsEnv` first, then
    // `.GenericArgsEnv` — both frames hang off the base environment.
    for table in [".ArgsEnv", ".GenericArgsEnv"] {
        let Some(table_env) = frame_value_by_name(heap, interner, base_id, table) else {
            continue;
        };
        if let Some(prototype) = frame_value_by_name(heap, interner, table_env, &name)
            && matches!(heap.object(prototype), Some(RObject::Closure { .. }))
        {
            let flat = deparse(heap, interner, prototype);
            let first_line = flat.split('\n').next().unwrap_or("");
            return format!("{first_line} .Primitive(\"{name}\")");
        }
    }
    format!(".Primitive(\"{name}\")")
}

/// `[1] b a b c` over unquoted labels, then `Levels: a b c` — NA codes
/// print as NA without a label exactly as GNU.
/// One frame-local binding read by name without interning a fresh symbol.
/// Namespace detection is part of environment encoding, and print's
/// immutable interner view cannot mint the metadata symbol on demand.
fn frame_value_by_name(
    heap: &Heap,
    interner: &SymbolInterner,
    env: ValueId,
    name: &str,
) -> Option<ValueId> {
    for sym in crate::env::frame_symbols(heap, env) {
        if interner.symbol_name(sym) == name {
            return crate::env::lookup_in_frame(heap, env, sym).map(|binding| binding.value);
        }
    }
    None
}

fn display_identity(value: ValueId) -> u64 {
    value.slot_index().map_or(0, |slot| {
        (u64::from(value.generation()) << 32) | slot as u64
    })
}

/// GNU printutils.c's EncodeEnvironment arrangement. Special environments
/// print their canonical names, package environments print their package:
/// label, namespaces print namespace:<spec>, and every other environment
/// prints a process-local hexadecimal identity. rport has no machine
/// addresses for heap objects; the generational handle is the stable
/// process-local identity, which is exactly the part of GNU's output whose
/// digits are unspecified.
pub fn encode_environment(heap: &Heap, interner: &SymbolInterner, env: ValueId) -> String {
    if Some(env) == heap.packages.global_env_id {
        return "<environment: R_GlobalEnv>".to_string();
    }
    if Some(env) == heap.packages.base_env_id {
        return "<environment: base>".to_string();
    }
    if env == ValueId::EMPTY_ENV {
        return "<environment: R_EmptyEnv>".to_string();
    }
    if let Some(name) = crate::attrib::get_attrib(heap, interner, env, "name")
        .and_then(|id| match heap.object(id) {
            Some(RObject::String(values)) if !values.is_empty() => {
                Some(interner.string_text(values[0]).to_string())
            }
            _ => None,
        })
        .filter(|name| name.starts_with("package:"))
    {
        return format!("<environment: {name}>");
    }
    if let Some((name, _)) = heap
        .packages
        .package_registry
        .iter()
        .find(|(_, namespace)| **namespace == env)
    {
        return format!("<environment: namespace:{name}>");
    }
    if let Some(info) = frame_value_by_name(heap, interner, env, ".__NAMESPACE__.")
        && let Some(spec) = frame_value_by_name(heap, interner, info, "spec")
        && let Some(RObject::String(values)) = heap.object(spec)
        && let Some(first) = values.first()
    {
        return format!("<environment: namespace:{}>", interner.string_text(*first));
    }
    let identity = display_identity(env);
    format!("<environment: 0x{identity:x}>")
}

/// A non-address identity for imported bytecode or an explicitly compiled
/// function. Automatic JIT entries do not change the source closure.
pub fn closure_bytecode_line(heap: &Heap, closure: ValueId) -> Option<String> {
    let code = heap.compiled_body(closure).or_else(|| {
        heap.eval
            .jit
            .explicitly_compiled(closure)
            .then_some(closure)
    })?;
    Some(format!("<bytecode: 0x{:x}>", display_identity(code)))
}

/// The trailing environment line PrintClosure emits, absent only for a
/// closure whose birth environment is the global environment.
pub fn closure_environment_line(
    heap: &Heap,
    interner: &SymbolInterner,
    closure: ValueId,
) -> Option<String> {
    let Some(RObject::Closure { env, .. }) = heap.object(closure) else {
        return None;
    };
    if Some(*env) == heap.packages.global_env_id {
        None
    } else {
        Some(encode_environment(heap, interner, *env))
    }
}

/// GNU's PrintClosure surface for ordinary source closures. print.c does
/// not reconstruct the signature and brace body itself: PrintClosure calls
/// PrintLanguage, which deparses the closure as one value so the incurly
/// layout state reaches every nested control form. The birth-environment
/// line is the only print-only addition.
fn format_closure(
    heap: &Heap,
    interner: &SymbolInterner,
    closure: ValueId,
    env: ValueId,
) -> String {
    // PrintAttributes handles closure metadata once, after the body.
    let mut out = deparse_with_control(heap, interner, closure, PRINT_LANGUAGE);
    if let Some(line) = closure_bytecode_line(heap, closure) {
        out.push('\n');
        out.push_str(&line);
    }
    if Some(env) != heap.packages.global_env_id {
        out.push('\n');
        out.push_str(&encode_environment(heap, interner, env));
    }
    out
}

fn format_factor(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> String {
    let codes = match heap.object(value).and_then(crate::altrep::int_elements) {
        Some(values) => values,
        None => return "<factor>".to_string(),
    };
    let levels: Vec<String> = match crate::attrib::get_attrib(heap, interner, value, "levels") {
        Some(id) => match heap.object(id) {
            Some(RObject::String(values)) => values
                .iter()
                .map(|v| interner.string_text(*v).to_string())
                .collect(),
            _ => Vec::new(),
        },
        None => Vec::new(),
    };
    let classes: Vec<String> = match crate::attrib::get_attrib(heap, interner, value, "class") {
        Some(id) => crate::attrib::string_vec_pub(heap, interner, id),
        None => Vec::new(),
    };
    let ordered = classes.iter().any(|c| c == "ordered");
    if codes.is_empty() {
        return if ordered {
            "ordered()".to_string()
        } else {
            "factor()".to_string()
        };
    }
    // print.factor converts the codes to a character vector and prints it
    // with quote=FALSE. Missing codes therefore take the noquote missing
    // string (<NA> by default, na.print when supplied), and every label is
    // left-justified inside the uniform character-cell width.
    let na_override = string_option(heap, interner, "na.print");
    let missing = na_override.as_deref().unwrap_or("<NA>");
    let render_level = |l: &String| {
        if l == "\0NA" {
            missing.to_string()
        } else {
            l.clone()
        }
    };
    let labels: Vec<String> = codes
        .iter()
        .map(|c| {
            if *c == crate::object::NA_INTEGER {
                missing.to_string()
            } else {
                levels
                    .get((*c - 1) as usize)
                    .map(render_level)
                    .unwrap_or_else(|| missing.to_string())
            }
        })
        .collect();
    let max_print = numeric_option(heap, "max.print")
        .filter(|v| v.is_finite() && *v >= 0.0)
        .map(|v| v as usize)
        .unwrap_or(99999);
    let length = labels.len();
    let n_print = if length <= max_print.saturating_add(1) {
        length
    } else {
        max_print
    };
    let print_gap = numeric_option(heap, "print.gap")
        .filter(|v| v.is_finite() && *v >= 0.0)
        .map(|v| v as usize)
        .unwrap_or(1);
    let width_opt = numeric_option(heap, "width")
        .filter(|v| v.is_finite() && *v >= 1.0)
        .map(|v| v as usize)
        .unwrap_or(80);
    let cell = labels
        .iter()
        .take(n_print)
        .map(|l| l.len())
        .max()
        .unwrap_or(0);
    let labwidth = if n_print == 0 {
        4
    } else {
        index_width(n_print) + 2
    };
    let mut line_width = labwidth;
    let mut out = String::new();
    out.push_str(&" ".repeat(labwidth.saturating_sub(3)));
    out.push_str("[1]");
    for (i, label) in labels.iter().take(n_print).enumerate() {
        let increment = cell + print_gap;
        if i > 0 && line_width + increment > width_opt {
            out.push('\n');
            let label_text = format!("[{}]", i + 1);
            out.push_str(&" ".repeat(labwidth.saturating_sub(label_text.len())));
            out.push_str(&label_text);
            line_width = labwidth;
        }
        out.push_str(&" ".repeat(print_gap));
        out.push_str(label);
        out.push_str(&" ".repeat(cell.saturating_sub(label.len())));
        line_width += increment;
    }
    if n_print < length {
        out.push_str(&format!(
            "\n [ reached 'max' / getOption(\"max.print\") -- omitted {} entries ]",
            length - n_print
        ));
    }
    // Attributes surviving the levels/class stripping print before the
    // Levels line exactly as print.factor's character-vector delegation.
    out.push_str(&format_attribute_blocks(heap, interner, value));

    // GNU's smart Levels truncation exactly as print.factor: reserve the
    // prefix, ellipsis, count, and separator slack, then keep as many
    // complete levels as the width admits.
    let encoded: Vec<String> = levels.iter().map(render_level).collect();
    let colsep = if ordered { " < " } else { " " };
    let n = encoded.len();
    if n > 0 {
        let reserved = "Levels: ".len() + 3 + 1 + 3;
        let available = width_opt.saturating_sub(reserved);
        let mut cumulative = 0usize;
        let mut fits = n;
        for (i, level) in encoded.iter().enumerate() {
            cumulative += level.len() + colsep.len();
            if cumulative > available && n > 1 {
                fits = i;
                break;
            }
        }
        let maxl = if n <= 1 || fits == n { n } else { fits.max(1) };
        if n > maxl {
            out.push_str(&format!("\n{n} Levels:"));
            let keep = (maxl - 1).max(1).min(n);
            let mut parts: Vec<String> = encoded[..keep].to_vec();
            parts.push("...".to_string());
            if maxl > 1 {
                parts.push(encoded[n - 1].clone());
            }
            out.push(' ');
            out.push_str(&parts.join(colsep));
        } else {
            out.push_str("\nLevels:");
            if !encoded.is_empty() {
                out.push(' ');
                out.push_str(&encoded.join(colsep));
            }
        }
    } else {
        out.push_str("\nLevels:");
    }
    out
}

#[cfg(test)]
mod tests {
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
        let inner =
            crate::prim::copy_with_attrib(&mut heap, &mut interner, inner, "bar", bar_value)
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
}
