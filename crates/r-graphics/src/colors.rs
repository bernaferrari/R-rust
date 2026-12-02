//! Color construction, conversion, palettes, and color-space transforms.
//! This corresponds to GNU grDevices' `colors.c` surface: hsv/gray/rgb,
//! color ramps, named colors, col2rgb, palette, hcl, adjustcolor, and
//! rgb2hsv.

use r_core::attrib::{get_attrib, string_vec};
use r_core::eval::{EvalError, EvalResult, RSignal};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{copy_with_attrib, eval_matched_args, reals_of_value, vector_length};
use r_core::primitive_ids::{CM_COLORS, HEAT_COLORS, RAINBOW, TERRAIN_COLORS, TOPO_COLORS};

/// GNU's hsv2rgb exactly as colors.c — modf in the same fp order,
/// the sector table verbatim, intensities scaling (255*x + 0.5)
/// truncated exactly as ScaleColor.
pub fn gnu_hsv2rgb(h: f64, s: f64, v: f64) -> (u32, u32, u32) {
    let h6 = h * 6.0;
    let f = h6.fract();
    let i = (h6.trunc() as i64).rem_euclid(6);
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    let (r, g, b) = match i {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    let scale = |x: f64| -> u32 { (255.0 * x + 0.5) as u32 };
    (scale(r), scale(g), scale(b))
}

pub fn hex_rgb(r: u32, g: u32, b: u32) -> String {
    format!("#{:02X}{:02X}{:02X}", r, g, b)
}

/// GNU's seq.int(from, to, length.out) — integer index times by,
/// exactly as the C sequence generator's fp order.
pub fn gnu_seq(from: f64, to: f64, n: usize) -> Vec<f64> {
    if n == 0 {
        return Vec::new();
    }
    if n == 1 {
        return vec![from];
    }
    let by = (to - from) / (n as f64 - 1.0);
    (0..n).map(|i| from + i as f64 * by).collect()
}

/// hsv(h, s, v) — recycling exactly as GNU's longest-rule.
pub fn hsv_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["h", "s", "v", "alpha"])?;
    let channel = |index: usize, default: f64| -> Vec<f64> {
        match slots[index] {
            Some(v) => reals_of_value(heap, v).unwrap_or_default(),
            None => vec![default],
        }
    };
    let hs = channel(0, 1.0);
    let ss = channel(1, 1.0);
    let vs = channel(2, 1.0);
    let n = hs.len().max(ss.len()).max(vs.len());
    if n == 0 {
        return Ok(heap.alloc(RObject::String(Vec::new())));
    }
    let out: Vec<r_core::intern::InternedStr> = (0..n)
        .map(|i| {
            let (r, g, b) = gnu_hsv2rgb(hs[i % hs.len()], ss[i % ss.len()], vs[i % vs.len()]);
            interner.intern_string(&hex_rgb(r, g, b))
        })
        .collect();
    Ok(heap.alloc(RObject::String(out)))
}

/// gray(level) — GNU's rgb(level, level, level) exactly.
pub fn gray_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["level", "alpha"])?;
    let levels = match slots[0] {
        Some(v) => reals_of_value(heap, v).map_err(RSignal::from)?,
        None => Vec::new(),
    };
    let out: Vec<r_core::intern::InternedStr> = levels
        .iter()
        .map(|&lv| {
            let scaled = (255.0 * lv + 0.5) as u32;
            interner.intern_string(&hex_rgb(scaled, scaled, scaled))
        })
        .collect();
    Ok(heap.alloc(RObject::String(out)))
}

