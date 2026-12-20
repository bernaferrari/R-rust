//! GNU par.c's `Specify` (via par-common.c) and `Query` value handling:
//! every settable parameter is validated and normalized exactly as the C
//! code coerces it, so later queries return GNU's typed renderings
//! (colour names, line-type names, integer fonts, ...).

use r_core::eval::{EvalError, RSignal};
use r_core::graphics::layout::ParValue;
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::{NA_INTEGER, RObject};
use r_core::prim::{parvalue_of, vector_length};

/// GNU's `.Pars` in its exact order (graphics/R/par.R).
pub const GNU_PARS: &[&str] = &[
    "xlog",
    "ylog",
    "adj",
    "ann",
    "ask",
    "bg",
    "bty",
    "cex",
    "cex.axis",
    "cex.lab",
    "cex.main",
    "cex.sub",
    "cin",
    "col",
    "col.axis",
    "col.lab",
    "col.main",
    "col.sub",
    "cra",
    "crt",
    "csi",
    "cxy",
    "din",
    "err",
    "family",
    "fg",
    "fig",
    "fin",
    "font",
    "font.axis",
    "font.lab",
    "font.main",
    "font.sub",
    "lab",
    "las",
    "lend",
    "lheight",
    "ljoin",
    "lmitre",
    "lty",
    "lwd",
    "mai",
    "mar",
    "mex",
    "mfcol",
    "mfg",
    "mfrow",
    "mgp",
    "mkh",
    "new",
    "oma",
    "omd",
    "omi",
    "page",
    "pch",
    "pin",
    "plt",
    "ps",
    "pty",
    "smo",
    "srt",
    "tck",
    "tcl",
    "usr",
    "xaxp",
    "xaxs",
    "xaxt",
    "xpd",
    "yaxp",
    "yaxs",
    "yaxt",
    "ylbias",
];

/// GNU's `.Pars.readonly`.
pub const GNU_PARS_READONLY: &[&str] = &["cin", "cra", "csi", "cxy", "din", "page"];

/// par.c's ParTable code: 0/1 settable, 2 read-only, -2 obsolete,
/// -3 high-level-only, -1 unknown.
pub fn par_code(name: &str) -> i32 {
    match name {
        "cin" | "cra" | "csi" | "cxy" | "din" | "page" => 2,
        "gamma" | "type" | "tmag" => -2,
        "asp" | "main" | "sub" | "xlab" | "ylab" | "xlim" | "ylim" => -3,
        "csy" => 0,
        _ if GNU_PARS.contains(&name) => 0,
        _ => -1,
    }
}

pub(crate) fn par_error(what: &str) -> RSignal {
    RSignal::error(EvalError::Condition(format!(
        "invalid value specified for graphical parameter \"{what}\""
    )))
}

pub(crate) fn length_check(
    heap: &Heap,
    what: &str,
    value: ValueId,
    n: usize,
) -> Result<(), RSignal> {
    if vector_length(heap, value).unwrap_or(0) != n {
        return Err(RSignal::error(EvalError::Condition(format!(
            "graphical parameter \"{what}\" has the wrong length"
        ))));
    }
    Ok(())
}

