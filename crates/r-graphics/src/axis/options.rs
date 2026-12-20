//! Validate axis arguments and inline par overrides in R evaluation order.
use super::*;

pub(super) enum Labels {
    Automatic,
    Explicit(Vec<Option<String>>),
}

pub(super) struct AxisOptions {
    pub side: i32,
    pub hidden: bool,
    pub line: f64,
    pub pos: f64,
    pub outer: bool,
    pub ticks: bool,
    pub lty: String,
    pub lwd: f64,
    pub lwd_ticks: f64,
    pub col: String,
    pub col_ticks: String,
    pub hadj: f64,
    pub padj: Vec<f64>,
    pub gap: f64,
    pub font: i32,
    pub perpendicular: bool,
    pub style: InlinePars,
}

impl AxisOptions {
    pub fn horizontal(&self) -> bool {
        matches!(self.side, 1 | 3)
    }

    pub fn parse(
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        slots: &[Option<ValueId>],
        dots: &[(Option<String>, ValueId)],
    ) -> Result<(Self, Option<Labels>), RSignal> {
        let side_value = slots[0].ok_or_else(|| {
            condition("argument \"side\" is missing, with no default".to_string())
        })?;
        let side = as_integer(heap, interner, side_value);
        if !(1..=4).contains(&side) {
            return Err(condition(format!(
                "invalid axis number {}",
                if side == NA_INTEGER {
                    "NA".to_string()
                } else {
                    side.to_string()
                }
            )));
        }
        let x_axis = side == 1 || side == 3;

        let labels = match slots[2] {
            None => Some(Labels::Automatic),
            Some(value) => match heap.object(value) {
                Some(RObject::Logical(v)) if !v.is_empty() => {
                    (v[0] != 0 && v[0] != NA_INTEGER).then_some(Labels::Automatic)
                }
                _ => {
                    let labels = label_strings(heap, interner, value)?;
                    Some(if labels.is_empty() {
                        Labels::Automatic
                    } else {
                        Labels::Explicit(labels)
                    })
                }
            },
        };
        let flag = |slot: Option<ValueId>, default: bool| -> bool {
            match slot.and_then(|v| heap.object(v)) {
                Some(RObject::Logical(v) | RObject::Integer(v)) if !v.is_empty() => {
                    if v[0] == NA_INTEGER {
                        default
                    } else {
                        v[0] != 0
                    }
                }
                Some(RObject::Real(v)) if !v.is_empty() => {
                    if v[0].is_nan() {
                        default
                    } else {
                        v[0] != 0.0
                    }
                }
                _ => default,
            }
        };
        let doticks = flag(slots[3], true);
        let outer = flag(slots[6], false);
        let real_slot = |heap: &mut Heap, interner: &SymbolInterner, slot: Option<ValueId>| {
            slot.map(|v| axis_real(heap, interner, v))
                .unwrap_or(f64::NAN)
        };
        let line = real_slot(heap, interner, slots[4]);
        let pos = real_slot(heap, interner, slots[5]);
        let font = match slots[7] {
            Some(v) if vector_length(heap, v).unwrap_or(0) > 0 => {
                if !matches!(
                    heap.object(v),
                    Some(
                        RObject::Real(_)
                            | RObject::Logical(_)
                            | RObject::Integer(_)
                            | RObject::Altrep(_)
                    )
                ) {
                    return Err(EvalError::TypeError("invalid font specification").into());
                }
                let n = as_integer(heap, interner, v);
                if (1..=5).contains(&n) { n } else { NA_INTEGER }
            }
            _ => NA_INTEGER,
        };
        let lty = match slots[8] {
            Some(v) if vector_length(heap, v) == Some(0) || v == ValueId::NIL => "blank".to_owned(),
            Some(v) => lty_name(heap, interner, v)?,
            None => "solid".to_string(),
        };
        let lwd = axis_width(heap, interner, slots[9]);
        let lwd_ticks = axis_width(heap, interner, slots[10].or(slots[9]));
        // R wrapper: col defaults to an inline fg before the C code.
        let col_value = slots[11]
            .filter(|v| *v != ValueId::NIL)
            .or_else(|| dots_value(dots, "fg"));
        let fg_name = par_text(heap, "fg", "black");
        let col = match col_value {
            Some(v) => rgbpar_name(heap, interner, v, "col")?,
            None => fg_name,
        };
        let col_ticks = match slots[12].filter(|v| *v != ValueId::NIL) {
            Some(v) => rgbpar_name(heap, interner, v, "col.ticks")?,
            None => col.clone(),
        };
        if let Some(v) = slots[13]
            && r_core::prim::vector_length(heap, v).unwrap_or(0) != 1
        {
            return Err(condition("'hadj' must be of length one".to_string()));
        }
        let hadj = real_slot(heap, interner, slots[13]);
        let padj: Vec<f64> = match slots[14] {
            Some(v) => {
                warn_character_numbers(heap, interner, v);
                heap.check_allocation(vector_length(heap, v).unwrap_or(0), size_of::<f64>())?;
                crate::par_specify::reals(heap, interner, v)
            }
            None => vec![f64::NAN],
        };
        if padj.is_empty() {
            return Err(condition("zero-length 'padj' specified".to_string()));
        }
        if let Some(v) = slots[15]
            && r_core::prim::vector_length(heap, v).unwrap_or(0) != 1
        {
            return Err(condition("'gap.axis' must be of length one".to_string()));
        }
        let mut gap = real_slot(heap, interner, slots[15]);

        let style = InlinePars::parse(heap, interner, dots, x_axis)?;
        let las = style.las;
        let perpendicular = if x_axis {
            las == 2 || las == 3
        } else {
            las == 1 || las == 2
        };
        if gap.is_nan() {
            gap = if perpendicular { 0.25 } else { 1.0 };
        } else if !gap.is_finite() {
            return Err(condition(
                "'gap.axis' must be NA or a finite number".to_string(),
            ));
        }

        let font = if font == NA_INTEGER {
            style.font_axis
        } else {
            font
        };
        Ok((
            Self {
                side,
                hidden: style.axt == "n",
                line,
                pos,
                outer,
                ticks: doticks,
                lty,
                lwd,
                lwd_ticks,
                col,
                col_ticks,
                hadj,
                padj,
                gap,
                font,
                perpendicular,
                style,
            },
            labels,
        ))
    }
}

