//! Field scanning shared by atomic and record-shaped scan() templates.
use super::*;
use r_core::intern::EncMark;
use r_core::object::{NA_INTEGER, NA_REAL_BITS, RComplex};

/// type.convert has already handled na.strings. Fuse its signed decimal
/// test and conversion so scanned integer fields are read only once. Leave
/// empty, all-missing, and ambiguous columns to the general R converter.
pub(in crate::primitives) fn decimal_integers(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let x = eval_args(heap, interner, args, caller, 1)?[0];
    let Some(RObject::String(fields)) = heap.object(x) else {
        return Ok(ValueId::NIL);
    };
    heap.check_allocation(fields.len(), size_of::<i32>())?;
    let mut values = Vec::with_capacity(fields.len());
    let mut present = false;
    for (i, &id) in fields.iter().enumerate() {
        if i.is_multiple_of(4096) {
            heap.check_numerical_limits()?;
        }
        let raw = interner.string_bytes(id);
        if raw == b"\0NA" {
            values.push(NA_INTEGER);
            continue;
        }
        let Some(value) = decimal(raw) else {
            return Ok(ValueId::NIL);
        };
        present = true;
        values.push(value);
    }
    if !present {
        return Ok(ValueId::NIL);
    }
    Ok(heap.alloc(RObject::Integer(values)))
}

// Nine digits fit a signed integer. Longer or non-decimal fields need
// the full precision and type inference rules of type.convert.
fn decimal(raw: &[u8]) -> Option<i32> {
    let (sign, digits) = match raw {
        [b'-', rest @ ..] => (-1, rest),
        [b'+', rest @ ..] => (1, rest),
        _ => (1, raw),
    };
    if !(1..=9).contains(&digits.len()) {
        return None;
    }
    let mut value = 0;
    for &digit in digits {
        if !digit.is_ascii_digit() {
            return None;
        }
        value = 10 * value + i32::from(digit - b'0');
    }
    Some(sign * value)
}

// Fuse scanning and conversion for rectangular, unquoted integer text.
// No input cursor is advanced, so a late exception anywhere in the file
// can fall back to the ordinary scan and type.convert methods.
pub(in crate::primitives) fn decimal_records(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let values = r_core::prim::eval_args_rooted(heap, interner, args, caller, 3, &roots)?;
    let (text, names, header) = (values[0], values[1], values[2]);
    let Some(RObject::String(v)) = heap.object(text) else {
        return Ok(ValueId::NIL);
    };
    let &[source] = v.as_slice() else {
        return Ok(ValueId::NIL);
    };
    if heap
        .get(text)
        .is_none_or(|s| s.attrib != ValueId::NIL || s.flags.s4())
    {
        return Ok(ValueId::NIL);
    }
    let Some(RObject::String(labels)) = heap.object(names) else {
        return Ok(ValueId::NIL);
    };
    let width = labels.len();
    let Some(skip) = logical_or_na(heap, header) else {
        return Ok(ValueId::NIL);
    };
    if width == 0 || !interner.string_text(source).is_ascii() {
        return Ok(ValueId::NIL);
    }
    // A registered character method must still receive the original text.
    let sym = interner.intern_symbol("type.convert.character");
    if dispatch::resolve_s3_method(heap, interner, caller, sym)?.is_some() {
        return Ok(ValueId::NIL);
    }
    let default = interner.intern_symbol("type.convert.default");
    if !dispatch::resolve_s3_method(heap, interner, caller, default)?
        .is_some_and(|(method, _)| dispatch::original_method(heap, default, method))
    {
        return Ok(ValueId::NIL);
    }
    let input = interner.string_text(source);
    let mut lines = input.lines();
    if skip
        && lines
            .next()
            .is_none_or(|line| line.is_empty() || line.contains(['"', '\r', '\0']))
    {
        return Ok(ValueId::NIL);
    }
    heap.check_allocation(width, size_of::<Vec<i32>>())?;
    let mut columns = vec![Vec::new(); width];
    for (i, line) in lines.enumerate() {
        if i.is_multiple_of(1024) {
            heap.check_numerical_limits()?;
        }
        heap.check_allocation((i + 1).saturating_mul(width), size_of::<RComplex>())?;
        let mut fields = line.as_bytes().split(|&b| b == b',');
        for column in &mut columns {
            let Some(value) = fields.next().and_then(decimal) else {
                return Ok(ValueId::NIL);
            };
            column.push(value);
        }
        if fields.next().is_some() {
            return Ok(ValueId::NIL);
        }
    }
    if columns[0].is_empty() {
        return Ok(ValueId::NIL);
    }
    let cols = columns
        .into_iter()
        .map(|v| roots.protect(heap.alloc(RObject::Integer(v))))
        .collect();
    let result = heap.alloc(RObject::List(cols));
    arithmetic::install_attribute_in_place(heap, interner, result, "names", names);
    Ok(result)
}