/// The color-ramp generators exactly as GNU's colorstuff.R — each a
/// composition of hsv over exact sequence expressions.
pub fn color_ramp_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    op: r_core::primitive_ids::PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["n", "s", "v", "start", "end", "alpha", "rev"],
    )?;
    let n = slots[0]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(0.0) as usize;
    if n == 0 {
        return Ok(heap.alloc(RObject::String(Vec::new())));
    }
    let emit = |_heap: &mut Heap,
                interner: &mut SymbolInterner,
                triples: &[(f64, f64, f64)]|
     -> Vec<r_core::intern::InternedStr> {
        triples
            .iter()
            .map(|&(h, s, v)| {
                let (r, g, b) = gnu_hsv2rgb(h, s, v);
                interner.intern_string(&hex_rgb(r, g, b))
            })
            .collect()
    };
    let _ = heap;
    let mut colors: Vec<(f64, f64, f64)> = Vec::new();
    match op {
        RAINBOW => {
            let s = slots[1]
                .and_then(|v| reals_of_value(heap, v).ok())
                .and_then(|r| r.first().copied())
                .unwrap_or(1.0);
            let v = slots[2]
                .and_then(|v| reals_of_value(heap, v).ok())
                .and_then(|r| r.first().copied())
                .unwrap_or(1.0);
            let start = slots[3]
                .and_then(|v| reals_of_value(heap, v).ok())
                .and_then(|r| r.first().copied())
                .unwrap_or(0.0);
            let end = slots[4]
                .and_then(|v| reals_of_value(heap, v).ok())
                .and_then(|r| r.first().copied())
                .unwrap_or((n.max(1) as f64 - 1.0) / n as f64);
            // seq.int(start, (start > end)*1 + end) %% 1 exactly as GNU.
            let target = if start > end { 1.0 + end } else { end };
            for h in gnu_seq(start, target, n) {
                colors.push((h - h.floor(), s, v));
            }
        }
        HEAT_COLORS => {
            // rainbow(i, start=0, end=1/6) then fading-saturation yellows
            // exactly as GNU's two-part composition.
            let j = n / 4;
            let i = n - j;
            for h in gnu_seq(0.0, 1.0 / 6.0, i) {
                colors.push((h, 1.0, 1.0));
            }
            if j > 0 {
                let sats = gnu_seq(1.0 - 1.0 / (2.0 * j as f64), 1.0 / (2.0 * j as f64), j);
                for s in sats {
                    colors.push((1.0 / 6.0, s, 1.0));
                }
            }
        }
        TERRAIN_COLORS => {
            let k = n / 2;
            // First half green-to-tan, second half continuing to
            // near-white exactly as GNU's split sequences with the
            // overlapping first element dropped.
            let h1 = gnu_seq(4.0 / 12.0, 2.0 / 12.0, k);
            let s1 = gnu_seq(1.0, 1.0, k);
            let v1 = gnu_seq(0.65, 0.9, k);
            for idx in 0..k {
                colors.push((h1[idx], s1[idx], v1[idx]));
            }
            let rest = n - k + 1;
            let h2 = gnu_seq(2.0 / 12.0, 0.0, rest);
            let s2 = gnu_seq(1.0, 0.0, rest);
            let v2 = gnu_seq(0.9, 0.95, rest);
            for idx in 1..rest {
                colors.push((h2[idx], s2[idx], v2[idx]));
            }
        }
        TOPO_COLORS => {
            let j = n / 3;
            let k = n / 3;
            let i = n - j - k;
            for h in gnu_seq(43.0 / 60.0, 31.0 / 60.0, i) {
                colors.push((h, 1.0, 1.0));
            }
            for h in gnu_seq(23.0 / 60.0, 11.0 / 60.0, j) {
                colors.push((h, 1.0, 1.0));
            }
            let hues = gnu_seq(10.0 / 60.0, 6.0 / 60.0, k);
            let sats = gnu_seq(1.0, 0.3, k);
            for idx in 0..k {
                colors.push((hues[idx], sats[idx], 1.0));
            }
        }
        CM_COLORS => {
            let even_n = n.is_multiple_of(2);
            let k = n / 2;
            let l1 = if even_n { k + 1 - 1 } else { k + 1 };
            let l2 = n - k + if even_n { 1 } else { 0 };
            // Cyan half fading to white then magenta growing exactly as
            // GNU's mirrored saturation sequences.
            if l1 > 0 {
                let target = if even_n { 0.5 / k as f64 } else { 0.0 };
                for s in gnu_seq(0.5, target, l1) {
                    colors.push((6.0 / 12.0, s, 1.0));
                }
            }
            if l2 > 1 {
                let sats = gnu_seq(0.0, 0.5, l2);
                for &s in sats.iter().skip(1) {
                    colors.push((10.0 / 12.0, s, 1.0));
                }
            }
        }
        _ => {}
    }
    let rev_flag = slots[6]
        .map(|v| matches!(heap.object(v), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(0) != 0))
        .unwrap_or(false);
    if rev_flag {
        colors.reverse();
    }
    let out = emit(heap, interner, &colors);
    Ok(heap.alloc(RObject::String(out)))
}

