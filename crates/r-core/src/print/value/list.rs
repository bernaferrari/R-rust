use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::{EncMark, InternedStr, SymbolInterner};
use crate::locale::NativeEncoding;
use crate::object::{NA_INTEGER, RObject, is_na_real};
use crate::unicode_width::display_width;

use super::super::deparse::deparse_name;
use super::super::number::{format_complex, format_real};
use super::array::dimnames_full;
use super::format::{format_attribute_blocks_in_context, format_value_in_context};
use super::options::{index_width, is_factor, string_is_na, string_option};
use super::string::{bytes_print_projection, escape_print_string, write_native_print_bytes};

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
    } else if crate::locale::visit_native_bytes(bytes, mark, native, |chunk| {
        let take = chunk.len().min(LIMIT - prefix.len());
        prefix.extend_from_slice(&chunk[..take]);
        prefix.len() < LIMIT
    })
    .is_err()
    {
        prefix = bytes_print_projection(&bytes[..bytes.len().min(LIMIT)]);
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
    let na_text = || string_option(heap, interner, "na.print").unwrap_or_else(|| "NA".to_string());
    match object {
        RObject::Nil => "NULL".to_string(),
        RObject::Logical(values) => {
            if values.len() == 1 {
                let v = values[0];
                if v == NA_INTEGER {
                    na_text()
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
                        na_text()
                    } else if let Some(levels_id) =
                        crate::attrib::get_attrib(heap, interner, item, "levels")
                        && let Some(RObject::String(levels)) = heap.object(levels_id)
                        && let Some(&sid) = levels.get((v - 1) as usize)
                    {
                        let text = interner.string_text(sid);
                        if text == "\0NA" {
                            na_text()
                        } else {
                            text.to_string()
                        }
                    } else {
                        na_text()
                    }
                } else {
                    format!("factor,{}", values.len())
                }
            } else if values.len() == 1 {
                let v = values[0];
                if v == NA_INTEGER {
                    na_text()
                } else {
                    v.to_string()
                }
            } else {
                format!("integer,{}", values.len())
            }
        }
        RObject::Real(values) => {
            if values.len() == 1 {
                if is_na_real(values[0]) {
                    na_text()
                } else {
                    format_real(values[0])
                }
            } else {
                format!("numeric,{}", values.len())
            }
        }
        RObject::Complex(values) => {
            if values.len() == 1 {
                if is_na_real(values[0].r) || is_na_real(values[0].i) {
                    na_text()
                } else {
                    format_complex(values[0])
                }
            } else {
                format!("complex,{}", values.len())
            }
        }
        RObject::String(values) => {
            if values.len() == 1 {
                if string_is_na(interner.string_text(values[0])) {
                    string_option(heap, interner, "na.print")
                        .unwrap_or_else(|| "\"NA\"".to_string())
                } else {
                    list_matrix_string(interner, values[0], heap.io.native_encoding)
                }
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
/// printStringMatrix's quote-free left-adjusted layout.
pub(super) fn format_list_matrix(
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

/// GNU's recursive list-print behavior exactly — nested list elements
/// print their components under the combined header path, `$name` for
/// named entries and `[[i]]` for positional ones exactly as
/// print.default arranges.
pub(super) fn format_list_items(
    heap: &Heap,
    interner: &SymbolInterner,
    items: &[ValueId],
    names: Option<&[String]>,
    prefix: &str,
    out: &mut String,
) {
    for (i, item) in items.iter().enumerate() {
        // GNU's print.c VECSXP format exactly: an empty or absent name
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
        // Nested plain lists recurse into the combined-header path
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