struct Syntax {
    sep: Option<char>,
    quotes: String,
    comment: Option<char>,
    escapes: bool,
    strip: Vec<bool>,
    skip_blank: bool,
}

fn escaped(chars: &mut Input<'_>) -> char {
    match chars.next() {
        Some('n') => '\n',
        Some('t') => '\t',
        Some('r') => '\r',
        Some('b') => '\x08',
        Some('v') => '\x0b',
        Some('f') => '\x0c',
        Some('a') => '\x07',
        Some(c @ ('0'..='7' | 'x')) => {
            let base = if c == 'x' { 16 } else { 8 };
            let mut value = c.to_digit(base).unwrap_or(0);
            for _ in 0..2 {
                let Some(digit) = chars.peek().and_then(|c| c.to_digit(base)) else {
                    break;
                };
                chars.next();
                value = value * base + digit;
            }
            char::from_u32(value).unwrap_or(char::REPLACEMENT_CHARACTER)
        }
        Some(c) => c,
        None => '\\',
    }
}

impl Syntax {
    fn plain_line<'a>(&self, bytes: &'a [u8]) -> Option<&'a str> {
        bytes.first()?;
        let end = bytes
            .iter()
            .position(|&b| b == b'\n')
            .unwrap_or(bytes.len());
        let line = &bytes[..end];
        if !line.is_ascii()
            || line.contains(&0)
            || line.contains(&b'\r')
            || self.quotes.bytes().any(|q| line.contains(&q))
        {
            return None;
        }
        std::str::from_utf8(line).ok()
    }

    // A newline ends a record except inside quotes. In whitespace mode a
    // closing quote also finishes the field immediately.
    fn record(
        &self,
        chars: &mut Input<'_>,
        offset: usize,
        field: &mut String,
        mut emit: impl FnMut(&str) -> Result<bool, EvalError>,
    ) -> Result<bool, EvalError> {
        // Borrow ordinary delimited fields straight from the connection.
        // Validate the whole line before emitting anything: quoted records
        // can span lines and must go through the state machine unchanged.
        if let Some(sep) = self.sep
            && sep.is_ascii()
            && sep != '\n'
            && self.comment.is_none()
            && !self.escapes
            && self.strip == [false]
            && chars.pushed.is_empty()
            && chars.pending.len() == 0
            && let Some(line) = self.plain_line(chars.bytes)
        {
            if line.is_empty() && self.skip_blank {
                chars.bytes = &chars.bytes[1..];
                return Ok(false);
            }
            let mut start = 0;
            for (end, _) in line.match_indices(sep) {
                chars.bytes = &chars.bytes[end + 1 - start..];
                if emit(&line[start..end])? {
                    return Ok(true);
                }
                start = end + 1;
            }
            chars.bytes = &chars.bytes[(line.len() + 1 - start).min(chars.bytes.len())..];
            emit(&line[start..])?;
            return Ok(false);
        }
        let mut fields = 0;
        field.clear();
        let mut quoted = None;
        let mut started = false;
        let mut keep = 0;
        let delimited = self.sep.is_some();
        while let Some(mut ch) = chars.next() {
            if ch == '\\' && self.escapes {
                ch = escaped(chars);
            }
            if let Some(q) = quoted {
                if ch == q {
                    if delimited && chars.peek() == Some(q) {
                        chars.next();
                        field.push(q);
                    } else {
                        quoted = None;
                        if !delimited {
                            if emit(field)? {
                                return Ok(true);
                            }
                            fields += 1;
                            field.clear();
                            started = false;
                        }
                    }
                } else if !self.escapes && ch == '\\' && chars.peek() == Some(q) {
                    chars.next();
                    field.push(q);
                } else {
                    field.push(ch);
                }
                keep = field.len();
                continue;
            }
            if Some(ch) == self.comment {
                chars.find(|&c| c == '\n');
                break;
            }
            if ch == '\n' {
                break;
            }
            if Some(ch) == self.sep || (!delimited && ch.is_whitespace()) {
                if delimited || started {
                    field.truncate(keep);
                    if emit(field)? {
                        return Ok(true);
                    }
                    fields += 1;
                    field.clear();
                    keep = 0;
                    started = false;
                }
                continue;
            }
            if (delimited || !started) && self.quotes.contains(ch) {
                quoted = Some(ch);
                started = true;
                continue;
            }
            let strip = self.strip[(offset + fields) % self.strip.len()];
            if strip && ch.is_whitespace() && !started {
                continue;
            }
            field.push(ch);
            if !strip || !ch.is_whitespace() {
                keep = field.len();
            }
            started = true;
        }
        if started || (delimited && fields != 0) || (fields == 0 && !self.skip_blank) {
            field.truncate(keep);
            emit(field)?;
        }
        Ok(false)
    }
}