/// Resolve one color spec — name case-insensitively against GNU's
/// 657-entry database, #RRGGBB/#RRGGBBAA hex literally, exactly as
/// colors.c's col2name.
pub fn resolve_named_color(name: &str) -> Option<(u32, u32, u32, u32)> {
    use r_core::support::colors::COLOR_DATA;
    if matches!(name, "transparent" | "NA") {
        return Some((255, 255, 255, 0));
    }
    if let Some(hex) = name.strip_prefix('#') {
        let digits = hex.len();
        if digits == 6 || digits == 8 {
            let value = u32::from_str_radix(hex, 16).ok()?;
            let r = (value >> (digits * 4 - 8)) & 0xff;
            let g = (value >> (digits * 4 - 16)) & 0xff;
            let b = (value >> (digits * 4 - 24)) & 0xff;
            let a = if digits == 8 { value & 0xff } else { 255 };
            return Some((r, g, b, a));
        }
        return None;
    }
    let lowered = name.to_ascii_lowercase();
    for entry in COLOR_DATA.iter() {
        let entry_name = std::str::from_utf8(entry.name)
            .unwrap_or("")
            .trim_end_matches('\0');
        if entry_name == lowered {
            let code = entry.code;
            return Some((
                code & 0xff,
                (code >> 8) & 0xff,
                (code >> 16) & 0xff,
                (code >> 24) & 0xff,
            ));
        }
    }
    None
}

/// colors() — GNU's 657 names in database order exactly as C_colors.
pub fn colors_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    _args: ValueId,
    _caller_env: ValueId,
) -> EvalResult {
    use r_core::support::colors::COLOR_DATA;
    let out: Vec<r_core::intern::InternedStr> = COLOR_DATA
        .iter()
        .map(|entry| {
            let name = std::str::from_utf8(entry.name)
                .unwrap_or("")
                .trim_end_matches('\0');
            interner.intern_string(name)
        })
        .collect();
    Ok(heap.alloc(RObject::String(out)))
}

