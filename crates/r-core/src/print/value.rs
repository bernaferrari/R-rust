//! Whole-value print formatting — vectors, matrices, attributes, tables,
//! factors, data frames, and cat elements.

use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::{NA_INTEGER, RObject};
use crate::prim::pairlist_parts;

use super::deparse::{deparse, deparse_name};
use super::number::{
    decimals_used, encode_real, fixed_exact, format_complex, format_real, format_real_params_d,
    format_real_scalar_d,
};

/// One element's display text — the per-type shapes GNU's print uses.
fn format_element(_heap: &Heap, interner: &SymbolInterner, value: &RObject, index: usize) -> String {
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
            let text = interner.string_text(values[index]);
            if text == "\0NA" {
                "NA".to_string()
            } else {
                // GNU escapes embedded quotes and backslashes inside the
                // surrounding quotes exactly as print.c does.
                let escaped = text
                    .replace('\\', "\\\\")
                    .replace('"', "\\\"")
                    .replace('\n', "\\n")
                    .replace('\t', "\\t")
                    .replace('\r', "\\r");
                format!("\"{}\"", escaped)
            }
        }
        _ => "?".to_string(),
    }
}

/// Format a vector as print's output text — `[1]` prefix, space-separated
/// elements, one line. Multi-line width wrapping is outside the slice;
/// conformance vectors are short enough that the single-line shape covers
/// them.
/// table class membership exactly as the factor helper.
fn is_table(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    match crate::attrib::get_attrib(heap, interner, value, "class") {
        Some(class_id) => crate::attrib::string_vec_pub(heap, interner, class_id)
            .iter()
            .any(|c| c == "table"),
        None => false,
    }
}


/// Render the attribute chain as GNU's attr(,"name") blocks — insertion
/// order, each value formatted inline exactly as print.default does.
fn format_attributes(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> String {
    let attrib = heap.get(value).map(|slot| slot.attrib).unwrap_or(crate::id::ValueId::NIL);
    let mut out = String::new();
    let mut cursor = attrib;
    for _ in 0..1000 {
        if cursor == crate::id::ValueId::NIL {
            break;
        }
        match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => {
                let name = match heap.object(*tag) {
                    Some(RObject::Symbol { name, .. }) => deparse_name(interner.symbol_name(*name)),
                    _ => String::new(),
                };
                if !name.is_empty() && name != "names" {
                    let rendered = format_value(heap, interner, *car);
                    out.push_str(&format!("attr(,\"{}\")\n{}\n", name, rendered));
                }
                cursor = *cdr;
            }
            _ => break,
        }
    }
    out.trim_end().to_string()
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
        let name = names
            .and_then(|v| v.get(i))
            .filter(|n| !n.is_empty() && *n != "\0NA");
        let header = match name {
            Some(n) => format!("{prefix}${n}"),
            None => format!("{prefix}[[{}]]", i + 1),
        };
        out.push_str(&header);
        out.push('\n');
        // Nested plain lists recurse into the combined-header lattice
        // exactly as GNU; classed lists print through their own surface.
        let nested_plain = match heap.object(*item) {
            Some(RObject::List(inner)) if !inner.is_empty()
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
                            values.iter().map(|v| interner.string_text(*v).to_string()).collect::<Vec<String>>(),
                        ),
                        _ => None,
                    });
                format_list_items(heap, interner, &inner, inner_names.as_deref(), &header, out);
                // GNU's group separator exactly — a nested list's own
                // blank line following its components.
                out.push('\n');
            }
            None => {
                out.push_str(&format_value(heap, interner, *item));
                out.push_str("\n\n");
            }
        }
    }
}