fn complex(text: &str) -> Option<RComplex> {
    let parse = arithmetic::parse_gnu_double;
    let Some(body) = text.strip_suffix('i') else {
        return Some(RComplex {
            r: parse(text)?,
            i: 0.0,
        });
    };
    if let Some((split, _)) = body
        .char_indices()
        .skip(1)
        .find(|&(at, c)| matches!(c, '+' | '-') && !body[..at].ends_with(['e', 'E', 'p', 'P']))
    {
        return Some(RComplex {
            r: parse(&body[..split])?,
            i: parse(&body[split..])?,
        });
    }
    Some(RComplex {
        r: 0.0,
        i: if body.is_empty() {
            f64::from_bits(NA_REAL_BITS)
        } else {
            parse(body)?
        },
    })
}

struct Conversion {
    missing: Vec<String>,
    decimal: char,
    encoding: EncMark,
}

impl Conversion {
    fn push(
        &self,
        interner: &mut SymbolInterner,
        column: &mut RObject,
        field: &str,
    ) -> Result<(), EvalError> {
        let absent = self.missing.iter().any(|s| s == field);
        if let RObject::String(values) = column {
            values.push(if absent {
                interner.intern_string("\0NA")
            } else if field.is_ascii() {
                interner.intern_string(field)
            } else {
                interner.intern_string_marked(field, self.encoding)
            });
            return Ok(());
        }
        let missing = absent || field.trim().is_empty();
        let invalid = |expected: &str| {
            EvalError::Condition(format!("scan() expected '{expected}', got '{field}'"))
        };
        let na = f64::from_bits(NA_REAL_BITS);
        let mut value = field.trim();
        let replaced;
        if self.decimal != '.' && value.contains(self.decimal) {
            replaced = value.replace(self.decimal, ".");
            value = &replaced;
        }
        match column {
            RObject::Integer(v) => v.push(if missing {
                NA_INTEGER
            } else {
                value
                    .parse::<i32>()
                    .ok()
                    .filter(|&i| i != NA_INTEGER)
                    .ok_or_else(|| invalid("an integer"))?
            }),
            RObject::Real(v) => v.push(if missing {
                na
            } else {
                arithmetic::parse_gnu_double(value).ok_or_else(|| invalid("a real"))?
            }),
            RObject::Complex(v) => v.push(if missing {
                RComplex { r: na, i: na }
            } else {
                complex(value).ok_or_else(|| invalid("a complex"))?
            }),
            RObject::Logical(v) => v.push(if missing {
                NA_INTEGER
            } else {
                match value {
                    "T" | "TRUE" | "True" | "true" => 1,
                    "F" | "FALSE" | "False" | "false" => 0,
                    _ => return Err(invalid("a logical")),
                }
            }),
            RObject::Raw(v) => v.push(
                if missing || (value.len() == 1 && value.as_bytes()[0].is_ascii_hexdigit()) {
                    0
                } else {
                    if value.len() != 2 {
                        return Err(invalid("a raw"));
                    }
                    u8::from_str_radix(value, 16).map_err(|_| invalid("a raw"))?
                },
            ),
            RObject::Nil => {}
            _ => return Err(EvalError::TypeError("invalid 'what' argument")),
        }
        Ok(())
    }
}

