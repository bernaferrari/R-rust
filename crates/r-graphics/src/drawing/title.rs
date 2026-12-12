//! graphics/src/plot.c C_title and GetTextArg. Inline parameters apply
//! to this annotation only; list attributes override its selected style.
use super::*;
use crate::axis::{color_of_name, font_face, par_int, par_real, par_reals, par_text};
use crate::par_specify::{
    as_integer, as_logical, as_real, length_check, par_code, par_error, rgbpar_name, warn,
};
use r_core::attrib::get_attrib;
use r_core::object::NA_INTEGER;
use r_core::prim::{materialize_operand, vector_length};
use r_graphics_engine::{Color, DrawOperation, PlotParameters, Point, TextAnchor};

#[derive(Clone, Copy)]
struct Style {
    scale: f64,
    font: i32,
    color: Color,
}

impl Style {
    fn current(heap: &Heap, kind: &str) -> Self {
        Self {
            scale: par_real(heap, &format!("cex.{kind}"), 1.),
            font: par_int(heap, &format!("font.{kind}"), 1),
            color: color_of_name(&par_text(heap, &format!("col.{kind}"), "black")),
        }
    }

    fn label(
        &mut self,
        heap: &Heap,
        interner: &SymbolInterner,
        value: ValueId,
    ) -> Result<ValueId, RSignal> {
        let Some(RObject::List(items)) = heap.object(value) else {
            return Ok(value);
        };
        let Some(RObject::String(names)) =
            get_attrib(heap, interner, value, "names").and_then(|id| heap.object(id))
        else {
            return Ok(items.first().copied().unwrap_or(ValueId::NIL));
        };
        let mut label = ValueId::NIL;
        for (&tag, &item) in names.iter().zip(items) {
            match interner.string_text(tag) {
                "" => label = item,
                "font" => {
                    let font = as_integer(heap, interner, item);
                    if font > 0 {
                        self.font = font;
                    }
                }
                "cex" => {
                    let scale = as_real(heap, interner, item);
                    if scale.is_finite() {
                        self.scale = scale;
                    }
                }
                "col" => {
                    let missing = match heap.object(item) {
                        Some(RObject::String(v)) => {
                            v.first().is_none_or(|s| interner.string_text(*s) == "\0NA")
                        }
                        Some(RObject::Integer(v) | RObject::Logical(v)) => {
                            v.first().is_none_or(|v| *v == NA_INTEGER)
                        }
                        Some(RObject::Real(v)) => v.first().is_none_or(|x| x.is_nan()),
                        _ => item == ValueId::NIL,
                    };
                    if !missing {
                        self.color = color_of_name(&rgbpar_name(heap, interner, item, "col")?);
                    }
                }
                _ => return Err(EvalError::TypeError("invalid graphics parameter").into()),
            }
        }
        Ok(label)
    }
}