/// col2rgb(col, alpha) — the 3xN integer matrix exactly as GNU, rows
/// named red/green/blue, alpha appending a fourth row.
pub fn col2rgb_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["col", "alpha"])?;
    let input = slots[0].unwrap_or(ValueId::NIL);
    let names = match heap.object(input) {
        Some(RObject::Integer(_) | RObject::Real(_)) => reals_of_value(heap, input)?
            .iter()
            .map(|n| {
                if n.is_nan() || *n == 0.0 {
                    Ok("transparent".to_string())
                } else if *n < 0.0 {
                    Err(EvalError::TypeError(
                        "numerical color values must be positive",
                    ))
                } else {
                    let idx = (*n as usize).saturating_sub(1) % heap.graphics.palette.len();
                    Ok(heap.graphics.palette[idx].clone())
                }
            })
            .collect::<Result<Vec<_>, _>>()?,
        _ => string_vec(heap, interner, input),
    };
    let alpha_flag = slots[1]
        .map(|v| matches!(heap.object(v), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(0) != 0))
        .unwrap_or(false);
    let rows = if alpha_flag { 4 } else { 3 };
    let mut cells: Vec<i32> = Vec::new();
    // Column-major exactly as R matrices — each color's channels
    // contiguous per column.
    let mut columns: Vec<(u32, u32, u32, u32)> = Vec::new();
    for name in &names {
        match resolve_named_color(name) {
            Some(rgba) => columns.push(rgba),
            None => return Err(EvalError::TypeError("invalid color name").into()),
        }
    }
    for rgba in &columns {
        cells.push(rgba.0 as i32);
        cells.push(rgba.1 as i32);
        cells.push(rgba.2 as i32);
        if alpha_flag {
            cells.push(rgba.3 as i32);
        }
    }
    let matrix = heap.alloc(RObject::Integer(cells));
    let dim = heap.alloc(RObject::Integer(vec![rows as i32, names.len() as i32]));
    let mut result = copy_with_attrib(heap, interner, matrix, "dim", dim).map_err(RSignal::from)?;
    // dimnames — row names red/green/blue exactly as GNU, no column
    // names.
    let row_label_names: Vec<&str> = if alpha_flag {
        vec!["red", "green", "blue", "alpha"]
    } else {
        vec!["red", "green", "blue"]
    };
    let row_ids: Vec<r_core::intern::InternedStr> = row_label_names
        .iter()
        .map(|n| interner.intern_string(n))
        .collect();
    let row_names_obj = heap.alloc(RObject::String(row_ids));
    let dimnames_list = heap.alloc(RObject::List(vec![row_names_obj, ValueId::NIL]));
    result = copy_with_attrib(heap, interner, result, "dimnames", dimnames_list)
        .map_err(RSignal::from)?;
    Ok(result)
}

/// palette(value) — reads or replaces the session palette exactly as
/// GNU: no arguments returns the current visibly, arguments replace
/// and return the previous invisibly.
pub fn palette_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(heap, interner, args, caller_env, &["value"])?;
    let value = slots[0].unwrap_or_else(|| heap.alloc(RObject::String(Vec::new())));
    let result = palette_native(heap, interner, value, false)?;
    heap.eval.visible = slots[0].is_none();
    Ok(result)
}

fn palette_name(color: u32) -> String {
    let [r, g, b, a] = color.to_le_bytes();
    if a == 0 {
        return "transparent".into();
    }
    if a == 255 {
        if let Some(entry) = r_core::support::colors::COLOR_DATA
            .iter()
            .find(|e| e.code == color)
        {
            return String::from_utf8_lossy(entry.name)
                .trim_end_matches('\0')
                .to_owned();
        }
        return format!("#{r:02X}{g:02X}{b:02X}");
    }
    format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
}

fn palette_code(name: &str) -> Result<u32, EvalError> {
    let (r, g, b, a) = resolve_named_color(name)
        .ok_or_else(|| EvalError::Condition(format!("invalid color name '{name}'")))?;
    Ok(u32::from_le_bytes([r as u8, g as u8, b as u8, a as u8]))
}