fn template(heap: &Heap, what: ValueId) -> Result<RObject, EvalError> {
    Ok(match heap.object(what) {
        _ if what == ValueId::NIL => RObject::Nil,
        Some(RObject::String(_)) => RObject::String(Vec::new()),
        Some(RObject::Integer(_)) => RObject::Integer(Vec::new()),
        Some(RObject::Logical(_)) => RObject::Logical(Vec::new()),
        Some(RObject::Real(_)) => RObject::Real(Vec::new()),
        Some(RObject::Complex(_)) => RObject::Complex(Vec::new()),
        Some(RObject::Raw(_)) => RObject::Raw(Vec::new()),
        _ => return Err(EvalError::TypeError("invalid 'what' argument")),
    })
}

// Keep the undecoded suffix borrowed so a bounded scan can commit its
// exact byte position without decoding the rest of an open connection.
#[derive(Clone)]
struct Input<'a> {
    bytes: &'a [u8],
    latin1: bool,
    skip_nul: bool,
    saw_nul: bool,
    // Borrow the pushed lines in stack order. Peeking clones only cursors.
    pushed: &'a [String],
    offset: usize,
    pending: std::vec::IntoIter<char>,
    lookahead: bool,
}

impl Input<'_> {
    fn peek(&self) -> Option<char> {
        if self.pushed.is_empty() && self.pending.len() == 0 {
            let &b = self.bytes.first()?;
            if b.is_ascii() && b != 0 && b != b'\r' {
                return Some(char::from(b));
            }
        }
        self.clone().next()
    }

    // In whitespace mode fillBuffer reads trailing blanks and at most
    // one end of line. The next nonblank character remains available.
    fn finish_field(&mut self, syntax: &Syntax) {
        if syntax.sep.is_some() {
            return;
        }
        while matches!(self.peek(), Some(' ' | '\t')) {
            self.next();
        }
        if let Some(ch) = self.peek() {
            if Some(ch) == syntax.comment {
                self.find(|&c| c == '\n');
            } else if ch == '\n' {
                self.next();
            } else {
                self.lookahead = self.pushed.is_empty() && !self.bytes.is_empty();
            }
        }
    }
}