pub fn draw_title(
    heap: &mut Heap,
    interner: &SymbolInterner,
    slots: &[Option<ValueId>],
    dots: &[(Option<String>, ValueId)],
) -> EvalResult {
    if !heap.graphics.frame_started() {
        return Err(EvalError::TypeError("plot.new has not been called yet").into());
    }
    let [main, sub, xlab, ylab, line, outer] = slots else {
        return Err(EvalError::TypeError("too few arguments").into());
    };
    let line = line.map_or(f64::NAN, |v| as_real(heap, interner, v));
    let outer = outer.is_some_and(|v| as_logical(heap, interner, v) == 1);
    let mut styles = ["main", "sub", "lab"].map(|kind| Style::current(heap, kind));
    let mut adj = par_real(heap, "adj", 0.5);
    let mut mgp = par_real(heap, "mgp", 3.);
    let mut xpd = par_int(heap, "xpd", 0);
    for (tag, value) in dots {
        let Some(name) = tag.as_deref() else {
            continue;
        };
        let value = *value;
        match name {
            "adj" => {
                length_check(heap, name, value, 1)?;
                adj = as_real(heap, interner, value);
                if !(0.0..=1.0).contains(&adj) {
                    return Err(par_error(name));
                }
            }
            "mgp" => {
                length_check(heap, name, value, 3)?;
                let values = crate::par_specify::reals(heap, interner, value);
                if values.len() != 3 || values.iter().any(|x| !x.is_finite()) {
                    return Err(par_error(name));
                }
                mgp = values[0];
                if mgp * values[1] < 0. || mgp * values[2] < 0. {
                    warn(heap, "`mgp[1:3]' are of differing sign".into());
                }
            }
            "xpd" => {
                length_check(heap, name, value, 1)?;
                xpd = as_logical(heap, interner, value);
            }
            _ if par_code(name) == -1 => {
                warn(heap, format!("\"{name}\" is not a graphical parameter"))
            }
            _ => {
                let Some((prefix, kind)) = name.split_once('.') else {
                    continue;
                };
                let style = match kind {
                    "main" => &mut styles[0],
                    "sub" => &mut styles[1],
                    "lab" => &mut styles[2],
                    _ => continue,
                };
                length_check(heap, name, value, 1)?;
                match prefix {
                    "font" => {
                        style.font = as_integer(heap, interner, value);
                        if style.font <= 0 {
                            return Err(par_error(name));
                        }
                    }
                    "cex" => {
                        style.scale = as_real(heap, interner, value);
                        if !style.scale.is_finite() || style.scale <= 0. {
                            return Err(par_error(name));
                        }
                    }
                    "col" => {
                        style.color = color_of_name(&rgbpar_name(heap, interner, value, name)?)
                    }
                    _ => {}
                }
            }
        }
    }
    let regions = heap.graphics.layout.regions();
    let [l, t, r, b] = if outer { regions.inner } else { regions.plot };
    let top = par_reals(heap, if outer { "oma" } else { "mar" })
        .get(2)
        .copied()
        .unwrap_or_default()
        / 2.;
    let ps = par_real(heap, "ps", 12.);
    let base = ps * par_real(heap, "cex", 1.);
    let mex = par_real(heap, "mex", 1.);
    let bias = par_real(heap, "ylbias", 0.2);
    let height = ps * 1.2 * mex;
    let clip = (!outer && xpd != NA_INTEGER).then(|| regions.figure.map(|x| x as f32));
    let previous = heap
        .graphics
        .scene()
        .operations()
        .iter()
        .rev()
        .find_map(|op| match op {
            DrawOperation::Clip(rect) => Some(*rect),
            DrawOperation::Clear(_) => Some(None),
            _ => None,
        })
        .flatten();
    heap.graphics.begin_drawing();
    let roots = heap.eval.eval_roots.frame();
    for (slot, value) in [*main, *sub, *xlab, *ylab].into_iter().enumerate() {
        let Some(value) = value.filter(|&x| x != ValueId::NIL) else {
            continue;
        };
        let mut style = styles[slot.min(2)];
        let label = style.label(heap, interner, value)?;
        if label == ValueId::NIL {
            continue;
        }
        heap.check_allocation(
            vector_length(heap, label).unwrap_or(1),
            std::mem::size_of::<Option<String>>(),
        )?;
        let label = roots.protect(materialize_operand(heap, label)?);
        let labels = Labels::new(heap, interner, label)?;
        let n = if matches!(labels, Labels::Math(_)) {
            labels.len().min(1)
        } else {
            labels.len()
        };
        let size = (base * style.scale) as f32;
        if !size.is_finite() || size <= 0. {
            continue;
        }
        let face = font_face(style.font);
        let vpos = if line.is_finite() {
            line
        } else {
            [top, mgp + 1., mgp, mgp][slot]
        };
        for i in 0..n {
            if i.is_multiple_of(1024) {
                heap.check_numerical_limits()?;
            }
            let x = l + adj * (r - l);
            let y = b - adj * (b - t);
            let (x, y) = match slot {
                0 => (x, t - (vpos + (n - 1) as f64 * 0.5 - i as f64) * height),
                1 => (x, b + (vpos + (1. - bias) / mex) * height),
                2 => (x, b + (vpos + i as f64 + (1. - bias) / mex) * height),
                _ => (l - (vpos - i as f64 + bias / mex) * height, y),
            };
            let mut position = Point {
                x: x as f32,
                y: y as f32,
            };
            if slot == 0
                && !line.is_finite()
                && let Some(s) = labels.text(interner, i)
            {
                position.y += 0.5
                    * r_graphics_engine::default_font_book()
                        .measure_text(s, size, face)
                        .ascent;
            }
            if !position.x.is_finite() || !position.y.is_finite() {
                continue;
            }
            let params = PlotParameters {
                font_size: size,
                font_face: face,
                text_color: style.color,
                text_angle: if slot == 3 { 90. } else { 0. },
                text_anchor: TextAnchor::Adjust(adj as f32),
                dpi: 72.,
                ..Default::default()
            };
            if clip != previous {
                heap.graphics.scene_mut().push(DrawOperation::Clip(clip));
            }
            let result = labels.emit(heap, interner, i, position, params);
            if clip != previous {
                heap.graphics
                    .scene_mut()
                    .push(DrawOperation::Clip(previous));
            }
            result?;
            if heap.graphics.scene().overflowed() {
                return Err(
                    EvalError::TypeError("retained graphics scene exceeds byte limit").into(),
                );
            }
        }
    }
    Ok(ValueId::NIL)
}
