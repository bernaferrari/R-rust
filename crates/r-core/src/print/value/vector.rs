use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::{NA_INTEGER, RObject};
use crate::unicode_width::display_width;

use super::super::number::{
    decimals_used, encode_real, fixed_exact, format_real, format_real_params_d,
};
use super::format::{format_attribute_blocks_in_context, format_element};
use super::options::{index_width, numeric_option, string_is_na, string_option};
use super::string::{character_format_width, encode_character_field, escape_print_string};

pub(super) fn format_atomic_vector(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    object: &RObject,
    length: usize,
    tag_context: &str,
) -> String {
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
    // GNU's max.print rule exactly: vectors print at most max entries,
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
            let out_dec = string_option(heap, interner, "OutDec")
                .filter(|s| s.chars().count() == 1)
                .unwrap_or_else(|| ".".to_string());
            let printed = &values[..n_print.min(values.len())];
            let (w, d, e) = format_real_params_d(printed, print_digits);
            printed
                .iter()
                .map(|&v| {
                    if crate::object::is_na_real(v) {
                        na_text.to_string()
                    } else {
                        let text = encode_real(v, w, d, e).trim_start().to_string();
                        if out_dec != "." {
                            text.replace('.', &out_dec)
                        } else {
                            text
                        }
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
                        let cell_width = uniform.min(999);
                        out.push_str(&" ".repeat(cell_width.saturating_sub(encoded_width)));
                        out.push_str(element);
                        out.push_str(&" ".repeat(print_gap));
                    }
                }
                pos = end;
            }
        }
        None => {
            let is_string = matches!(object, RObject::String(_));
            // GNU's printvector width calculation exactly: line width is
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