pub fn palette_native(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    packed: bool,
) -> EvalResult {
    let n = vector_length(heap, value).unwrap_or(0);
    if n > 1024 {
        return Err(EvalError::TypeError("maximum number of colors is 1024").into());
    }
    if packed {
        let old = heap
            .graphics
            .palette
            .iter()
            .map(|s| palette_code(s).map(|v| v as i32))
            .collect::<Result<Vec<_>, _>>()?;
        if n > 0 {
            let Some(RObject::Integer(colors)) = heap.object(value) else {
                return Err(EvalError::TypeError("requires INTSXP argument").into());
            };
            heap.graphics.palette = colors.iter().map(|v| palette_name(*v as u32)).collect();
        }
        return Ok(heap.alloc(RObject::Integer(old)));
    }
    let Some(RObject::String(colors)) = heap.object(value) else {
        return Err(EvalError::TypeError("invalid argument type").into());
    };
    let next = match colors.as_slice() {
        [] => None,
        [s] if interner.string_text(*s) == "default" => Some(
            r_core::support::colors::DEFAULT_PALETTE
                .iter()
                .map(|s| s.to_string())
                .collect(),
        ),
        [_] => return Err(EvalError::TypeError("unknown palette (need >= 2 colors)").into()),
        colors => Some(
            colors
                .iter()
                .map(|v| palette_code(interner.string_text(*v)).map(palette_name))
                .collect::<Result<Vec<_>, _>>()?,
        ),
    };
    let old = heap
        .graphics
        .palette
        .iter()
        .map(|s| interner.intern_string(s))
        .collect();
    if let Some(colors) = next {
        heap.graphics.palette = colors
    }
    Ok(heap.alloc(RObject::String(old)))
}

/// GNU's hcl2rgb exactly as colors.c — polar LUV through XYZ to sRGB
/// with the gamma transform and fixup clamping, constants verbatim.
pub fn gnu_hcl2rgb(h: f64, c: f64, l: f64) -> (f64, f64, f64) {
    const WHITE_Y: f64 = 100.000;
    const WHITE_U: f64 = 0.1978398;
    const WHITE_V: f64 = 0.4683363;
    const GAMMA: f64 = 2.4;
    let gtrans = |u: f64| -> f64 {
        if u > 0.00304 {
            1.055 * u.powf(1.0 / GAMMA) - 0.055
        } else {
            12.92 * u
        }
    };
    if l <= 0.0 {
        return (0.0, 0.0, 0.0);
    }
    let rad = std::f64::consts::PI / 180.0 * h;
    let uu = c * rad.cos();
    let vv = c * rad.sin();
    let y = WHITE_Y
        * if l > 7.999592 {
            ((l + 16.0) / 116.0).powi(3)
        } else {
            l / 903.3
        };
    let u2 = uu / (13.0 * l) + WHITE_U;
    let v2 = vv / (13.0 * l) + WHITE_V;
    let x = 9.0 * y * u2 / (4.0 * v2);
    let z = -x / 3.0 - 5.0 * y + 3.0 * y / v2;
    (
        gtrans((3.240479 * x - 1.537150 * y - 0.498535 * z) / WHITE_Y),
        gtrans((-0.969256 * x + 1.875992 * y + 0.041556 * z) / WHITE_Y),
        gtrans((0.055648 * x - 0.204043 * y + 1.057311 * z) / WHITE_Y),
    )
}

/// hcl(h, c, l, fixup) — recycling exactly as GNU, channels clamped
/// exactly as FixupColor.
pub fn hcl_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["h", "c", "l", "alpha", "fixup"],
    )?;
    let channel = |index: usize, default: f64| -> Vec<f64> {
        match slots[index] {
            Some(v) => reals_of_value(heap, v).unwrap_or_default(),
            None => vec![default],
        }
    };
    let hs = channel(0, 0.0);
    let cs = channel(1, 35.0);
    let ls = channel(2, 85.0);
    let n = hs.len().max(cs.len()).max(ls.len());
    if n == 0 {
        return Ok(heap.alloc(RObject::String(Vec::new())));
    }
    let scale = |x: f64| -> u32 {
        let scaled = (255.0 * x + 0.5) as i64;
        scaled.clamp(0, 255) as u32
    };
    let out: Vec<r_core::intern::InternedStr> = (0..n)
        .map(|i| {
            let (r, g, b) = gnu_hcl2rgb(hs[i % hs.len()], cs[i % cs.len()], ls[i % ls.len()]);
            interner.intern_string(&hex_rgb(scale(r), scale(g), scale(b)))
        })
        .collect();
    Ok(heap.alloc(RObject::String(out)))
}

