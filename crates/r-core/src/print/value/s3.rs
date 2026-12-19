use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::RObject;

use super::super::deparse::deparse;
use super::super::number::format_real;
use super::format::format_attribute_blocks;
use super::options::{index_width, numeric_option, string_option};

/// Condition printing exactly as print.condition: the angle-bracket
/// rendering `<class in <call>: message>` — the call clause dropping
/// when NULL exactly as GNU — the class answering the first class.
pub(super) fn format_condition(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    classes: &[String],
) -> String {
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
    let class = classes
        .first()
        .cloned()
        .unwrap_or_else(|| "condition".to_string());
    format!("<{}{}: {}>", class, call_clause, message)
}

/// summaryDefault printing: GNU's two-row table — statistic names as
/// the header row, formatted values below, every column right-justified
/// to a uniform table-wide width with single-space separators.
pub(super) fn format_summary_default(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    object: &RObject,
) -> String {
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
    format!("{}\n{}", header_row.join(" "), value_row.join(" "))
}

/// POSIXct printing: classed epoch seconds display as quoted datetimes
/// carrying the tzone suffix exactly as print.POSIXct.
pub(super) fn format_posixct(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    object: &RObject,
) -> String {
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
    out
}

/// Date printing: classed day counts display as quoted ISO strings
/// exactly as print.Date — a character-vector rendering of the civil
/// dates.
pub(super) fn format_date(
    _heap: &Heap,
    _interner: &SymbolInterner,
    _value: ValueId,
    object: &RObject,
) -> String {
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
    out
}

/// difftime printing: the unclassed numeric prints inside the "Time
/// difference of N units" phrasing exactly as print.difftime.
pub(super) fn format_difftime(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    object: &RObject,
) -> String {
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
    format!("Time difference of {amount} {unit}")
}

pub(super) fn format_factor(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> String {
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