/// asReal on the first element.
pub(crate) fn as_real(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> f64 {
    let na = f64::from_bits(r_core::object::NA_REAL_BITS);
    match heap.object(value) {
        Some(RObject::String(values)) => values
            .first()
            .and_then(|s| interner.string_text(*s).trim().parse::<f64>().ok())
            .unwrap_or(na),
        Some(RObject::Logical(values)) if values.first() == Some(&NA_INTEGER) => na,
        _ => r_core::prim::first_real(heap, value).unwrap_or(na),
    }
}

/// asInteger on the first element.
pub(crate) fn as_integer(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> i32 {
    match heap.object(value) {
        Some(RObject::Integer(v) | RObject::Logical(v)) => v.first().copied().unwrap_or(NA_INTEGER),
        _ => {
            let x = as_real(heap, interner, value);
            if x.is_finite() && x.abs() < 2147483648.0 {
                x.trunc() as i32
            } else {
                NA_INTEGER
            }
        }
    }
}

/// asLogical on the first element.
pub(crate) fn as_logical(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> i32 {
    match heap.object(value) {
        Some(RObject::Logical(v)) => v.first().copied().unwrap_or(NA_INTEGER),
        Some(RObject::Integer(v)) => match v.first() {
            Some(&x) if x != NA_INTEGER => i32::from(x != 0),
            _ => NA_INTEGER,
        },
        Some(RObject::String(v)) => match v.first().map(|s| interner.string_text(*s)) {
            Some("TRUE" | "true" | "T" | "True") => 1,
            Some("FALSE" | "false" | "F" | "False") => 0,
            _ => NA_INTEGER,
        },
        _ => {
            let x = as_real(heap, interner, value);
            if x.is_nan() {
                NA_INTEGER
            } else {
                i32::from(x != 0.0)
            }
        }
    }
}

pub(crate) fn reals(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Vec<f64> {
    match heap.object(value) {
        Some(RObject::String(values)) => values
            .iter()
            .map(|s| {
                interner
                    .string_text(*s)
                    .trim()
                    .parse::<f64>()
                    .unwrap_or(f64::from_bits(r_core::object::NA_REAL_BITS))
            })
            .collect(),
        _ => r_core::prim::reals_of_value(heap, value).unwrap_or_default(),
    }
}

pub(crate) fn integers(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Vec<i32> {
    match heap.object(value) {
        Some(RObject::Integer(v) | RObject::Logical(v)) => v.clone(),
        _ => reals(heap, interner, value)
            .into_iter()
            .map(|x| {
                if x.is_finite() && x.abs() < 2147483648.0 {
                    x.trunc() as i32
                } else {
                    NA_INTEGER
                }
            })
            .collect(),
    }
}

fn first_string(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Option<String> {
    match heap.object(value) {
        Some(RObject::String(values)) => {
            values.first().map(|s| interner.string_text(*s).to_owned())
        }
        _ => None,
    }
}

/// The current palette as colour names (R 4 default when unset).
fn palette_names(heap: &Heap) -> Vec<String> {
    if heap.graphics.palette.is_empty() {
        r_core::support::colors::DEFAULT_PALETTE
            .iter()
            .map(|s| s.to_string())
            .collect()
    } else {
        heap.graphics.palette.clone()
    }
}

/// col2name of a packed colour exactly as colors.c renders it.
pub(crate) fn rgba_name(r: u32, g: u32, b: u32, a: u32) -> String {
    let code = u32::from_le_bytes([r as u8, g as u8, b as u8, a as u8]);
    crate::colors::palette_name(code)
}

/// RGBpar3(x, i, bg) rendered through col2name: the stored-and-queried
/// colour of one par() colour parameter.
pub(crate) fn rgbpar_name(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    what: &str,
) -> Result<String, RSignal> {
    let bg = || match heap.graphics.query("bg") {
        Some(ParValue::String(name)) => name,
        _ => "transparent".to_string(),
    };
    match heap.object(value) {
        Some(RObject::String(values)) => {
            let Some(first) = values.first() else {
                return Err(par_error(what));
            };
            let text = interner.string_text(*first);
            if text == "NA" || text == "\u{0}NA" {
                return Ok("transparent".into());
            }
            // Numeric strings index the palette exactly as str2col.
            if let Ok(index) = text.parse::<i32>() {
                return palette_index_name(heap, index, &bg);
            }
            match crate::colors::resolve_named_color(text) {
                Some((r, g, b, a)) => Ok(rgba_name(r, g, b, a)),
                None => Err(RSignal::error(EvalError::Condition(format!(
                    "invalid color name '{text}'"
                )))),
            }
        }
        Some(RObject::Logical(v)) | Some(RObject::Integer(v)) => match v.first() {
            Some(&NA_INTEGER) => Ok("transparent".into()),
            Some(&index) => palette_index_name(heap, index, &bg),
            None => Err(par_error(what)),
        },
        Some(RObject::Real(v)) => match v.first() {
            Some(x) if !x.is_finite() => Ok("transparent".into()),
            Some(&x) => palette_index_name(heap, x as i32, &bg),
            None => Err(par_error(what)),
        },
        _ => Err(par_error(what)),
    }
}

fn palette_index_name(heap: &Heap, index: i32, bg: &dyn Fn() -> String) -> Result<String, RSignal> {
    if index < 0 {
        return Err(RSignal::error(EvalError::Condition(format!(
            "numerical color values must be >= 0, found {index}"
        ))));
    }
    if index == 0 {
        return Ok(bg());
    }
    let palette = palette_names(heap);
    let name = &palette[(index as usize - 1) % palette.len()];
    match crate::colors::resolve_named_color(name) {
        Some((r, g, b, a)) => Ok(rgba_name(r, g, b, a)),
        None => Ok(name.clone()),
    }
}

const LTY_NAMES: [(&str, u32); 7] = [
    ("blank", 0xFFFF_FFFF),
    ("solid", 0),
    ("dashed", 0x44),
    ("dotted", 0x31),
    ("dotdash", 0x3431),
    ("longdash", 0x37),
    ("twodash", 0x2622),
];

/// GE_LTYpar followed by GE_LTYget: the stored rendering of an lty.
pub(crate) fn lty_name(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Result<String, RSignal> {
    lty_at(heap, interner, value, 0)
}

pub(crate) fn lty_at(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    index: usize,
) -> Result<String, RSignal> {
    let invalid = || RSignal::error(EvalError::Condition("invalid line type".to_string()));
    let code: u32 = match heap.object(value) {
        Some(RObject::String(values)) => {
            let text = values
                .get(index)
                .map(|s| interner.string_text(*s))
                .ok_or_else(invalid)?;
            let text = if text == "\0NA" { "NA" } else { text };
            if let Some((_, code)) = LTY_NAMES.iter().find(|(name, _)| *name == text) {
                *code
            } else {
                let len = text.len();
                if !((2..=8).contains(&len) && len % 2 == 0) {
                    return Err(RSignal::error(EvalError::Condition(
                        "invalid line type: must be length 2, 4, 6 or 8".to_string(),
                    )));
                }
                let mut code = 0u32;
                let mut shift = 0;
                for ch in text.chars() {
                    let digit = ch.to_digit(16).ok_or_else(|| {
                        RSignal::error(EvalError::Condition(
                            "invalid hex digit in 'color' or 'lty'".to_string(),
                        ))
                    })?;
                    if digit == 0 {
                        return Err(RSignal::error(EvalError::Condition(
                            "invalid line type: zeroes are not allowed".to_string(),
                        )));
                    }
                    code |= digit << shift;
                    shift += 4;
                }
                code
            }
        }
        Some(object) => {
            let x = r_core::altrep::real_elt(object, index)
                .or_else(|| r_core::altrep::int_elt(object, index).map(f64::from))
                .ok_or_else(invalid)?;
            if !x.is_finite() || x < 0.0 {
                return Err(invalid());
            }
            let code = x as i64;
            if code > 0 {
                LTY_NAMES[((code - 1) % 6 + 1) as usize].1
            } else {
                LTY_NAMES[0].1
            }
        }
        _ => return Err(invalid()),
    };
    if let Some((name, _)) = LTY_NAMES.iter().find(|(_, c)| *c == code) {
        return Ok((*name).to_owned());
    }
    let mut out = String::new();
    let mut rest = code;
    while rest & 0xF != 0 {
        out.push(char::from_digit(rest & 0xF, 16).unwrap_or('0'));
        rest >>= 4;
    }
    Ok(out)
}

/// GE_LENDpar / GE_LJOINpar followed by their getters.
fn line_end_join(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    names: [&str; 3],
    what: &str,
) -> Result<String, RSignal> {
    let invalid = || {
        RSignal::error(EvalError::Condition(format!(
            "invalid line {what} specification"
        )))
    };
    match heap.object(value) {
        Some(RObject::String(values)) => {
            let text = values
                .first()
                .map(|s| interner.string_text(*s))
                .ok_or_else(invalid)?;
            names
                .iter()
                .find(|name| **name == text)
                .map(|name| (*name).to_owned())
                .ok_or_else(invalid)
        }
        Some(RObject::Integer(_) | RObject::Logical(_) | RObject::Real(_)) => {
            let x = as_real(heap, interner, value);
            if !x.is_finite() || x < 0.0 {
                return Err(invalid());
            }
            let code = x as usize;
            if code > 2 {
                return Err(invalid());
            }
            Ok(names[code].to_owned())
        }
        _ => Err(invalid()),
    }
}

/// GEstring_to_pch: the first character's code point.
fn string_to_pch(text: &str) -> i32 {
    match text.chars().next() {
        None => NA_INTEGER,
        Some(ch) => ch as i32,
    }
}

/// Query's pch rendering: printable ASCII as a one-character string.
fn pch_value(code: i32) -> ParValue {
    if (32..=127).contains(&code) {
        ParValue::String(char::from_u32(code as u32).unwrap_or(' ').to_string())
    } else {
        ParValue::Integer(vec![code])
    }
}

pub(crate) fn axis_char(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    what: &str,
    allowed: &[char],
) -> Result<ParValue, RSignal> {
    let text = first_string(heap, interner, value).ok_or_else(|| par_error(what))?;
    let first = text.chars().next().ok_or_else(|| par_error(what))?;
    if allowed.contains(&first) {
        Ok(ParValue::String(first.to_string()))
    } else {
        Err(par_error(what))
    }
}

/// par-common.c validates both persistent and inline xaxp/yaxp settings.
pub(crate) fn axis_parameters(
    heap: &Heap,
    what: &str,
    value: ValueId,
    values: &[f64],
) -> Result<[f64; 3], RSignal> {
    length_check(heap, what, value, 3)?;
    let &[lo, hi, count] = values else {
        return Err(par_error(what));
    };
    if !lo.is_finite() || !hi.is_finite() {
        return Err(par_error(what));
    }
    let n = count as i32;
    let log = heap
        .graphics
        .logical_override(if what == "xaxp" { "xlog" } else { "ylog" });
    if n == NA_INTEGER || n == 0 || (log && n > 4) || (!log && n < 0) {
        return Err(par_error(what));
    }
    Ok([lo, hi, f64::from(n)])
}

/// Specify (par.c + par-common.c, FOR_PAR): validate, normalize and
/// store one parameter. Warnings land in the session's warning sink.
pub fn specify(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    what: &str,
    value: ValueId,
) -> Result<(), RSignal> {
    if par_code(what) == 2 {
        warn(
            heap,
            format!("graphical parameter \"{what}\" cannot be set"),
        );
        return Ok(());
    }
    if par_code(what) < 0 {
        return Ok(());
    }
    let real1 = |heap: &Heap, interner: &SymbolInterner| -> Result<f64, RSignal> {
        length_check(heap, what, value, 1)?;
        Ok(as_real(heap, interner, value))
    };
    let pos_real = |x: f64| -> Result<f64, RSignal> {
        if !x.is_finite() || x <= 0.0 {
            Err(par_error(what))
        } else {
            Ok(x)
        }
    };
    let stored: ParValue = match what {
        "adj" => {
            let x = real1(heap, interner)?;
            if !x.is_finite() || !(0.0..=1.0).contains(&x) {
                return Err(par_error(what));
            }
            ParValue::Real(vec![x])
        }
        "ann" | "ask" => {
            length_check(heap, what, value, 1)?;
            let ix = as_logical(heap, interner, value);
            let flag = if what == "ask" { ix == 1 } else { ix != 0 };
            ParValue::Logical(vec![i32::from(flag)])
        }
        "bg" | "col" | "col.main" | "col.lab" | "col.sub" | "col.axis" | "fg" => {
            length_check(heap, what, value, 1)?;
            let name = rgbpar_name(heap, interner, value, what)?;
            if what == "fg" {
                heap.graphics
                    .apply("col", &ParValue::String(name.clone()))
                    .map_err(|m| RSignal::error(EvalError::Condition(m)))?;
            }
            if what == "bg" {
                heap.graphics
                    .apply("new", &ParValue::Logical(vec![0]))
                    .map_err(|m| RSignal::error(EvalError::Condition(m)))?;
            }
            ParValue::String(name)
        }
        "bty" => {
            length_check(heap, what, value, 1)?;
            axis_char(
                heap,
                interner,
                value,
                what,
                &['o', 'O', 'l', 'L', '7', 'c', 'C', '[', ']', 'u', 'U', 'n'],
            )?
        }
        "cex" => {
            let x = pos_real(real1(heap, interner)?)?;
            ParValue::Real(vec![x])
        }
        "cex.main" | "cex.lab" | "cex.sub" | "cex.axis" | "lheight" | "mkh" => {
            ParValue::Real(vec![pos_real(real1(heap, interner)?)?])
        }
        "crt" | "srt" => {
            let x = real1(heap, interner)?;
            if !x.is_finite() {
                return Err(par_error(what));
            }
            ParValue::Real(vec![x])
        }
        "err" => {
            length_check(heap, what, value, 1)?;
            let ix = as_integer(heap, interner, value);
            if ix == 0 || ix == -1 {
                ParValue::Integer(vec![ix])
            } else {
                return Err(par_error(what));
            }
        }
        "family" => {
            let text = match heap.object(value) {
                Some(RObject::String(values)) => values.first().map(|s| {
                    if interner.string_text(*s) == "\u{0}NA" {
                        String::new()
                    } else {
                        interner.string_text(*s).to_owned()
                    }
                }),
                _ => None,
            };
            length_check(heap, what, value, 1)?;
            let text = text.unwrap_or_default();
            if text.len() > 200 {
                return Err(RSignal::error(EvalError::Condition(
                    "graphical parameter 'family' has a maximum length of 200 bytes".into(),
                )));
            }
            ParValue::String(text)
        }
        "font" | "font.main" | "font.lab" | "font.sub" | "font.axis" => {
            length_check(heap, what, value, 1)?;
            let ix = as_integer(heap, interner, value);
            if ix == NA_INTEGER || ix <= 0 {
                return Err(par_error(what));
            }
            ParValue::Integer(vec![ix])
        }
        "lab" => {
            let v = integers(heap, interner, value);
            length_check(heap, what, value, 3)?;
            if v[0] == NA_INTEGER || v[0] <= 0 || v[1] == NA_INTEGER || v[1] <= 0 {
                return Err(par_error(what));
            }
            if v[2] == NA_INTEGER || v[2] < 0 {
                return Err(par_error(what));
            }
            ParValue::Integer(v)
        }
        "las" => {
            length_check(heap, what, value, 1)?;
            let ix = as_integer(heap, interner, value);
            if (0..=3).contains(&ix) {
                ParValue::Integer(vec![ix])
            } else {
                return Err(par_error(what));
            }
        }
        "lend" => {
            length_check(heap, what, value, 1)?;
            ParValue::String(line_end_join(
                heap,
                interner,
                value,
                ["round", "butt", "square"],
                "end",
            )?)
        }
        "ljoin" => {
            length_check(heap, what, value, 1)?;
            ParValue::String(line_end_join(
                heap,
                interner,
                value,
                ["round", "mitre", "bevel"],
                "join",
            )?)
        }
        "lmitre" => {
            let x = pos_real(real1(heap, interner)?)?;
            if x < 1.0 {
                return Err(par_error(what));
            }
            ParValue::Real(vec![x])
        }
        "lty" => {
            length_check(heap, what, value, 1)?;
            ParValue::String(lty_name(heap, interner, value)?)
        }
        "lwd" => ParValue::Real(vec![pos_real(real1(heap, interner)?)?]),
        "mgp" => {
            let v = reals(heap, interner, value);
            length_check(heap, what, value, 3)?;
            if v.iter().any(|x| !x.is_finite()) {
                return Err(par_error(what));
            }
            if v[0] * v[1] < 0.0 || v[0] * v[2] < 0.0 {
                warn(heap, "`mgp[1:3]' are of differing sign".to_string());
            }
            ParValue::Real(v)
        }
        "pch" => {
            length_check(heap, what, value, 1)?;
            let ix = match heap.object(value) {
                Some(RObject::String(values)) => values
                    .first()
                    .map(|s| string_to_pch(interner.string_text(*s)))
                    .unwrap_or(NA_INTEGER),
                Some(RObject::Integer(_) | RObject::Real(_) | RObject::Logical(_)) => {
                    as_integer(heap, interner, value)
                }
                _ => return Err(par_error(what)),
            };
            if ix == NA_INTEGER {
                return Err(par_error(what));
            }
            pch_value(ix)
        }
        "smo" => {
            let x = real1(heap, interner)?;
            if !x.is_finite() || x < 0.0 {
                return Err(par_error(what));
            }
            ParValue::Real(vec![x.trunc()])
        }
        "tck" | "tcl" => {
            let x = real1(heap, interner)?;
            let other = if what == "tck" { "tcl" } else { "tck" };
            let other_now = match heap.graphics.query(other) {
                Some(ParValue::Real(v)) => v.first().copied().unwrap_or(f64::NAN),
                _ => f64::NAN,
            };
            let na = f64::from_bits(r_core::object::NA_REAL_BITS);
            let other_new = if x.is_finite() {
                Some(na)
            } else if !other_now.is_finite() {
                Some(if what == "tck" { -0.5 } else { -0.01 })
            } else {
                None
            };
            if let Some(other_value) = other_new {
                heap.graphics
                    .apply(other, &ParValue::Real(vec![other_value]))
                    .map_err(|m| RSignal::error(EvalError::Condition(m)))?;
            }
            ParValue::Real(vec![x])
        }
        "xaxp" | "yaxp" => {
            let values = reals(heap, interner, value);
            ParValue::Real(axis_parameters(heap, what, value, &values)?.to_vec())
        }
        "xaxs" | "yaxs" => axis_char(heap, interner, value, what, &['s', 'e', 'i', 'r', 'd'])?,
        "xaxt" | "yaxt" => axis_char(heap, interner, value, what, &['s', 'l', 't', 'n'])?,
        "xpd" => {
            length_check(heap, what, value, 1)?;
            let ix = as_integer(heap, interner, value);
            ParValue::Logical(vec![if ix == NA_INTEGER {
                NA_INTEGER
            } else {
                i32::from(ix != 0)
            }])
        }
        "xlog" | "ylog" => {
            length_check(heap, what, value, 1)?;
            let ix = as_logical(heap, interner, value);
            if ix == NA_INTEGER {
                return Err(par_error(what));
            }
            ParValue::Logical(vec![i32::from(ix != 0)])
        }
        "ylbias" => ParValue::Real(vec![real1(heap, interner)?]),
        "ps" => {
            length_check(heap, what, value, 1)?;
            let ix = as_integer(heap, interner, value);
            if ix == NA_INTEGER || ix < 0 {
                return Err(par_error(what));
            }
            ParValue::Integer(vec![ix])
        }
        "new" => {
            length_check(heap, what, value, 1)?;
            let ix = as_logical(heap, interner, value);
            if !heap.graphics.frame_started() {
                if ix != 0 {
                    warn(heap, "calling par(new=TRUE) with no plot".to_string());
                }
                return Ok(());
            }
            ParValue::Logical(vec![i32::from(ix != 0)])
        }
        "usr" => {
            let v = reals(heap, interner, value);
            length_check(heap, what, value, 4)?;
            if v.iter().any(|x| !x.is_finite()) || v[0] == v[1] || v[2] == v[3] {
                return Err(par_error(what));
            }
            heap.graphics
                .apply("usr", &ParValue::Real(v.clone()))
                .map_err(|m| RSignal::error(EvalError::Condition(m)))?;
            // GSetupAxis(1/2): GPretty over gpptr->usr (data units).
            for is_x in [true, false] {
                let log = heap
                    .graphics
                    .logical_override(if is_x { "xlog" } else { "ylog" });
                let (lo, hi) = if is_x { (v[0], v[1]) } else { (v[2], v[3]) };
                let (mut lo, mut hi) = if log {
                    (10f64.powf(lo), 10f64.powf(hi))
                } else {
                    (lo, hi)
                };
                let mut n = match heap.graphics.query("lab") {
                    Some(ParValue::Integer(lab)) if lab.len() == 3 => {
                        if is_x {
                            lab[0]
                        } else {
                            lab[1]
                        }
                    }
                    _ => 5,
                };
                let mut warnings = Vec::new();
                r_core::graphics::axis_scales::ge_pretty(&mut lo, &mut hi, &mut n, &mut warnings)
                    .map_err(|m| RSignal::error(EvalError::Condition(m)))?;
                for message in warnings {
                    warn(heap, message);
                }
                heap.graphics.set_axp(is_x, [lo, hi, f64::from(n)]);
            }
            return Ok(());
        }
        "pty" => {
            let text = first_string(heap, interner, value).ok_or_else(|| par_error(what))?;
            match text.chars().next() {
                Some('m') => ParValue::String("m".into()),
                Some('s') => ParValue::String("s".into()),
                _ => return Err(par_error(what)),
            }
        }
        // The region-coupled cascade validates its own inputs.
        _ => {
            let coerced = match what {
                "mai" | "mar" | "oma" | "omd" | "omi" | "fig" | "fin" | "pin" | "plt" => {
                    ParValue::Real(reals(heap, interner, value))
                }
                "mfrow" | "mfcol" | "mfg" => ParValue::Integer(integers(heap, interner, value)),
                _ => parvalue_of(heap, interner, value).ok_or_else(|| par_error(what))?,
            };
            let warnings = heap
                .graphics
                .apply(what, &coerced)
                .map_err(|m| RSignal::error(EvalError::Condition(m)))?;
            for message in warnings {
                warn(heap, message);
            }
            return Ok(());
        }
    };
    heap.graphics
        .apply(what, &stored)
        .map_err(|m| RSignal::error(EvalError::Condition(m)))?;
    Ok(())
}

/// Query (par.c): the typed value of one parameter, NULL plus GNU's
/// warning for unknown or obsolete names.
pub fn query(heap: &mut Heap, interner: &mut SymbolInterner, what: &str) -> ValueId {
    match par_code(what) {
        -2 => {
            warn(heap, format!("graphical parameter \"{what}\" is obsolete"));
            return ValueId::NIL;
        }
        -1 | -3 => {
            warn(heap, format!("\"{what}\" is not a graphical parameter"));
            return ValueId::NIL;
        }
        _ => {}
    }
    match heap.graphics.query(what) {
        Some(value) => crate::par::parvalue_obj(heap, interner, value),
        None => ValueId::NIL,
    }
}

pub(crate) fn warn(heap: &mut Heap, message: String) {
    r_math::error::warn_message_to(&message, &mut heap.math.warnings);
}
