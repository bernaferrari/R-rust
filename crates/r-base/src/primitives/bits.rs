//! Bit conversions from GNU R's raw.c. Bit zero and the low 32-bit
//! word always come first, independent of native byte order.
use super::*;

fn unpack(
    heap: &Heap,
    words: impl ExactSizeIterator<Item = u64>,
    width: usize,
) -> Result<RObject, RSignal> {
    heap.check_allocation(words.len(), width)?;
    let mut out = Vec::with_capacity(words.len() * width);
    for word in words {
        out.extend((0..width).map(|bit| ((word >> bit) & 1) as u8));
    }
    Ok(RObject::Raw(out))
}

fn pack<T: Copy + Into<i32>>(heap: &Heap, bits: &[T], kind: &str) -> Result<RObject, RSignal> {
    let width = match kind {
        "raw" => 8,
        "integer" => 32,
        _ => 64,
    };
    if !bits.len().is_multiple_of(width) {
        return Err(EvalError::Condition(format!(
            "argument 'x' must be a multiple of {width} long"
        ))
        .into());
    }
    heap.check_allocation(bits.len() / width, width / 8)?;
    let words = bits.chunks_exact(width).map(|chunk| {
        let mut word = 0u64;
        for &bit in chunk.iter().rev() {
            let value = bit.into();
            if value == r_core::object::NA_INTEGER {
                return Err(EvalError::Condition(
                    "argument 'x' must not contain NAs".into(),
                ));
            }
            word = (word << 1) | (value & 1) as u64;
        }
        Ok(word)
    });
    Ok(match kind {
        "raw" => RObject::Raw(
            words
                .map(|w| w.map(|x| x as u8))
                .collect::<Result<_, _>>()?,
        ),
        "integer" => RObject::Integer(
            words
                .map(|w| w.map(|x| x as i32))
                .collect::<Result<_, _>>()?,
        ),
        _ => RObject::Real(
            words
                .map(|w| w.map(f64::from_bits))
                .collect::<Result<_, _>>()?,
        ),
    })
}

pub(super) fn convert(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    name: &str,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let count = if matches!(name, "packBits" | "rawShift") {
        2
    } else {
        1
    };
    let operands = eval_args(heap, interner, args, caller_env, count)?;
    let x = operands[0];
    let result = match name {
        "rawToBits" | "rawShift" => {
            let shift = if name == "rawShift" {
                let id = coercion::coerce_integer(heap, interner, operands[1], caller_env)?;
                let Some(RObject::Integer(values)) = heap.object(id) else {
                    return Err(EvalError::Condition(
                        "argument 'n' must be a small integer".into(),
                    )
                    .into());
                };
                Some(values.first().copied().unwrap_or(i32::MIN))
            } else {
                None
            };
            let Some(RObject::Raw(values)) = heap.object(x) else {
                return Err(
                    EvalError::Condition("argument 'x' must be a raw vector".into()).into(),
                );
            };
            if let Some(n) = shift {
                if !(-8..=8).contains(&n) {
                    return Err(EvalError::Condition(
                        "argument 'n' must be a small integer".into(),
                    )
                    .into());
                }
                heap.check_allocation(values.len(), 1)?;
                let bytes = values
                    .iter()
                    .map(|&byte| {
                        if n >= 0 {
                            byte.checked_shl(n as u32).unwrap_or(0)
                        } else {
                            byte.checked_shr(n.unsigned_abs()).unwrap_or(0)
                        }
                    })
                    .collect();
                let out = heap.alloc(RObject::Raw(bytes));
                coercion::copy_shallow_attributes(heap, x, out);
                return Ok(out);
            }
            unpack(heap, values.iter().copied().map(u64::from), 8)?
        }
        "intToBits" => {
            let id = if matches!(heap.object(x), Some(RObject::Integer(_))) {
                x
            } else {
                coercion::coerce_integer(heap, interner, x, caller_env)?
            };
            let Some(RObject::Integer(values)) = heap.object(id) else {
                return Err(
                    EvalError::Condition("argument 'x' must be an integer vector".into()).into(),
                );
            };
            unpack(heap, values.iter().map(|&x| x as u32 as u64), 32)?
        }
        "numToBits" | "numToInts" => {
            let id = if matches!(heap.object(x), Some(RObject::Real(_))) {
                x
            } else {
                coercion::coerce_real(heap, interner, x)?
            };
            let Some(RObject::Real(values)) = heap.object(id) else {
                return Err(
                    EvalError::Condition("argument 'x' must be a numeric vector".into()).into(),
                );
            };
            let words = values.iter().map(|x| x.to_bits());
            if name == "numToInts" {
                heap.check_allocation(values.len(), 8)?;
                RObject::Integer(
                    words
                        .flat_map(|word| [word as i32, (word >> 32) as i32])
                        .collect(),
                )
            } else {
                unpack(heap, words, 64)?
            }
        }
        "packBits" => {
            let kind = match heap.object(operands[1]) {
                Some(RObject::String(v)) if v.len() == 1 => interner.string_text(v[0]),
                _ => {
                    return Err(EvalError::Condition(
                        "argument 'type' must be a character string".into(),
                    )
                    .into());
                }
            };
            match heap.object(x) {
                Some(RObject::Raw(v)) => pack(heap, v, kind)?,
                Some(RObject::Integer(v) | RObject::Logical(v)) => pack(heap, v, kind)?,
                _ => {
                    return Err(EvalError::Condition(
                        "argument 'x' must be raw, integer or logical".into(),
                    )
                    .into());
                }
            }
        }
        _ => return Err(EvalError::UnsupportedForm("unknown bit conversion").into()),
    };
    Ok(heap.alloc(result))
}