/// adjustcolor(col, alpha.f, red.f, green.f, blue.f, offset) — GNU's
/// matrix composition exactly: channels scaled to [0,1], diagonal
/// transform applied, offsets added, clamped, alpha appended exactly
/// as rgb with an alpha argument.
pub fn adjustcolor_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &[
            "col",
            "alpha.f",
            "red.f",
            "green.f",
            "blue.f",
            "offset",
            "transform",
        ],
    )?;
    let input = slots[0].unwrap_or(ValueId::NIL);
    let names = string_vec(heap, interner, input);
    let factor = |index: usize| -> f64 {
        slots[index]
            .and_then(|v| reals_of_value(heap, v).ok())
            .and_then(|r| r.first().copied())
            .unwrap_or(1.0)
    };
    let alpha_f = factor(1);
    let red_f = factor(2);
    let green_f = factor(3);
    let blue_f = factor(4);
    let offsets: Vec<f64> = slots[5]
        .and_then(|v| reals_of_value(heap, v).ok())
        .unwrap_or_else(|| vec![0.0, 0.0, 0.0, 0.0]);
    let offset_at = |i: usize| -> f64 { offsets.get(i).copied().unwrap_or(0.0) };
    let clamp01 = |x: f64| -> f64 { x.clamp(0.0, 1.0) };
    let quant = |x: f64| -> u32 { (255.0 * x + 0.5) as u32 };
    let out: Vec<r_core::intern::InternedStr> = names
        .iter()
        .map(|name| match resolve_named_color(name) {
            Some((r, g, b, a)) => {
                let rn = clamp01(r as f64 / 255.0 * red_f + offset_at(0));
                let gn = clamp01(g as f64 / 255.0 * green_f + offset_at(1));
                let bn = clamp01(b as f64 / 255.0 * blue_f + offset_at(2));
                let an = clamp01(a as f64 / 255.0 * alpha_f + offset_at(3));
                interner.intern_string(&format!(
                    "#{:02X}{:02X}{:02X}{:02X}",
                    quant(rn),
                    quant(gn),
                    quant(bn),
                    quant(an)
                ))
            }
            None => interner.intern_string(""),
        })
        .collect();
    Ok(heap.alloc(RObject::String(out)))
}

/// GNU's rgb2hsv exactly as colors.c — the min/max branch structure
/// verbatim, hue sectors scaled by sixths.
pub fn gnu_rgb2hsv(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let mut min = r;
    let mut max = r;
    let mut r_max = true;
    let mut b_max = false;
    if min > g {
        if b < g {
            min = b;
        } else {
            min = g;
            if b > r {
                max = b;
                b_max = true;
                r_max = false;
            }
        }
    } else if b > g {
        max = b;
        b_max = true;
        r_max = false;
    } else {
        max = g;
        r_max = false;
        if b < r {
            min = b;
        }
    }
    let v = max;
    let delta = max - min;
    if max == 0.0 || delta == 0.0 {
        return (0.0, 0.0, v);
    }
    let s = delta / max;
    let mut h = if r_max {
        (g - b) / delta
    } else if b_max {
        4.0 + (r - g) / delta
    } else {
        2.0 + (b - r) / delta
    };
    h /= 6.0;
    if h < 0.0 {
        h += 1.0;
    }
    (h, s, v)
}