pub fn format_value(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> String {
    let object = match heap.object(value) {
        Some(o) => o,
        None => return "NULL".to_string(),
    };
    // Language objects and bare symbols print deparsed — the source
    // reconstruction exactly as GNU's print.language, no [1] prefix.
    if matches!(object, RObject::Language { .. } | RObject::Symbol { .. }) {
        return deparse(heap, interner, value);
    }
    // Expression vectors print inside the expression() wrapper with each
    // element deparsed comma-separated exactly as GNU's print.expression.
    if let RObject::Expression(items) = object {
        if items.is_empty() {
            return "expression()".to_string();
        }
        let parts: Vec<String> = items
            .iter()
            .map(|item| deparse(heap, interner, *item))
            .collect();
        return format!("expression({})", parts.join(", "));
    }
    // factor printing: classed integer codes display as their level labels
    // unquoted, with the Levels line trailing exactly as print.factor.
    if matches!(object, RObject::Integer(_)) && is_factor(heap, interner, value) {
        return format_factor(heap, interner, value);
    }
    // Condition printing exactly as print.condition: the angle-bracket
    // rendering `<class in <call>: message>` — the call clause dropping
    // when NULL exactly as GNU — the class answering the first class.
    if let RObject::List(_) = object {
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
                Some(id) if id != ValueId::NIL && !matches!(heap.object(id), Some(RObject::Nil)) => {
                    format!(" in {}", deparse(heap, interner, id))
                }
                _ => String::new(),
            };
            let class = classes.first().cloned().unwrap_or_else(|| "condition".to_string());
            return format!("<{}{}: {}>", class, call_clause, message);
        }
    }
    // summaryDefault printing: GNU's two-row table — statistic names as
    // the header row, formatted values below, every column right-justified
    // to a uniform table-wide width with single-space separators.
    if matches!(object, RObject::Real(_) | RObject::Integer(_) | RObject::String(_))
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
                            if v.to_bits() == crate::object::NA_REAL_BITS {
                                "NA".to_string()
                            } else {
                                "NaN".to_string()
                            }
                        } else if v.is_infinite() {
                            if *v > 0.0 { "Inf".to_string() } else { "-Inf".to_string() }
                        } else {
                            format!("{:.*}", max_decimals, v)
                        }
                    })
                    .collect();
                for v in &vals[stat_len.min(vals.len())..] {
                    out.push(if v.is_nan() { "NA".to_string() } else { format!("{}", *v as i64) });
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
            RObject::String(vals) => vals.iter().map(|v| interner.string_text(*v).to_string()).collect(),
            _ => Vec::new(),
        };
        let width = headers
            .iter()
            .chain(cells.iter())
            .map(|s| s.len())
            .max()
            .unwrap_or(0);
        let header_row: Vec<String> = headers.iter().map(|h| format!("{:>width$}", h, width = width)).collect();
        let value_row: Vec<String> = cells.iter().map(|c| format!("{:>width$}", c, width = width)).collect();
        return format!("{}\n{}", header_row.join(" "), value_row.join(" "));
    }
    // table printing: the category header row above the count row, columns
    // right-aligned to the wider of the two exactly as print.table.
    if matches!(object, RObject::Integer(_)) && is_table(heap, interner, value) {
        let counts: Vec<i32> = match object {
            RObject::Integer(vals) => vals.clone(),
            _ => Vec::new(),
        };
        let categories: Vec<String> = match crate::attrib::get_attrib(heap, interner, value, "dimnames")
            .and_then(|dn| match heap.object(dn) {
                Some(RObject::List(items)) => items.first().copied(),
                _ => None,
            })
            .map(|cats| crate::attrib::string_vec_pub(heap, interner, cats))
        {
            Some(c) if !c.is_empty() => c,
            _ => match crate::attrib::get_attrib(heap, interner, value, "names") {
                Some(n) => crate::attrib::string_vec_pub(heap, interner, n),
                None => Vec::new(),
            },
        };
        // GNU's named-vector discipline exactly as printvector.c: one
        // uniform width across the whole table — the wider of the
        // formatted counts and the category labels — every cell right-
        // justified inside it and followed by the single-space gap. The
        // dimnames dimension name prints as the leading title line, an
        // empty name yielding the blank line the goldens pin.
        let mut width = 0usize;
        for count in counts.iter() {
            width = width.max(count.to_string().len());
        }
        for cat in categories.iter() {
            width = width.max(cat.len());
        }
        let mut header = String::new();
        let mut body = String::new();
        for (index, count) in counts.iter().enumerate() {
            let cat = categories.get(index).cloned().unwrap_or_default();
            header.push_str(&format!("{:>width$} ", cat, width = width));
            body.push_str(&format!("{:>width$} ", count, width = width));
        }
        // The title line exactly as printNamedVector — names(dimnames)[1]
        // printing before the layout whenever present, the table's empty
        // dimension name drawing the blank line.
        let title = match crate::attrib::get_attrib(heap, interner, value, "dimnames") {
            Some(dn) => crate::attrib::get_attrib(heap, interner, dn, "names")
                .and_then(|n| match heap.object(n) {
                    Some(RObject::String(vals)) => vals.first().map(|v| interner.string_text(*v).to_string()),
                    _ => None,
                }),
            None => None,
        };
        let title_line = title.map(|t| format!("{}\n", t)).unwrap_or_default();
        // printvector.c keeps the line-final blank exactly as every cell's
        // trailing gap arranges — no trimming.
        return format!("{}{}\n{}", title_line, header, body);
    }
    // POSIXct printing: classed epoch seconds display as quoted datetimes
    // carrying the tzone suffix exactly as print.POSIXct.
    if matches!(object, RObject::Real(_) | RObject::Integer(_))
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
    if matches!(object, RObject::Real(_) | RObject::Integer(_))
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
    if matches!(object, RObject::Real(_) | RObject::Integer(_)) && is_difftime(heap, interner, value) {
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
    if matches!(object, RObject::List(_)) && is_data_frame(heap, interner, value) {
        return format_data_frame(heap, interner, value);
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
            return "list()".to_string();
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
            format_list_items(heap, interner, items, names_vec.as_deref(), "", &mut out);
            // GNU's trailing lattice exactly — element blocks end with
            // their blank line; exactly one trailing newline drops here
            // since the print lattice supplies the final one.
            if out.ends_with('\n') {
                out.pop();
            }
            return out;

        }
        RObject::Closure { .. } => return "<function>".to_string(),
        RObject::Environment { .. } => {
            // Named environments print their name exactly as GNU's
            // <environment: R_GlobalEnv> — the name rides the attribute
            // chain in the new world.
            let name = crate::attrib::get_attrib(heap, interner, value, "name")
                .and_then(|id| match heap.object(id) {
                    Some(RObject::String(values)) if !values.is_empty() => {
                        Some(interner.string_text(values[0]).to_string())
                    }
                    _ => None,
                });
            return match name {
                Some(n) if !n.is_empty() => format!("<environment: {n}>"),
                _ => "<environment>".to_string(),
            };
        }
        _ => return "<object>".to_string(),
    };
    if length == 0 {
        // GNU prefixes "named" when the empty vector carries a names
        // attribute exactly as print.default's empty-shape rendering.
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
        // attr-bearing vectors — the chain walks in insertion order.
        let attrs = format_attributes(heap, interner, value);
        if attrs.is_empty() {
            return base;
        }
        return format!("{base}\n{attrs}");
    }
    // Matrix layout: a two-length integer dim attribute lays the vector out
    // column-major under [,j] column headers and [i,] row labels exactly as
    // GNU's print.matrix does.
    if let Some(dim) = dim_attribute(heap, interner, value)
        && dim.len() == 2 && dim[0] > 0 && dim[1] > 0 && dim[0] * dim[1] == length as i32 {
            let (row_names, col_names) = dimnames_of(heap, interner, value);
            return format_matrix_inner(
                heap,
                interner,
                object,
                dim[0] as usize,
                dim[1] as usize,
                row_names,
                col_names,
            );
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
    let elements: Vec<String> = match object {
        // GNU's printvector discipline exactly: real vectors format
        // through one uniform (width, decimals, scientific) triple
        // computed across the whole vector — fixed notation keeping its
        // trailing zeros, the width comparison deciding scientific.
        RObject::Real(values) => {
            let (w, d, e) = format_real_params_d(values, print_digits);
            values.iter().map(|&v| encode_real(v, w, d, e).trim_start().to_string()).collect()
        }
        // GNU's formatComplex exactly: two independent formatReal passes —
        // the real parts as one vector, the imaginary magnitudes as
        // another — the sign printing explicitly between them.
        RObject::Complex(values) => {
            let finite: Vec<&crate::object::RComplex> = values
                .iter()
                .filter(|z| z.r.to_bits() != crate::object::NA_REAL_BITS && z.i.to_bits() != crate::object::NA_REAL_BITS)
                .collect();
            let re_parts: Vec<f64> = finite.iter().map(|z| z.r).collect();
            let im_parts: Vec<f64> = finite.iter().map(|z| z.i.abs()).collect();
            let (wr, dr, er) = format_real_params_d(&re_parts, print_digits);
            let (wi, di, ei) = format_real_params_d(&im_parts, print_digits);
            values
                .iter()
                .map(|z| {
                    if z.r.to_bits() == crate::object::NA_REAL_BITS || z.i.to_bits() == crate::object::NA_REAL_BITS {
                        "NA".to_string()
                    } else {
                        let re_text = encode_real(z.r, wr, dr, er);
                        let im_text = encode_real(z.i.abs(), wi, di, ei);
                        // GNU's sign decision exactly as printvector.c:
                        // tmp.i >= 0 in IEEE — negative zero taking the
                        // plus exactly as EncodeReal0's zero normalization
                        // arranges.
                        let sign = if z.i < 0.0 { "-" } else { "+" };
                        format!("{}{}{}i", re_text, sign, im_text)
                    }
                })
                .collect()
        }
        _ => (0..length)
            .map(|i| {
                if let (Some(dec), RObject::Real(values)) = (uniform_decimals, object) {
                    let v = values[i];
                    if v.is_nan() || v.is_infinite() {
                        format_real(v)
                    } else {
                        fixed_exact(v, dec)
                    }
                } else {
                    format_element(heap, interner, object, i)
                }
            })
            .collect(),
    };
    let width = if matches!(object, RObject::String(_)) {
        // GNU does not column-align character vectors — quoting delimits.
        0
    } else {
        elements.iter().map(|e| e.len()).max().unwrap_or(0)
    };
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
    let mut out = String::new();
    match names_vec {
        Some(names) => {
            // GNU's printNamedVector: one uniform width across every name
            // and value, each cell right-justified and followed by a
            // trailing space — line ends keep the final blank exactly as
            // printvector.c emits it.
            let uniform = elements
                .iter()
                .chain(names.iter())
                .map(|s| s.len())
                .max()
                .unwrap_or(0);
            for name in names.iter() {
                out.push_str(&" ".repeat(uniform - name.len()));
                out.push_str(name);
                out.push(' ');
            }
            while out.ends_with(' ') {
                out.pop();
            }
            out.push('\n');
            for element in elements.iter() {
                out.push_str(&" ".repeat(uniform - element.len()));
                out.push_str(element);
                out.push(' ');
            }
            while out.ends_with(' ') {
                out.pop();
            }
        }
        None => {
            let is_string = matches!(object, RObject::String(_));
            let cell = if is_string {
                elements.iter().map(|e| e.len()).max().unwrap_or(0)
            } else {
                width
            };
            // GNU's printvector width lattice exactly: the session width
            // divides the cell width into a fixed per-line count, every
            // continuation line answering its first element's position.
            let width_opt = heap
                .options
                .iter()
                .find(|(name, _)| name == "width")
                .and_then(|(_, id)| match heap.object(*id) {
                    Some(RObject::Real(vals)) => vals.first().copied(),
                    Some(RObject::Integer(vals)) => vals.first().map(|v| *v as f64),
                    _ => None,
                })
                .map(|v| v as usize)
                .unwrap_or(80);
            // GNU's index-width arrangement exactly as print.c: the line-start
            // labels right-justify in digits(length) + 2 columns, and the
            // per-line capacity deducts that width from the terminal exactly
            // as the wrap lattice arranges.
            let digits = if length == 0 {
                1
            } else {
                let mut d = 0usize;
                let mut nn = length;
                while nn > 0 {
                    d += 1;
                    nn /= 10;
                }
                d
            };
            let index_width = digits + 2;
            let nperline = ((width_opt.saturating_sub(index_width)) / (cell + 1)).max(1);
            if elements.is_empty() {
                out.push_str("[1]");
            }
            let mut idx = 0;
            while idx < elements.len() {
                let end = (idx + nperline).min(elements.len());
                let label = format!("[{}]", idx + 1);
                out.push_str(&" ".repeat(index_width.saturating_sub(label.len())));
                out.push_str(&label);
                for (offset, element) in elements[idx..end].iter().enumerate() {
                    out.push(' ');
                    if is_string {
                        // GNU character vectors column-align LEFT-justified —
                        // the padding interior exactly, never inflating the
                        // line end.
                        out.push_str(element);
                        if idx + offset + 1 < end {
                            out.push_str(&" ".repeat(cell.saturating_sub(element.len())));
                        }
                    } else {
                        out.push_str(&" ".repeat(cell.saturating_sub(element.len())));
                        out.push_str(element);
                    }
                }
                idx = end;
                if idx < elements.len() {
                    out.push('\n');
                }
            }
        }
    }
    // GNU attribute blocks: every attribute the layout itself did not
    // consume prints as attr(,"name") followed by its own formatted body.
    out.push_str(&format_attribute_blocks(heap, interner, value));
    out
}

