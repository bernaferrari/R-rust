use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::{NA_INTEGER, RObject};
use crate::unicode_width::display_width;

use super::super::number::{encode_real, format_real_params_d};
use super::format::format_element;
use super::matrix::{format_gnu_matrix, format_gnu_matrix_trunc};
use super::options::{atomic_len_for_print, numeric_option, string_is_na};
use super::string::escape_print_string;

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

pub(super) fn dimnames_full(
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

/// GNU's printNamedVector layout for one-dimensional arrays: names and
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
                        .unwrap_or("\0NA");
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

/// Format a dim-bearing atomic object through GNU's printarray.c layout.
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
            let type_name = match object {
                RObject::Logical(_) => "logical",
                RObject::Integer(_) => "integer",
                RObject::Real(_) => "double",
                RObject::Complex(_) => "complex",
                RObject::String(_) => "character",
                RObject::Raw(_) => "raw",
                RObject::List(_) => "list",
                RObject::Expression(_) => "expression",
                _ => "",
            };
            let dims_text = dims_usize
                .iter()
                .map(|d| d.to_string())
                .collect::<Vec<_>>()
                .join(" x ");
            if type_name.is_empty() {
                out.push_str(&format!("<{dims_text} array>\n"));
            } else {
                out.push_str(&format!("<{dims_text} array of {type_name}>\n"));
            }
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
