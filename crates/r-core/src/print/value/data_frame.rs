use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::{NA_INTEGER, RObject};

use super::super::number::{encode_real, format_real_params_d};
use super::format::format_element;
use super::options::is_factor;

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
/// formatting is what makes c(0.5, 0.25) render 0.50/0.25.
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
pub(super) fn format_data_frame(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> String {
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
