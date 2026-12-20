use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::{NA_INTEGER, RObject};

use super::super::deparse::{KEEPINTEGER, KEEPNA, NICE_NAMES};

// PrintLanguage uses DEFAULTDEPARSE. Only explicit deparse() includes
// showAttributes, which would wrap evaluated arguments in structure().
pub(super) const PRINT_LANGUAGE: u32 = KEEPINTEGER | KEEPNA | NICE_NAMES;

pub(super) fn index_width(n: usize) -> usize {
    (((n as f64) + 0.5).log10() + 1.0) as usize
}

pub(super) fn string_is_na(text: &str) -> bool {
    text == "\0NA"
}

/// One string option's first element — the temporary print controls share
/// the session option store exactly as GNU's R_PrintData initialization
/// and print.default override rules arrange.
pub(super) fn string_option(heap: &Heap, interner: &SymbolInterner, name: &str) -> Option<String> {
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

pub(super) fn logical_option(heap: &Heap, name: &str) -> bool {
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

pub(super) fn numeric_option(heap: &Heap, name: &str) -> Option<f64> {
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

pub(super) fn atomic_len_for_print(object: &RObject) -> usize {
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

pub(super) fn dim_attribute(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Option<Vec<i32>> {
    let dim_id = crate::attrib::get_attrib(heap, interner, value, "dim")?;
    match heap.object(dim_id) {
        Some(RObject::Integer(values)) => Some(values.clone()),
        Some(RObject::Real(values)) => Some(values.iter().map(|v| *v as i32).collect()),
        _ => None,
    }
}

/// The class attribute holds data.frame — the object shape test.
pub(super) fn is_data_frame(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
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

pub(super) fn is_difftime(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    crate::attrib::get_attrib(heap, interner, value, "class")
        .and_then(|id| match heap.object(id) {
            Some(RObject::String(vals)) => {
                Some(vals.iter().any(|v| interner.string_text(*v) == "difftime"))
            }
            _ => None,
        })
        .unwrap_or(false)
}

pub(super) fn is_summary_default(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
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

pub(super) use crate::attrib::is_factor;

/// GNU base `sQuote` for deprecation messages: the default TRUE
/// follows the oracle's UTF-8 locale, FALSE and NULL keep ASCII apostrophes,
/// and the TeX/UTF-8/explicit-character spellings override exactly as
/// base/R/character.R arranges.
pub fn squote_marks(heap: &Heap, interner: &SymbolInterner) -> (String, String) {
    let mut before = "'".to_string();
    let mut after = "'".to_string();
    let Some(&(_, option)) = heap
        .eval
        .options
        .iter()
        .find(|(key, _)| key == "useFancyQuotes")
    else {
        return (before, after);
    };
    match heap.object(option) {
        Some(RObject::Logical(values))
            if values.first() == Some(&1)
                && heap.io.native_encoding == crate::locale::NativeEncoding::Utf8 =>
        {
            before = "‘".to_string();
            after = "’".to_string();
        }
        Some(RObject::String(_)) => {
            let values = crate::attrib::string_vec(heap, interner, option);
            match values.first().map(String::as_str) {
                Some("TeX") => {
                    before = "`".to_string();
                    after = "'".to_string();
                }
                Some("UTF-8") => {
                    before = "‘".to_string();
                    after = "’".to_string();
                }
                _ => {}
            }
            if values.len() >= 4 {
                before = values[0].clone();
                after = values[1].clone();
            }
        }
        _ => {}
    }
    (before, after)
}
