//! Shared grDevices check.options and devPS.c colour handling.
use super::*;
use r_core::graphics::layout::ParValue;
use r_graphics_engine::Color;

/// Public options with the wrong mode or length keep the device default.
/// Registered positional calls have already passed through check.options.
pub(super) fn check_options(
    heap: &mut Heap,
    interner: &SymbolInterner,
    options: &mut [Option<ValueId>],
) {
    let fancy = heap
        .eval
        .options
        .iter()
        .find(|(name, _)| name == "useFancyQuotes")
        .is_none_or(|(_, id)| r_core::prim::scalar_as_logical(heap, interner, *id) == 1);
    let quote = |s: &str| {
        if fancy {
            format!("‘{s}’")
        } else {
            format!("'{s}'")
        }
    };
    let mut ignore = [false; 2];
    for check in ["mode", "length"] {
        let mut rejected = Vec::new();
        for (i, (&value, name)) in options.iter().zip(["bg", "fg"]).enumerate() {
            let Some(v) = value.filter(|v| *v != ValueId::NIL) else {
                continue;
            };
            let invalid = match check {
                "mode" => !matches!(heap.object(v), Some(RObject::String(_))),
                _ => r_core::prim::vector_length(heap, v) != Some(1),
            };
            if invalid {
                rejected.push(name);
                ignore[i] = true;
            }
        }
        if !rejected.is_empty() {
            let what = rejected
                .iter()
                .map(|s| quote(&format!("{check}({s})")))
                .collect::<Vec<_>>()
                .join(" and ");
            let fields = rejected
                .iter()
                .map(|s| quote(s))
                .collect::<Vec<_>>()
                .join(" & ");
            let verb = if rejected.len() == 1 {
                "differs"
            } else {
                "differ"
            };
            crate::par_specify::warn(
                heap,
                format!("{what} {verb} between new and previous\n\t ==> NOT changing {fields}"),
            );
        }
    }
    for (slot, skip) in options.iter_mut().zip(ignore) {
        if skip {
            *slot = None;
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Ink {
    pub bg: Color,
    pub fg: Color,
}

impl Ink {
    pub fn read(
        heap: &Heap,
        interner: &SymbolInterner,
        bg: Option<ValueId>,
        fg: Option<ValueId>,
        device: &str,
    ) -> Result<Self, EvalError> {
        let parse = |slot: Option<ValueId>, default: Color| -> Result<Color, EvalError> {
            let Some(value) = slot.filter(|v| *v != ValueId::NIL) else {
                return Ok(default);
            };
            let [r, g, b, a] = match heap.object(value) {
                Some(RObject::String(text)) if !text.is_empty() => {
                    if interner.string_text(text[0]) == "0" {
                        return Err(EvalError::TypeError("invalid color specification \"0\""));
                    }
                    crate::colors::color_channels(heap, interner, value, 0)?
                }
                Some(RObject::Integer(_) | RObject::Real(_)) => {
                    let n = crate::par_specify::as_integer(heap, interner, value);
                    if n == 0 {
                        return Err(EvalError::TypeError("invalid color specification \"0\""));
                    }
                    crate::colors::palette_channels(heap, n)?
                }
                _ => {
                    return Err(EvalError::Condition(format!(
                        "invalid foreground/background color ({device})"
                    )));
                }
            };
            Ok(Color {
                r: r as u8,
                g: g as u8,
                b: b as u8,
                a: a as u8,
            })
        };
        let bg = parse(
            bg,
            Color {
                a: 0,
                ..Color::WHITE
            },
        )?;
        let fg = parse(fg, Color::BLACK)?;
        if bg.a == 0 && fg.a == 0 {
            return Err(EvalError::Condition(format!(
                "invalid foreground/background color ({device})"
            )));
        }
        Ok(Self { bg, fg })
    }

    pub fn install(self, heap: &mut Heap) -> Result<(), EvalError> {
        for (key, Color { r, g, b, a }) in [("bg", self.bg), ("fg", self.fg), ("col", self.fg)] {
            let name = crate::colors::palette_name(u32::from_le_bytes([r, g, b, a]));
            heap.graphics
                .apply(key, &ParValue::String(name))
                .map_err(EvalError::Condition)?;
        }
        Ok(())
    }
}
