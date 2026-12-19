use crate::heap::Heap;
use crate::intern::SymbolInterner;
use crate::object::{NA_INTEGER, RObject};
use crate::unicode_width::display_width;

use super::super::number::{encode_real, format_real_params_d};
use super::array::ArrayPrintOptions;
use super::format::format_element;
use super::options::{
    atomic_len_for_print, index_width, numeric_option, string_is_na, string_option,
};
use super::string::{encode_character_field, escape_print_string};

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
        let (mut data_width, mut decimals, mut scientific) =
            if nrow == 0 || base >= atomic_len_for_print(object) {
                (0, 0, 0)
            } else {
                match object {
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
                            .filter(|z| {
                                !crate::object::is_na_real(z.r) && !crate::object::is_na_real(z.i)
                            })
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
pub(super) fn format_gnu_matrix(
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
/// use_nc logic arranges — the matrix-level max.print walk and the
/// omission message both belong to the calling slice loop then, never to
/// the individual matrix.
#[allow(clippy::too_many_arguments)]
pub(super) fn format_gnu_matrix_trunc(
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
                if idx >= atomic_len_for_print(object) {
                    continue;
                }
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