pub(super) struct InlinePars {
    pub las: i32,
    pub cex_axis: f64,
    font_axis: i32,
    pub col_axis: String,
    pub mgp: Vec<f64>,
    pub tck: f64,
    pub tcl: f64,
    pub xpd: i32,
    axt: String,
}

impl InlinePars {
    fn parse(
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        dots: &[(Option<String>, ValueId)],
        x_axis: bool,
    ) -> Result<Self, RSignal> {
        // ProcessInlinePars in call order. A bad inline value is an error even
        // when the labels are hidden or the option applies to the other axis.
        let mut las = par_int(heap, "las", 0);

        let mut cex_axis = par_real(heap, "cex.axis", 1.);
        let mut font_axis = par_int(heap, "font.axis", 1);
        let mut col_axis = par_text(heap, "col.axis", "black");
        let mut mgp = par_reals(heap, "mgp");
        if mgp.len() != 3 {
            mgp = vec![3., 1., 0.];
        }
        let mut tck = par_real(heap, "tck", f64::NAN);
        let mut tcl = par_real(heap, "tcl", -0.5);
        let axt_name = if x_axis { "xaxt" } else { "yaxt" };
        let mut axt = par_text(heap, axt_name, "s");
        let mut xpd = par_int(heap, "xpd", 0);
        for (tag, value) in dots {
            let value = *value;
            let Some(name) = tag.as_deref() else {
                continue;
            };
            match name {
                "las" | "font.axis" | "font.main" | "font.sub" | "font.lab" | "xpd" => {
                    length_check(heap, name, value, 1)?;
                    let v = axis_real(heap, interner, value);
                    if !v.is_nan() && v.abs() >= 2147483648. {
                        warn(heap, "NAs introduced by coercion to integer range".into());
                    }
                    let n = if v.is_finite() && v.abs() < 2147483648. {
                        v as i32
                    } else {
                        NA_INTEGER
                    };
                    match name {
                        "las" if (0..=3).contains(&n) => las = n,
                        "las" => return Err(par_error(name)),
                        "xpd" => xpd = n,
                        _ if n <= 0 => return Err(par_error(name)),
                        "font.axis" => font_axis = n,
                        _ => {}
                    }
                }
                "adj" | "cex" | "cex.axis" | "cex.main" | "cex.lab" | "cex.sub" | "tck" | "tcl" => {
                    if name != "cex" {
                        length_check(heap, name, value, 1)?;
                    }
                    let n = axis_real(heap, interner, value);
                    match name {
                        "tck" => {
                            tck = n;
                            if n.is_finite() {
                                tcl = f64::NAN;
                            } else if !tcl.is_finite() {
                                tcl = -0.5;
                            }
                        }
                        "tcl" => {
                            tcl = n;
                            if n.is_finite() {
                                tck = f64::NAN;
                            } else if !tck.is_finite() {
                                tck = -0.01;
                            }
                        }
                        "adj" if (0.0..=1.0).contains(&n) => {}
                        "adj" => return Err(par_error(name)),
                        _ if !n.is_finite() || n <= 0. => return Err(par_error(name)),
                        "cex.axis" => cex_axis = n,
                        _ => {}
                    }
                }
                "col.axis" | "col.lab" | "col.main" | "col.sub" | "fg" => {
                    length_check(heap, name, value, 1)?;
                    let color = rgbpar_name(heap, interner, value, name)?;
                    if name == "col.axis" {
                        col_axis = color;
                    }
                }
                "mgp" => {
                    warn_character_numbers(heap, interner, value);
                    length_check(heap, name, value, 3)?;
                    mgp = crate::par_specify::reals(heap, interner, value);
                    if mgp.len() != 3 || mgp.iter().any(|v| !v.is_finite()) {
                        return Err(par_error(name));
                    }
                    if mgp[0] * mgp[1] < 0. || mgp[0] * mgp[2] < 0. {
                        warn(heap, "`mgp[1:3]' are of differing sign".into());
                    }
                }
                "xaxt" | "yaxt" => {
                    let setting = crate::par_specify::axis_char(
                        heap,
                        interner,
                        value,
                        name,
                        &['s', 'l', 't', 'n'],
                    )?;
                    if name == axt_name
                        && let ParValue::String(style) = setting
                    {
                        axt = style;
                    }
                }
                _ if crate::par_specify::par_code(name) == -1 => {
                    warn(heap, format!("\"{name}\" is not a graphical parameter"))
                }
                _ => {}
            }
        }
        let xpd = if xpd == NA_INTEGER {
            2
        } else {
            i32::from(xpd != 0)
        };

        Ok(Self {
            las,
            cex_axis,
            font_axis,
            col_axis,
            mgp,
            tck,
            tcl,
            xpd,
            axt,
        })
    }
}
