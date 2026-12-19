//! The bounded lookahead used by utils::read.table (GNU R utils/src/io.c).
use super::state::TextEncoding;
use super::*;

struct Header {
    quotes: String,
    comment: Option<char>,
    delimited: bool,
    skip_blank: bool,
    skip_nul: bool,
}

impl Header {
    fn record(
        &self,
        heap: &mut Heap,
        state: &mut ConnState,
    ) -> Result<Option<(String, bool)>, EvalError> {
        let mut record = String::new();
        let mut quote = None;
        loop {
            let pushed = state.pushback.pop();
            let window = if pushed.is_none() {
                state.window(heap, Request::Lines(1))?
            } else {
                None
            };
            let (line, used, terminated) = if let Some(text) = &pushed {
                (text.as_bytes(), 0, true)
            } else if let Some((line, used)) = text_line_records(state.remaining(&window)).next() {
                (line, used, used > line.len())
            } else {
                return Ok((!record.is_empty()).then_some((record, false)));
            };
            let bound = line.len().saturating_mul(3).saturating_add(1);
            heap.check_allocation(record.len().saturating_add(bound), 1)?;
            record
                .try_reserve(bound)
                .map_err(|_| EvalError::TypeError("allocation is too large"))?;
            let mut field_start = true;
            let mut comment = false;
            let mut escaped = false;
            for ch in String::from_utf8_lossy(line).chars() {
                if self.skip_nul && ch == '\0' {
                    continue;
                }
                record.push(ch);
                if comment {
                    continue;
                }
                if escaped {
                    escaped = false;
                    continue;
                }
                if let Some(q) = quote {
                    if !self.delimited && ch == '\\' {
                        escaped = true;
                    } else if ch == q {
                        quote = None;
                    }
                } else if Some(ch) == self.comment {
                    comment = true;
                } else if (field_start || self.delimited) && self.quotes.contains(ch) {
                    quote = Some(ch);
                } else {
                    field_start = ch.is_ascii_whitespace();
                }
            }
            state.cursor += used;
            if quote.is_none() || !terminated {
                return Ok(Some((record, terminated)));
            }
            record.push('\n');
        }
    }
}

pub(in crate::primitives) fn read(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
    caller_env: ValueId,
) -> EvalResult {
    let &[file, n, comment, blank, quotes, sep, nul] = values else {
        return Err(EvalError::TypeError("invalid readtablehead arguments").into());
    };
    let n = read_lines_limit(heap, interner, n, caller_env)?
        .filter(|&x| x > 0)
        .ok_or(EvalError::TypeError("invalid 'nlines' argument"))?;
    let comment = string_operand(heap, interner, comment)
        .filter(|s| s.len() <= 1)
        .ok_or(EvalError::TypeError("invalid 'comment.char' argument"))?;
    let header = Header {
        comment: comment.chars().next(),
        quotes: string_operand(heap, interner, quotes).unwrap_or_default(),
        delimited: string_operand(heap, interner, sep).is_some_and(|s| !s.is_empty()),
        skip_blank: coerce_logical_scalar(heap, blank)
            .ok()
            .flatten()
            .unwrap_or(true),
        skip_nul: coerce_logical_scalar(heap, nul)
            .ok()
            .flatten()
            .ok_or(EvalError::TypeError("invalid 'skipNul' argument"))?,
    };
    let cell = connection_cell(heap, file).ok_or(EvalError::TypeError("invalid connection"))?;
    let was_open = with_conn(heap, file, |s| s.open).unwrap_or(false);
    ensure_file_read_open(heap, file)?;
    let outcome = (|| -> EvalResult {
        let mut result = Vec::new();
        while result.len() < n {
            let (record, terminated, description, binary, strip_bom) = {
                let mut state = cell
                    .0
                    .try_borrow_mut()
                    .map_err(|_| EvalError::TypeError("invalid connection"))?;
                if !state.readable {
                    return Err(EvalError::TypeError("cannot read from this connection").into());
                }
                let start = state.cursor;
                let Some((line, terminated)) = header.record(heap, &mut state)? else {
                    break;
                };
                let end = state.input_len(heap)?;
                state.finish_text_read(start, end);
                (
                    line,
                    terminated,
                    state.description.clone(),
                    state.binary(),
                    start == 0 && state.text_encoding == TextEncoding::Utf8Bom,
                )
            };
            let record = if strip_bom {
                record.strip_prefix('\u{feff}').unwrap_or(&record)
            } else {
                &record
            };
            let blank = record.is_empty()
                || record.chars().next() == header.comment
                || (!header.delimited && record.trim_start().is_empty());
            if !header.skip_blank || !blank {
                let text = if let Some((first, _)) = record.split_once('\0') {
                    signal_warning(
                        heap,
                        interner,
                        &format!(
                            "line {} appears to contain embedded nulls",
                            result.len() + 1
                        ),
                        caller_env,
                    )?;
                    first
                } else {
                    record
                };
                heap.check_allocation(result.len() + 1, std::mem::size_of::<usize>())?;
                result.push(interner.intern_string(text));
            }
            if !terminated {
                let message =
                    format!("incomplete final line found by readTableHeader on '{description}'");
                if binary {
                    return Err(EvalError::Condition(message).into());
                }
                signal_warning(heap, interner, &message, caller_env)?;
                break;
            }
        }
        Ok(heap.alloc(RObject::String(result)))
    })();
    if !was_open {
        with_conn(heap, file, |s| s.close_input());
    }
    outcome
}