/// rgb2hsv(r, g, b) — the 3-row matrix exactly as GNU, inputs scaled
/// by maxColorValue exactly as the R wrapper.
pub fn rgb2hsv_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["r", "g", "b", "maxColorValue"],
    )?;
    let max_value = slots[3]
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(255.0);
    let input = slots[0].unwrap_or(ValueId::NIL);
    // The matrix form carries rows exactly as GNU's rbind composition;
    // separate vectors take the single-channel path.
    let mut triples: Vec<(f64, f64, f64)> = Vec::new();
    let matrix_dim = get_attrib(heap, interner, input, "dim");
    if let Some(dim_id) = matrix_dim
        && let Some(RObject::Integer(dims)) = heap.object(dim_id).cloned()
        && dims.len() == 2
        && dims[0] == 3
    {
        let cols = dims[1] as usize;
        let vals = reals_of_value(heap, input).map_err(RSignal::from)?;
        for c in 0..cols {
            let r = vals.get(c * 3).copied().unwrap_or(0.0);
            let g = vals.get(c * 3 + 1).copied().unwrap_or(0.0);
            let b = vals.get(c * 3 + 2).copied().unwrap_or(0.0);
            triples.push((r / max_value, g / max_value, b / max_value));
        }
    }
    if triples.is_empty() {
        let rs = reals_of_value(heap, input).unwrap_or_default();
        let gs = slots[1]
            .and_then(|v| reals_of_value(heap, v).ok())
            .unwrap_or_default();
        let bs = slots[2]
            .and_then(|v| reals_of_value(heap, v).ok())
            .unwrap_or_default();
        #[allow(clippy::needless_range_loop)] // multi-array index arithmetic is the algorithm
        for i in 0..rs.len() {
            let r = rs[i];
            let g = gs.get(i % gs.len().max(1)).copied().unwrap_or(0.0);
            let b = bs.get(i % bs.len().max(1)).copied().unwrap_or(0.0);
            triples.push((r / max_value, g / max_value, b / max_value));
        }
    }
    let mut cells: Vec<f64> = Vec::new();
    for &(r, g, b) in &triples {
        let (h, s, v) = gnu_rgb2hsv(r, g, b);
        cells.push(h);
        cells.push(s);
        cells.push(v);
    }
    let matrix = heap.alloc(RObject::Real(cells));
    let dim = heap.alloc(RObject::Integer(vec![3, triples.len() as i32]));
    let mut result = copy_with_attrib(heap, interner, matrix, "dim", dim).map_err(RSignal::from)?;
    let row_ids: Vec<r_core::intern::InternedStr> = ["h", "s", "v"]
        .iter()
        .map(|n| interner.intern_string(n))
        .collect();
    let row_names_obj = heap.alloc(RObject::String(row_ids));
    let dimnames_list = heap.alloc(RObject::List(vec![row_names_obj, ValueId::NIL]));
    result = copy_with_attrib(heap, interner, result, "dimnames", dimnames_list)
        .map_err(RSignal::from)?;
    Ok(result)
}

/// rgb(red, green, blue, alpha, maxColorValue) — GNU's hex composition
/// exactly: channels scale by 255/maxColorValue, round half away, and
/// the hex renders uppercase exactly as #RRGGBB.
pub fn rgb_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let positional = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["red", "green", "blue", "alpha", "maxColorValue", "names"],
    )?;
    let max_value = positional
        .get(4)
        .copied()
        .flatten()
        .and_then(|v| reals_of_value(heap, v).ok())
        .and_then(|r| r.first().copied())
        .unwrap_or(1.0);
    let channel = |index: usize| -> Vec<f64> {
        positional
            .get(index)
            .copied()
            .flatten()
            .and_then(|v| reals_of_value(heap, v).ok())
            .unwrap_or_default()
    };
    let reds = channel(0);
    let greens = channel(1);
    let blues = channel(2);
    let n = reds.len().max(greens.len()).max(blues.len());
    if n == 0 {
        return Ok(heap.alloc(RObject::String(Vec::new())));
    }
    let quant = |v: f64| -> u32 {
        let scaled = (v / max_value * 255.0).round();
        scaled.clamp(0.0, 255.0) as u32
    };
    let out: Vec<r_core::intern::InternedStr> = (0..n)
        .map(|i| {
            let r = quant(reds[i % reds.len().max(1)]);
            let g = quant(greens[i % greens.len().max(1)]);
            let b = quant(blues[i % blues.len().max(1)]);
            interner.intern_string(&format!("#{:02X}{:02X}{:02X}", r, g, b))
        })
        .collect();
    Ok(heap.alloc(RObject::String(out)))
}