impl Iterator for Input<'_> {
    type Item = char;

    fn next(&mut self) -> Option<char> {
        if let Some((line, rest)) = self.pushed.split_last() {
            if let Some(c) = line[self.offset..].chars().next() {
                self.offset += c.len_utf8();
                return Some(c);
            }
            self.offset = 0;
            self.pushed = rest;
            return Some('\n');
        }
        if let Some(c) = self.pending.next() {
            return Some(c);
        }
        while let Some(rest) = self.bytes.strip_prefix(&[0]) {
            if !self.skip_nul {
                self.saw_nul = true;
            }
            self.bytes = rest;
        }
        let (&first, rest) = self.bytes.split_first()?;
        if first == b'\r' {
            self.bytes = rest.strip_prefix(b"\n").unwrap_or(rest);
            return Some('\n');
        }
        if first.is_ascii() || self.latin1 {
            self.bytes = rest;
            if (0x80..=0x9f).contains(&first) {
                self.pending = r_core::intern::latin1_bytes_text(&[first])
                    .chars()
                    .collect::<Vec<_>>()
                    .into_iter();
                return self.pending.next();
            }
            return Some(char::from(first));
        }
        // Inspect at most one code point. An invalid sequence consumes
        // exactly the bytes replaced by String::from_utf8_lossy.
        let chunk = self.bytes[..self.bytes.len().min(4)].utf8_chunks().next()?;
        if let Some(c) = chunk.valid().chars().next() {
            self.bytes = &self.bytes[c.len_utf8()..];
            Some(c)
        } else {
            self.bytes = &self.bytes[chunk.invalid().len()..];
            Some(char::REPLACEMENT_CHARACTER)
        }
    }
}

