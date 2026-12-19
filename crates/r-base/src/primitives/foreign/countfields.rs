use super::*;

const COUNTFIELDS_EOF: i32 = -1;

const COUNTFIELDS_NO_COMMENT: i32 = 100000;

struct CountfieldsScanner<'a> {
    bytes: &'a [u8],
    position: usize,
    save: i32,
    comment: i32,
}

impl<'a> CountfieldsScanner<'a> {
    fn raw_char(&mut self) -> i32 {
        if self.position >= self.bytes.len() {
            COUNTFIELDS_EOF
        } else {
            let out = self.bytes[self.position] as i32;
            self.position += 1;
            out
        }
    }

    fn scan_char(&mut self, in_quote: bool) -> i32 {
        let mut next = if self.save != 0 {
            let out = self.save;
            self.save = 0;
            out
        } else {
            self.raw_char()
        };
        if next == self.comment && !in_quote {
            loop {
                next = self.raw_char();
                if next == b'\n' as i32 || next == COUNTFIELDS_EOF {
                    break;
                }
            }
        }
        next
    }

    fn unscan(&mut self, c: i32) {
        self.save = c;
    }
}

fn countfields_string_scalar(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    _argument: &str,
) -> Result<String, EvalError> {
    match heap.object(value) {
        Some(RObject::String(values)) if !values.is_empty() => {
            Ok(interner.string_text(values[0]).to_string())
        }
        _ => Err(EvalError::TypeError("invalid scan argument")),
    }
}

fn countfields_integer_scalar(heap: &Heap, value: ValueId) -> i32 {
    match heap.object(value) {
        Some(RObject::Integer(values)) => values.first().copied().unwrap_or(i32::MIN),
        Some(RObject::Real(values)) => values
            .first()
            .map(|v| if v.is_nan() { i32::MIN } else { *v as i32 })
            .unwrap_or(i32::MIN),
        Some(RObject::Logical(values)) => values.first().copied().unwrap_or(i32::MIN),
        _ => i32::MIN,
    }
}

fn countfields_logical_scalar(heap: &Heap, value: ValueId) -> i32 {
    match heap.object(value) {
        Some(RObject::Logical(values)) => values.first().copied().unwrap_or(i32::MIN),
        Some(RObject::Integer(values)) => values.first().copied().unwrap_or(i32::MIN),
        _ => i32::MIN,
    }
}

fn countfields_is_space(c: i32) -> bool {
    matches!(c, 9..=13) || c == b' ' as i32
}

fn scan_countfields_bytes(
    bytes: &[u8],
    separator: i32,
    quoteset: &[u8],
    skip: i32,
    blank_lines_skip: i32,
    comment: i32,
) -> Result<Vec<i32>, String> {
    let mut scanner = CountfieldsScanner {
        bytes,
        position: 0,
        save: 0,
        comment,
    };
    let mut counts = Vec::new();
    for _ in 0..skip.max(0) {
        loop {
            let c = scanner.scan_char(false);
            if c == b'\n' as i32 || c == COUNTFIELDS_EOF {
                break;
            }
        }
    }

    let mut nfields: i32 = 0;
    let mut quote: i32 = 0;
    loop {
        let c = scanner.scan_char(quote != 0);
        if c == COUNTFIELDS_EOF {
            if nfields != 0 {
                counts.push(nfields);
            }
            break;
        }
        if c == b'\n' as i32 {
            if quote != 0 {
                counts.push(i32::MIN);
            } else if nfields != 0 || blank_lines_skip == 0 {
                counts.push(nfields);
                nfields = 0;
            }
            continue;
        }
        if separator != 0 {
            if nfields == 0 {
                nfields = 1;
            }
            if quote != 0 && c == quote {
                quote = 0;
            } else if quoteset.iter().any(|&q| q as i32 == c) {
                quote = c;
            }
            if c == separator && quote == 0 {
                nfields = nfields
                    .checked_add(1)
                    .ok_or_else(|| "too many fields in line".to_string())?;
            }
        } else if !countfields_is_space(c) {
            if quoteset.iter().any(|&q| q as i32 == c) {
                let opening_line = counts.len() + 1;
                loop {
                    let c2 = scanner.scan_char(true);
                    if c2 == c {
                        break;
                    }
                    if c2 == COUNTFIELDS_EOF {
                        return Err(format!(
                            "quoted string on line {opening_line} terminated by EOF"
                        ));
                    }
                    if c2 == b'\n' as i32 {
                        counts.push(i32::MIN);
                    }
                }
            } else {
                loop {
                    let c2 = scanner.scan_char(false);
                    if c2 == COUNTFIELDS_EOF {
                        scanner.unscan(b'\n' as i32);
                        break;
                    }
                    if countfields_is_space(c2) {
                        scanner.unscan(c2);
                        break;
                    }
                }
            }
            nfields = nfields
                .checked_add(1)
                .ok_or_else(|| "too many fields in line".to_string())?;
        }
    }
    Ok(counts)
}

pub(super) fn caller_env_global(heap: &Heap) -> ValueId {
    heap.eval
        .contexts
        .last()
        .map(|ctx| ctx.frame)
        .unwrap_or(heap.packages.base_env_id.unwrap_or(ValueId::NIL))
}

pub(super) fn countfields_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "countfields";
    if values.len() != 6 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 6));
    }
    let file = values[0];
    let separator_text = countfields_string_scalar(heap, interner, values[1], "sep")?;
    let quotes_text = countfields_string_scalar(heap, interner, values[2], "quote")?;
    let skip = countfields_integer_scalar(heap, values[3]).max(0);
    let blank_lines_skip = {
        let value = countfields_logical_scalar(heap, values[4]);
        if value == i32::MIN { 1 } else { value }
    };
    let comment_text = countfields_string_scalar(heap, interner, values[5], "comment.char")?;
    if comment_text.len() > 1 {
        return Err(EvalError::TypeError("invalid 'comment.char' argument").into());
    }
    let comment = comment_text
        .as_bytes()
        .first()
        .map_or(COUNTFIELDS_NO_COMMENT, |&byte| i32::from(byte));
    let separator = separator_text
        .as_bytes()
        .first()
        .map_or(0, |&byte| i32::from(byte));
    let quotes = quotes_text.as_bytes()[..quotes_text.len().min(9)].to_vec();

    let was_open = super::super::connections::with_conn(heap, file, |state| state.open)
        .ok_or(EvalError::TypeError("invalid connection"))?;
    super::super::connections::ensure_file_read_open(heap, file)?;
    let window = super::super::connections::read_window(
        heap,
        file,
        super::super::connections::Request::All,
    )?;
    let outcome = super::super::connections::with_conn(heap, file, |state| {
        if !state.readable {
            return Err("cannot read from this connection".to_string());
        }
        let bytes = state.remaining(&window);
        let counts =
            scan_countfields_bytes(bytes, separator, &quotes, skip, blank_lines_skip, comment)?;
        state.cursor += bytes.len();
        Ok(counts)
    });
    let counts = match outcome {
        Some(Ok(counts)) => counts,
        Some(Err(message)) => {
            if !was_open {
                let _ =
                    super::super::connections::with_conn(heap, file, |state| state.close_input());
            }
            return Err(EvalError::Condition(message).into());
        }
        None => return Err(EvalError::TypeError("invalid connection").into()),
    };
    if !was_open {
        let _ = super::super::connections::with_conn(heap, file, |state| {
            state.close_input();
            state.cursor = 0;
        });
    }
    if counts.is_empty() {
        return Ok(ValueId::NIL);
    }
    Ok(heap.alloc(RObject::Integer(counts)))
}