/// The trailing attr(,) blocks of a printed object — the attribute chain in
/// order, skipping the attributes the value layout consumes structurally
/// (names/dim/dimnames, and class/levels on factors).
fn format_attribute_blocks(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> String {
    let chain = heap.get(value).map(|slot| slot.attrib).unwrap_or(ValueId::NIL);
    if chain == ValueId::NIL {
        return String::new();
    }
    let factor = is_factor(heap, interner, value);
    let mut out = String::new();
    let mut cursor = chain;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
            _ => String::new(),
        };
        let consumed = matches!(name.as_str(), "names" | "dim" | "dimnames")
            || (factor && matches!(name.as_str(), "class" | "levels"));
        if !consumed && !name.is_empty() {
            out.push_str(&format!("\nattr(,\"{name}\")\n"));
            out.push_str(&format_value(heap, interner, car));
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    out
}

/// The dim attribute of an object as integer extents, when present.
fn dim_attribute(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Option<Vec<i32>> {
    let dim_id = crate::attrib::get_attrib(heap, interner, value, "dim")?;
    match heap.object(dim_id) {
        Some(RObject::Integer(values)) => Some(values.clone()),
        Some(RObject::Real(values)) => Some(values.iter().map(|v| *v as i32).collect()),
        _ => None,
    }
}


#[allow(clippy::too_many_arguments)]
fn format_matrix_inner(
    heap: &Heap,
    interner: &SymbolInterner,
    object: &RObject,
    nrow: usize,
    ncol: usize,
    row_names: Option<Vec<String>>,
    col_names: Option<Vec<String>>,
) -> String {
    let element = |i: usize, j: usize| format_element(heap, interner, object, i + j * nrow);
    // Character matrix columns left-align exactly as GNU's printMatrix —
    // numeric columns right-align.
    let left_align = matches!(object, RObject::String(_));
    let headers: Vec<String> = match &col_names {
        Some(names) => names.clone(),
        None => (0..ncol).map(|j| format!("[,{}]", j + 1)).collect(),
    };
    let widths: Vec<usize> = (0..ncol)
        .map(|j| {
            let mut width = headers[j].len();
            for i in 0..nrow {
                width = width.max(element(i, j).len());
            }
            width
        })
        .collect();
    let row_labels: Vec<String> = match &row_names {
        Some(names) => names.clone(),
        None => (0..nrow).map(|i| format!("[{},]", i + 1)).collect(),
    };
    let label_width = row_labels.iter().map(|l| l.len()).max().unwrap_or(0);
    // Positional headers carry a leading space column the bare dimnames
    // headers do not — GNU's alignment detail.
    let positional = row_names.is_none() && col_names.is_none();
    let mut out = String::new();
    out.push_str(&" ".repeat(label_width + 1));
    for (j, header) in headers.iter().enumerate() {
        if j > 0 {
            out.push(' ');
        }
        out.push_str(&" ".repeat(widths[j] - header.len()));
        out.push_str(header);
    }
    let _ = positional;
    #[allow(clippy::needless_range_loop)] // multi-array index arithmetic is the algorithm
    for i in 0..nrow {
        out.push('\n');
        out.push_str(&row_labels[i]);
        out.push_str(&" ".repeat(label_width - row_labels[i].len() + 1));
        #[allow(clippy::needless_range_loop)] // multi-array index arithmetic is the algorithm
        for j in 0..ncol {
            if j > 0 {
                out.push(' ');
            }
            let text = element(i, j);
            if left_align {
                out.push_str(&text);
                out.push_str(&" ".repeat(widths[j] - text.len()));
            } else {
                out.push_str(&" ".repeat(widths[j] - text.len()));
                out.push_str(&text);
            }
        }
    }
    out
}

/// The cat-coercion of a scalar: unquoted, NA drops exactly as GNU (NA
/// contributes nothing to output).
pub fn format_cat_element(_heap: &Heap, interner: &SymbolInterner, value: &RObject, index: usize) -> String {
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
        RObject::String(values) => {
            let text = interner.string_text(values[index]);
            if text == "\0NA" {
                "NA".to_string()
            } else {
                text.to_string()
            }
        }
        RObject::Complex(values) => {
            let z = values[index];
            // GNU's sign discipline exactly: the separator answers the
            // imaginary rendering's own leading minus — negative zero
            // never drawing one, just as format_real renders it bare.
            let im = format_real(z.i);
            let sign = if im.starts_with('-') { "" } else { "+" };
            format!("{}{}{}i", format_real(z.r), sign, im)
        }
        RObject::Raw(values) => format!("{:02x}", values[index]),
        _ => "?".to_string(),
    }
}

/// GNU's cat numeric coercion exactly — the as.character lattice at the
/// session digits: significant-digit rounding through the %g window,
/// scientific outside [-4, digits), trailing zeros trimming exactly as
/// the coercion arranges.
pub fn format_cat_real_d(v: f64, digits: i32) -> String {
    // GNU's cat coercion exactly — formatReal's width comparison deciding
    // notation exactly as format.c arranges, fixed width winning ties
    // exactly as the strict-inequality arrangement arranges.
    format_real_scalar_d(v, digits.max(1))
}

/// Extract dimnames as unquoted row/column name vectors when present.
fn dimnames_of(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> (Option<Vec<String>>, Option<Vec<String>>) {
    let id = match crate::attrib::get_attrib(heap, interner, value, "dimnames") {
        Some(v) => v,
        None => return (None, None),
    };
    let items = match heap.object(id) {
        Some(RObject::List(items)) => items.clone(),
        _ => return (None, None),
    };
    let extract = |idx: usize| -> Option<Vec<String>> {
        let item = items.get(idx)?;
        match heap.object(*item) {
            // Empty vectors ride as absent exactly as GNU's NULL dimnames
            // entries — positional labels take their place.
            Some(RObject::String(values)) if !values.is_empty() => Some(
                values
                    .iter()
                    .map(|v| interner.string_text(*v).to_string())
                    .collect(),
            ),
            _ => None,
        }
    };
    (extract(0), extract(1))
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
    let row_names: Vec<String> = match crate::attrib::get_attrib(heap, interner, value, "row.names") {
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
        .and_then(|c| match heap.object(*c) {
            Some(RObject::Real(v)) => Some(v.len()),
            Some(RObject::Integer(v)) => Some(v.len()),
            Some(RObject::Logical(v)) => Some(v.len()),
            Some(RObject::String(v)) => Some(v.len()),
            _ => None,
        })
        .unwrap_or(0);
    // Per-column widths: widest of header and every cell.
    let mut widths: Vec<usize> = Vec::new();
    for (j, col) in items.iter().enumerate() {
        let mut width = col_names.get(j).map(|n| n.len()).unwrap_or(0);
        if let Some(column) = heap.object(*col) {
            for i in 0..nrow {
                width = width.max(format_cell(heap, interner, column, i).len());
            }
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
        let label = row_names.get(i).cloned().unwrap_or_else(|| (i + 1).to_string());
        out.push_str(&label);
        out.push_str(&" ".repeat(label_width - label.len() + 1));
        for (j, col) in items.iter().enumerate() {
            if j > 0 {
                out.push(' ');
            }
            let cell = match heap.object(*col) {
                Some(column) => format_cell(heap, interner, column, i),
                None => "?".to_string(),
            };
            out.push_str(&" ".repeat(widths[j] - cell.len()));
            out.push_str(&cell);
        }
    }
    out
}

fn is_difftime(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    crate::attrib::get_attrib(heap, interner, value, "class")
        .and_then(|id| match heap.object(id) {
            Some(RObject::String(vals)) => Some(vals.iter().any(|v| interner.string_text(*v) == "difftime")),
            _ => None,
        })
        .unwrap_or(false)
}

fn is_summary_default(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    crate::attrib::get_attrib(heap, interner, value, "class")
        .and_then(|id| match heap.object(id) {
            Some(RObject::String(vals)) => Some(vals.iter().any(|v| interner.string_text(*v) == "summaryDefault")),
            _ => None,
        })
        .unwrap_or(false)
}

fn is_factor(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    match crate::attrib::get_attrib(heap, interner, value, "class") {
        Some(id) => match heap.object(id) {
            Some(RObject::String(values)) => values
                .iter()
                .any(|v| interner.string_text(*v) == "factor"),
            _ => false,
        },
        None => false,
    }
}

/// `[1] b a b c` over unquoted labels, then `Levels: a b c` — NA codes
/// print as NA without a label exactly as GNU.
fn format_factor(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> String {
    let codes = match heap.object(value) {
        Some(RObject::Integer(values)) => values.clone(),
        _ => return "<factor>".to_string(),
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
    // GNU's NA-level rendering exactly: a level that IS the missing
    // marker — materialized when exclude omits NA — prints <NA> both in
    // the values and the levels line, distinct from missing codes' NA.
    let render_level = |l: &String| if l == "\0NA" { "<NA>".to_string() } else { l.clone() };
    let labels: Vec<String> = codes
        .iter()
        .map(|c| {
            if *c == crate::object::NA_INTEGER {
                "NA".to_string()
            } else {
                levels
                    .get((*c - 1) as usize)
                    .map(render_level)
                    .unwrap_or_else(|| "NA".to_string())
            }
        })
        .collect();
    let width = labels.iter().map(|l| l.len()).max().unwrap_or(0);
    let mut out = String::from("[1]");
    for label in &labels {
        out.push(' ');
        out.push_str(&" ".repeat(width - label.len()));
        out.push_str(label);
    }
    out.push_str("\nLevels:");
    for level in &levels {
        out.push(' ');
        out.push_str(&render_level(level));
    }
    out
}