fn with_source(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    bound: &[Option<ValueId>],
    skip: usize,
    nlines: usize,
    scan: impl FnOnce(&Heap, &mut SymbolInterner, &mut Input<'_>) -> Result<(), RSignal>,
) -> Result<(), RSignal> {
    let text = bound[20].filter(|v| *v != ValueId::NIL);
    let encoding = bound[18]
        .and_then(|id| string_operand(heap, interner, id))
        .unwrap_or_default();
    let latin1 = match encoding.to_ascii_lowercase().as_str() {
        _ if text.is_some() => false,
        "latin1" | "iso-8859-1" => true,
        "" | "native.enc" | "utf-8" | "utf8" | "utf-8-bom" => false,
        _ => return Err(EvalError::TypeError("invalid connection").into()),
    };
    let strip_bom = encoding.eq_ignore_ascii_case("utf-8-bom")
        || (!latin1 && heap.io.native_encoding == r_core::locale::NativeEncoding::Utf8);
    let skip_nul = bound[21].is_some_and(|id| logical_scalar(heap, id));
    let consume = |heap: &Heap,
                   interner: &mut SymbolInterner,
                   bytes: &[u8],
                   cursor: &mut usize,
                   prefix: Option<char>,
                   pushed: &[String],
                   at_start: bool| {
        let start = (*cursor).min(bytes.len());
        let rest = &bytes[start..];
        let skipped_push = skip.min(pushed.len());
        let skip = skip - skipped_push;
        let pushed = &pushed[..pushed.len() - skipped_push];
        let held = if nlines == 0 {
            pushed.len()
        } else {
            nlines.min(pushed.len())
        };
        let first = pushed.len() - held;
        let skipped: usize = text_line_records(rest).take(skip).map(|(_, n)| n).sum();
        let rest = &rest[skipped..];
        let len = if nlines == 0 {
            rest.len()
        } else {
            text_line_records(rest)
                .take(nlines - held)
                .map(|(_, n)| n)
                .sum()
        };
        let mut input = Input {
            bytes: &rest[..len],
            latin1,
            skip_nul,
            saw_nul: false,
            pushed: &pushed[first..],
            offset: 0,
            pending: prefix
                .filter(|_| skip == 0)
                .into_iter()
                .collect::<Vec<_>>()
                .into_iter(),
            lookahead: false,
        };
        if at_start && start + skipped == 0 && strip_bom {
            input.bytes = input
                .bytes
                .strip_prefix(b"\xef\xbb\xbf")
                .unwrap_or(input.bytes);
        }
        let result = scan(heap, interner, &mut input);
        *cursor = start + skipped + (len - input.bytes.len());
        (
            result,
            input.lookahead,
            first + input.pushed.len(),
            input.offset,
        )
    };
    if let Some(text) = text {
        let mut joined = string_vec(heap, interner, text).join("\n");
        joined.push('\n');
        return consume(heap, interner, joined.as_bytes(), &mut 0, None, &[], true).0;
    }
    let file = bound[0].ok_or(EvalError::TypeError("scan requires a file"))?;
    if is_connection(heap, file) {
        ensure_file_read_open(heap, file)?;
        let cell = connection_cell(heap, file).ok_or(EvalError::TypeError("invalid connection"))?;
        let mut state = cell
            .0
            .try_borrow_mut()
            .map_err(|_| EvalError::TypeError("invalid connection"))?;
        if !state.open || !state.readable {
            return Err(EvalError::TypeError("invalid connection").into());
        }
        state.begin_read();
        let prefix = state.take_scan_prefix();
        let start = state.cursor;
        let request = if nlines == 0 {
            Request::All
        } else {
            Request::Lines(skip.saturating_add(nlines))
        };
        let window = state.window(heap, request)?;
        let bytes = state.remaining(&window);
        let mut used = 0;
        let (result, lookahead, left, consumed) = consume(
            heap,
            interner,
            bytes,
            &mut used,
            prefix,
            &state.pushback,
            start == 0,
        );
        let next = if lookahead {
            bytes.get(used).copied()
        } else {
            None
        };
        state.pushback.truncate(left);
        if consumed > 0
            && let Some(line) = state.pushback.last_mut()
        {
            line.drain(..consumed);
        }
        state.cursor += used;
        if let Some(byte) = next {
            state.positions.scan_lookahead = Some((state.cursor, byte));
            state.cursor += 1;
        }
        let end = state.input_len(heap)?;
        state.finish_text_read(start, end);
        result
    } else {
        let path = string_operand(heap, interner, file).unwrap_or_default();
        let request = if nlines == 0 {
            Request::All
        } else {
            Request::Lines(skip.saturating_add(nlines))
        };
        let (source, plain) = FileInput::open(heap, &path, "r", false)?;
        let window = source.window(heap, 0, request)?;
        let bytes = window
            .as_ref()
            .map_or(plain.as_slice(), |w| w.bytes.as_slice());
        consume(heap, interner, bytes, &mut 0, None, &[], true).0
    }
}

pub fn scan_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = bind_formals(
        heap,
        interner,
        args,
        caller_env,
        &[
            "file",
            "what",
            "nmax",
            "n",
            "sep",
            "quote",
            "dec",
            "skip",
            "nlines",
            "na.strings",
            "flush",
            "fill",
            "strip.white",
            "quiet",
            "blank.lines.skip",
            "multi.line",
            "comment.char",
            "allowEscapes",
            "fileEncoding",
            "encoding",
            "text",
            "skipNul",
        ],
    )?;
    let count =
        |id: Option<ValueId>| id.map_or(0, |v| coercion::first_as_integer(heap, v).max(0) as usize);
    if bound[2].is_some() && bound[3].is_some() {
        return Err(
            EvalError::Condition("either specify 'nmax' or 'n', but not both.".into()).into(),
        );
    }
    let max = if bound[3].is_some() {
        count(bound[3])
            / bound[1]
                .and_then(|v| vector_length(heap, v))
                .unwrap_or(1)
                .max(1)
    } else {
        count(bound[2])
    };
    let skip = count(bound[7]);
    let nlines = count(bound[8]);
    let what = bound[1].unwrap_or(ValueId::NIL);
    let records = matches!(heap.object(what), Some(RObject::List(_)));
    let mut columns = match heap.object(what) {
        Some(RObject::List(items)) if !items.is_empty() => items
            .iter()
            .map(|&v| template(heap, v))
            .collect::<Result<Vec<_>, _>>()?,
        _ if what == ValueId::NIL => vec![RObject::Real(Vec::new())],
        _ => vec![template(heap, what)?],
    };
    let width = columns.len();
    let flag = |idx: usize, default: bool| {
        bound[idx]
            .and_then(|id| logical_or_na(heap, id))
            .unwrap_or(default)
    };
    let option = |idx: usize| bound[idx].and_then(|id| string_operand(heap, interner, id));
    let sep = option(4).and_then(|v| v.chars().next());
    let quotes = option(5).unwrap_or_else(|| {
        if sep == Some('\n') {
            String::new()
        } else {
            "'\"".into()
        }
    });
    let strip = match bound[12].and_then(|id| heap.object(id)) {
        Some(RObject::Logical(values)) if values.len() == 1 || values.len() == width => {
            values.iter().map(|&v| v == 1).collect()
        }
        None => vec![false],
        _ => return Err(EvalError::TypeError("invalid 'strip.white' length").into()),
    };
    let syntax = Syntax {
        sep,
        quotes,
        comment: option(16).and_then(|v| v.chars().next()),
        escapes: flag(17, false),
        strip,
        skip_blank: flag(14, true),
    };
    let conversion = Conversion {
        missing: bound[9].map_or_else(
            || vec!["NA".to_string()],
            |id| string_vec(heap, interner, id),
        ),
        decimal: option(6).and_then(|v| v.chars().next()).unwrap_or('.'),
        encoding: match option(19).as_deref() {
            Some("UTF-8") => EncMark::Utf8,
            Some("latin1") => EncMark::Latin1,
            _ => EncMark::Unknown,
        },
    };
    let flush = flag(10, false);
    let fill = flag(11, false);
    let quiet = flag(13, false);
    let multiline = flag(15, true);
    let mut row = 0usize;
    let mut saw_nul = false;
    with_source(
        heap,
        interner,
        &bound,
        skip,
        nlines,
        |heap, interner, chars| {
            let mut column = 0;
            let mut line = 0;
            // Reuse field storage across records as well as columns.
            let mut field_buffer = String::new();
            while chars.peek().is_some() {
                line += 1;
                // Feed each field directly into its typed column. A single long
                // line must not allocate a second vector of temporary strings.
                let mid_line = syntax.record(chars, column, &mut field_buffer, |field| {
                    if column == 0 {
                        heap.check_allocation(
                            (row + 1).saturating_mul(width),
                            std::mem::size_of::<RComplex>(),
                        )?;
                    }
                    conversion.push(interner, &mut columns[column], field)?;
                    column += 1;
                    if column == width {
                        row += 1;
                        column = 0;
                        // GNU applies nmax to lists only at a line boundary.
                        return Ok(flush || (!records && max != 0 && row == max));
                    }
                    Ok(false)
                })?;
                let at_limit = max != 0 && row >= max;
                if mid_line {
                    if !records && at_limit {
                        chars.finish_field(&syntax);
                    } else {
                        chars.find(|&c| c == '\n');
                    }
                }
                if at_limit && (!fill || column == 0) {
                    break;
                }
                if column != 0 && (fill || !multiline || chars.peek().is_none()) {
                    if !fill && !multiline {
                        return Err(EvalError::Condition(format!(
                            "line {line} did not have {width} elements"
                        ))
                        .into());
                    }
                    for col in &mut columns[column..] {
                        conversion.push(interner, col, "")?;
                    }
                    column = 0;
                    row += 1;
                    if max != 0 && row >= max {
                        break;
                    }
                }
            }
            saw_nul = chars.saw_nul;
            Ok(())
        },
    )?;
    if saw_nul {
        signal_warning(heap, interner, "embedded nul(s) found in input", caller_env)?;
    }
    if !quiet {
        let noun = if records { "record" } else { "item" };
        let plural = if row == 1 { "" } else { "s" };
        heap.io
            .emit_message(&format!("Read {row} {noun}{plural}\n"));
    }
    if !records {
        return Ok(heap.alloc(columns.remove(0)));
    }
    let items = columns
        .into_iter()
        .map(|col| {
            if matches!(col, RObject::Nil) {
                ValueId::NIL
            } else {
                heap.alloc(col)
            }
        })
        .collect();
    let list = heap.alloc(RObject::List(items));
    if let Some(names) = get_attrib(heap, interner, what, "names") {
        return copy_with_attrib(heap, interner, list, "names", names).map_err(RSignal::from);
    }
    Ok(list)
}
