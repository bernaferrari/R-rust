//! Row writer for utils' registered C_writetable entry point.
use super::*;

struct Format {
    missing: String,
    decimal: String,
    escape: bool,
}

impl Format {
    fn string(&self, out: &mut String, text: &str, quote: bool) {
        if text == "\0NA" {
            out.push_str(&self.missing);
            return;
        }
        if !quote {
            out.push_str(text);
            return;
        }
        out.push('"');
        for ch in text.chars() {
            if ch == '"' {
                out.push(if self.escape { '\\' } else { '"' });
            }
            out.push(ch);
        }
        out.push('"');
    }

    fn number(&self, out: &mut String, text: &str) {
        if self.decimal == "." {
            out.push_str(text);
        } else {
            out.push_str(&text.replace('.', &self.decimal));
        }
    }

    fn field(
        &self,
        out: &mut String,
        interner: &SymbolInterner,
        column: &RObject,
        index: usize,
        quote: bool,
    ) -> Result<(), EvalError> {
        match column {
            RObject::String(items) => self.string(out, interner.string_text(items[index]), quote),
            RObject::Logical(items) => out.push_str(match items[index] {
                0 => "FALSE",
                1 => "TRUE",
                _ => &self.missing,
            }),
            RObject::Integer(items) if items[index] != r_core::object::NA_INTEGER => {
                out.push_str(&items[index].to_string())
            }
            RObject::Real(items) if !items[index].is_nan() => {
                self.number(out, &r_core::print::format_real_scalar_d(items[index], 15))
            }
            RObject::Complex(items) if !items[index].r.is_nan() && !items[index].i.is_nan() => self
                .number(
                    out,
                    &r_core::print::format_complex_scalar_d(items[index], 15),
                ),
            RObject::Integer(_) | RObject::Real(_) | RObject::Complex(_) => {
                out.push_str(&self.missing)
            }
            RObject::Raw(items) => out.push_str(&format!("{:02x}", items[index])),
            _ => {
                return Err(EvalError::TypeError(
                    "unimplemented type 'list' in 'EncodeElement'",
                ));
            }
        }
        Ok(())
    }
}

pub(super) fn write(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    let &[x, con, n, p, rows, sep, eol, na, dec, quote, escape] = values else {
        return Err(EvalError::TypeError("invalid write.table arguments").into());
    };
    let invalid = EvalError::TypeError("invalid table dimensions");
    let n = usize::try_from(coercion::first_as_integer(heap, n)).map_err(|_| invalid.clone())?;
    let p = usize::try_from(coercion::first_as_integer(heap, p)).map_err(|_| invalid.clone())?;
    if p == 0 && rows == ValueId::NIL {
        return Err(invalid.into());
    }
    let text = |id| {
        string_operand(heap, interner, id)
            .ok_or(EvalError::TypeError("invalid write.table argument"))
    };
    let sep = text(sep)?;
    let eol = text(eol)?;
    let format = Format {
        missing: text(na)?,
        decimal: text(dec)?,
        escape: logical_scalar(heap, escape),
    };
    if format.decimal.len() != 1 {
        return Err(EvalError::TypeError("'dec' must be a single character").into());
    }
    let roots = heap.eval.eval_roots.frame();
    let mut cols = Vec::new();
    let matrix = !matches!(heap.object(x), Some(RObject::List(_)));
    if matrix {
        let x = r_core::prim::materialize_operand(heap, x)?;
        if vector_length(heap, x) != Some(n.checked_mul(p).ok_or(invalid.clone())?) {
            return Err(invalid.into());
        }
        cols.push(roots.protect(x));
    } else if let Some(RObject::List(items)) = heap.object(x) {
        if items.len() != p {
            return Err(invalid.into());
        }
        for item in items.clone() {
            let col = r_core::prim::materialize_operand(heap, item)?;
            let col = if is_factor(heap, interner, col) {
                coercion::coerce_character(heap, interner, col)?
            } else {
                col
            };
            if vector_length(heap, col) != Some(n) {
                return Err(EvalError::TypeError("corrupt data frame").into());
            }
            cols.push(roots.protect(col));
        }
    }
    let quoted = match heap.object(quote) {
        Some(RObject::Integer(indices)) => indices
            .iter()
            .map(|&i| i as usize)
            .collect::<std::collections::HashSet<_>>(),
        _ => return Err(EvalError::TypeError("invalid 'quote' specification").into()),
    };
    if rows != ValueId::NIL
        && !matches!(heap.object(rows),Some(RObject::String(names)) if names.len()==n)
    {
        return Err(EvalError::TypeError("invalid 'row.names' specification").into());
    }
    let mut buffer = String::new();
    for row in 0..n {
        if let Some(RObject::String(names)) = heap.object(rows) {
            format.string(
                &mut buffer,
                interner.string_text(names[row]),
                quoted.contains(&0),
            );
            // GNU emits the row-name separator even with no data columns.
            buffer.push_str(&sep);
        }
        for col in 0..p {
            if col > 0 {
                buffer.push_str(&sep);
            }
            let (id, index) = if matrix {
                (cols[0], row + col * n)
            } else {
                (cols[col], row)
            };
            format.field(
                &mut buffer,
                interner,
                heap.object(id).ok_or(invalid.clone())?,
                index,
                quoted.contains(&(col + 1)),
            )?;
        }
        buffer.push_str(&eol);
        heap.check_allocation(buffer.len(), 1)?;
        if buffer.len() >= 65536 || row + 1 == n {
            connections::connection_write_text(heap, interner, con, &buffer)?;
            buffer.clear();
        }
    }
    Ok(ValueId::NIL)
}
