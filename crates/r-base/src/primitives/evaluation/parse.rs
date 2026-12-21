use super::super::*;

/// Reconstruct the call text for warning attribution exactly as GNU's
/// deparse arranges — the head name riding tagged arguments deparsed
/// from the unevaluated pairlist.
/// Warning attribution for a primitive reached through `.Internal`: GNU's
/// internal bridge is transparent, so the nearest visible closure activation
/// supplies the user's own call (`complex("x")`) rather than the synthesized
/// inner formals (`complex(length.out, real, imaginary)`).
pub fn internal_transparent_call_text(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
) -> Option<String> {
    let primitive_call = heap.eval.primitive_call;
    let internal_bridge = matches!(
        heap.object(primitive_call),
        Some(RObject::Language { car, .. }) if matches!(
            heap.object(*car),
            Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == ".Internal"
        )
    );
    if !internal_bridge {
        return None;
    }
    heap.eval
        .contexts
        .iter()
        .rev()
        .map(|ctx| ctx.call)
        .find(|call| {
            matches!(heap.object(*call), Some(RObject::Language { .. }))
                && !matches!(
                    heap.object(*call),
                    Some(RObject::Language { car, .. }) if matches!(
                        heap.object(*car),
                        Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == ".Internal"
                    )
                )
        })
        .map(|call| r_core::print::deparse(heap, interner, call))
}

pub fn reconstruct_call_text(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    head: &str,
    args: ValueId,
) -> String {
    let mut pieces: Vec<String> = Vec::new();
    let mut cursor = args;
    let mut visited = std::collections::HashSet::new();
    while cursor != ValueId::NIL && visited.insert(cursor) {
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let value_text = r_core::print::deparse(heap, interner, car);
        let piece = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                let tag_text = interner.symbol_name(*name).to_string();
                format!("{} = {}", tag_text, value_text)
            }
            _ => value_text,
        };
        pieces.push(piece);
        if next == ValueId::NIL {
            break;
        }
        cursor = next;
    }
    format!("{}({})", head, pieces.join(", "))
}

/// `parse(text=, file=)` — source text parses through the legacy parser
/// inside a thread-local session, each top-level expression importing
/// into the new heap exactly as the sweep harness's upfront import does.
/// The dependency on the legacy parser is a migration bridge: the parse
/// tree crosses into ValueId form immediately, so evaluation stays
/// entirely in the new world.
pub fn parse_primitive(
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
            "file",
            "n",
            "text",
            "prompt",
            "keep.source",
            "srcfile",
            "encoding",
        ],
    )?;
    let string_values = |heap: &Heap, interner: &SymbolInterner, v: ValueId| -> Vec<String> {
        match heap.object(v) {
            Some(RObject::String(vals)) => vals
                .iter()
                .map(|s| interner.string_text(*s).to_string())
                .collect(),
            _ => Vec::new(),
        }
    };
    // text beats file; explicit NULL text falls through to file exactly
    // as GNU's argument resolution arranges.
    let ascii = heap.io.native_encoding == r_core::locale::NativeEncoding::Ascii;
    let utf8_literals = slots[6]
        .and_then(|v| string_operand(heap, interner, v))
        .as_deref()
        == Some("UTF-8");
    let file_strings = slots[0].map(|v| string_values(heap, interner, v));
    let (mut source, filename, is_file) = if let Some(v) = slots[2].filter(|&v| v != ValueId::NIL) {
        let Some(RObject::String(lines)) = heap.object(v) else {
            return Ok(heap.alloc(RObject::Expression(Vec::new())));
        };
        if lines.is_empty() {
            return Ok(heap.alloc(RObject::Expression(Vec::new())));
        }
        let mut source = Vec::new();
        for (i, &id) in lines.iter().enumerate() {
            // The text connection converts marked characters to the native
            // encoding before scanning. Explicit UTF-8 bypasses translation.
            let bytes = interner.string_bytes(id);
            let mark = interner.enc_mark(id);
            let native = heap.io.native_encoding;
            let visit = |emit: &mut dyn FnMut(&[u8])| -> Result<(), EvalError> {
                if (ascii && utf8_literals) || native == r_core::locale::NativeEncoding::Latin1 {
                    emit(if ascii {
                        bytes
                    } else {
                        interner.string_text(id).as_bytes()
                    });
                } else {
                    r_core::locale::visit_native_bytes(bytes, mark, native, |chunk| {
                        emit(chunk);
                        true
                    })
                    .map_err(EvalError::TypeError)?;
                }
                Ok(())
            };
            let mut extra = usize::from(i != 0);
            visit(&mut |part| extra = extra.saturating_add(part.len()))?;
            heap.check_allocation(source.len().saturating_add(extra), 1)?;
            source
                .try_reserve(extra)
                .map_err(|_| EvalError::TypeError("allocation is too large"))?;
            if i != 0 {
                source.push(b'\n');
            }
            visit(&mut |part| source.extend_from_slice(part))?;
        }
        (source, "<text>".to_string(), false)
    } else if let Some(f) = file_strings {
        let path = f.first().cloned().unwrap_or_default();
        if path.is_empty() {
            return Err(EvalError::Condition("cannot open file ''".to_string()).into());
        }
        let content = r_core::vfile::read_to_string(heap, &path).map_err(|_| {
            RSignal::from(EvalError::Condition(format!("cannot open file '{path}'")))
        })?;
        (content.into_bytes(), path, true)
    } else {
        (Vec::new(), "<text>".to_string(), false)
    };
    // CRLF normalizes to one newline before lexing and positions exactly
    // as the native scanner consumes it.
    if source.contains(&b'\r') {
        let mut out = 0;
        for i in 0..source.len() {
            if source[i] == b'\r' && source.get(i + 1) == Some(&b'\n') {
                continue;
            }
            source[out] = source[i];
            out += 1;
        }
        source.truncate(out);
    }

    // keep.source resolution exactly as GNU — the explicit argument
    // winning, the option defaulting FALSE in the noninteractive runtime.
    let keep = match slots[4] {
        Some(v) => logical_scalar(heap, v),
        None => match lookup_option(heap, interner, "keep.source") {
            Some(v) => logical_scalar(heap, v),
            None => false,
        },
    };
    let n_limit = match slots[1] {
        Some(v) => match heap.object(v) {
            Some(RObject::Real(vv)) if !vv.is_empty() => {
                if vv[0].is_nan() || vv[0] < 0.0 {
                    None
                } else {
                    Some(Some(vv[0] as usize))
                }
            }
            Some(RObject::Integer(vv)) if !vv.is_empty() => {
                if vv[0] == i32::MIN || vv[0] < 0 {
                    None
                } else {
                    Some(Some(vv[0] as usize))
                }
            }
            _ => None,
        },
        None => None,
    };
    if let Some(Some(0)) = n_limit {
        return Ok(heap.alloc(RObject::Expression(Vec::new())));
    }
    let n_limit = n_limit.flatten();

    // srcfile resolution exactly as GNU — an explicit environment flags
    // metadata even with keep.source FALSE, a character never creating
    // one, the default synthesizing a srcfilecopy when keeping source.
    let given_env = match slots[5] {
        Some(v) if matches!(heap.object(v), Some(RObject::Environment { .. })) => Some(v),
        _ => None,
    };
    // explicit NULL or character srcfile suppresses metadata even with
    // keep.source TRUE exactly as GNU's srcfile argument arranges — GNU
    // distinguishes at the R wrapper level, where a missing srcfile is
    // minted into a srcfilecopy before reaching the internal parse.
    let suppress_env = matches!(slots[5], Some(v) if v == ValueId::NIL || matches!(heap.object(v), Some(RObject::String(_))));
    let srcfile = if let Some(env) = given_env {
        Some(env)
    } else if keep && !suppress_env {
        // text lines preserving trailing empties exactly as splitlines
        // arranges; files dropping the single final terminator piece as
        // readLines arranges.
        let source = String::from_utf8_lossy(&source);
        let mut lines: Vec<String> = source.split('\n').map(|s| s.to_string()).collect();
        if is_file && source.ends_with('\n') {
            lines.pop();
        }
        Some(make_srcfilecopy(
            heap, interner, &filename, &lines, is_file, &source,
        ))
    } else {
        None
    };

    let warning_start = heap.conditions.parse_warning_schedule.len();
    let keep_data = srcfile.is_some()
        && lookup_option(heap, interner, "keep.parse.data")
            .is_some_and(|value| logical_scalar(heap, value));
    let diagnostic_filename = if let Some(env) = srcfile {
        let symbol = interner.intern_symbol("filename");
        r_core::env::lookup_in_frame(heap, env, symbol)
            .and_then(|b| string_operand(heap, interner, b.value))
            .unwrap_or_default()
    } else if let Some(value) = slots[5] {
        string_operand(heap, interner, value).unwrap_or_default()
    } else {
        filename
    };
    let mut parser = if ascii {
        r_core::parser::Parser::from_ascii_bytes(&source, utf8_literals, heap, interner)
    } else {
        r_core::parser::Parser::new(&String::from_utf8_lossy(&source), heap, interner)
    };
    parser.set_diagnostic_filename(diagnostic_filename);
    if let Some(env) = srcfile {
        parser.set_srcfile(env);
    }
    parser.set_file_input(is_file);
    let parsed = if srcfile.is_some() || n_limit.is_some() {
        parser.parse_with_srcrefs(n_limit).and_then(|value| {
            if keep_data {
                parser.record_parse_data()?;
            }
            Ok(value)
        })
    } else {
        parser
            .parse_top_level_expressions()
            .map(|items| heap.alloc(RObject::Expression(items)))
    };
    // An explicit parse() emits its own literal warnings in the current
    // handler scope. Its expression numbers do not belong to the outer
    // script's deferred warning schedule.
    if heap.conditions.parse_warning_schedule.len() > warning_start {
        let warnings = heap
            .conditions
            .parse_warning_schedule
            .split_off(warning_start);
        let roots = heap.eval.eval_roots.frame();
        // Warning handlers may collect before parse() returns or signals
        // a syntax error discovered after a completed expression.
        match &parsed {
            Ok(value) => {
                roots.protect(*value);
            }
            Err(r_core::parser::ParseError(_, Some(info))) => {
                roots.protect(info.call);
            }
            Err(_) => {}
        }
        for (_, message) in warnings {
            // Literal warnings belong to the public parse() closure, not
            // its private .parse_prim invocation with forwarded arguments.
            super::super::conditions::signal_warning(heap, interner, &message, caller_env)?;
        }
    }
    let error = match parsed {
        Ok(value) => return Ok(value),
        Err(error) => error,
    };
    // The C scanner consumes one byte of an invalid token. The context
    // can therefore end with a partial UTF-8 sequence. Keep its bytes.
    if ascii
        && error.1.is_none()
        && let Some((header, context)) = error.0.split_once('\n')
        && !context.is_ascii()
    {
        let mut message = header.as_bytes().to_vec();
        message.push(b'\n');
        message.extend(context.chars().map(|ch| ch as u8));
        return Err(EvalError::ByteCondition(message).into());
    }
    if let Some(info) = error.1 {
        let message = heap.alloc(RObject::String(vec![interner.intern_string(&error.0)]));
        let filename = heap.alloc(RObject::String(vec![
            interner.intern_string(&info.filename),
        ]));
        let value = match info.value {
            r_core::parser::ParseValue::Null => ValueId::NIL,
            r_core::parser::ParseValue::Name(name) => heap.alloc(RObject::String(vec![name])),
            r_core::parser::ParseValue::Integer(n) => heap.alloc(RObject::Integer(vec![n])),
            r_core::parser::ParseValue::Character(c) => heap.alloc(RObject::String(vec![
                interner.intern_string(&c.to_string()),
            ])),
        };
        let line = heap.alloc(RObject::Integer(vec![info.line as i32]));
        let column = heap.alloc(RObject::Integer(vec![info.column as i32]));
        let object = r_core::prim::named_list(
            heap,
            interner,
            vec![
                ("message", message),
                ("call", info.call),
                ("value", value),
                ("filename", filename),
                ("lineno", line),
                ("colno", column),
            ],
        )?;
        let classes = heap.alloc(RObject::String(
            [info.subclass, "parseError", "error", "condition"]
                .iter()
                .map(|s| interner.intern_string(s))
                .collect(),
        ));
        let condition = r_core::prim::copy_with_attrib(heap, interner, object, "class", classes)?;
        heap.retain_error_message(error.0.as_bytes())?;
        if info.call == ValueId::NIL {
            heap.conditions.error_call = ValueId::NO_CALL;
        } else {
            r_core::eval::set_error_call(heap, interner, info.call);
        }
        r_core::apply::signal_condition(heap, interner, condition, caller_env)?;
        heap.conditions.error_signaled = true;
    } else {
        // Ordinary syntax errors are attributed to parse(), not its
        // private .parse_prim call with the forwarded arguments.
        let call = r_core::apply::condition_call(heap, interner);
        r_core::eval::set_error_call(heap, interner, call);
    }
    Err(EvalError::Condition(error.0).into())
}

/// The synthesized srcfile environment exactly as parse.R's srcfilecopy
/// arranges — empty parent, the source lines and provenance fields,
/// classed c('srcfilecopy','srcfile'). The parser adds parseData after success.
pub(crate) fn make_srcfilecopy(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    filename: &str,
    lines: &[String],
    is_file: bool,
    source: &str,
) -> ValueId {
    let _ = source;
    let env = r_core::env::new_environment(heap, ValueId::EMPTY_ENV);
    let bind = |heap: &mut Heap,
                interner: &mut SymbolInterner,
                env: ValueId,
                name: &str,
                value: RObject| {
        let id = heap.alloc(value);
        let sym = interner.intern_symbol(name);
        let _ = r_core::env::define(heap, env, sym, id);
    };
    let filename_id = interner.intern_string(filename);
    bind(
        heap,
        interner,
        env,
        "filename",
        RObject::String(vec![filename_id]),
    );
    let line_ids: Vec<_> = lines.iter().map(|l| interner.intern_string(l)).collect();
    bind(heap, interner, env, "lines", RObject::String(line_ids));
    bind(
        heap,
        interner,
        env,
        "isFile",
        RObject::Logical(vec![is_file as i32]),
    );
    bind(
        heap,
        interner,
        env,
        "fixedNewlines",
        RObject::Logical(vec![1]),
    );
    let enc_id = interner.intern_string("unknown");
    bind(heap, interner, env, "Enc", RObject::String(vec![enc_id]));
    // the virtual cwd exactly as GETWD arranges under a path policy —
    // the host cwd never leaking through the sandbox.
    let wd = if heap.io.browser_files_enabled {
        r_core::vfile::browser_getwd(heap)
    } else if let Some(policy) = &heap.io.path_policy {
        policy.working_directory().to_owned()
    } else {
        std::env::current_dir()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default()
    };
    let wd_id = interner.intern_string(&wd);
    bind(heap, interner, env, "wd", RObject::String(vec![wd_id]));
    let stamp = if is_file
        && (heap.io.browser_files_enabled || heap.io.browser_files.contains_key(filename))
    {
        0.0
    } else if is_file {
        r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), filename)
            .and_then(|host| std::fs::metadata(&host).ok())
            .and_then(|md| md.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0)
    } else {
        web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0)
    };
    let stamp_id = heap.alloc(RObject::Real(vec![stamp]));
    let ts_class = heap.alloc(RObject::String(vec![
        interner.intern_string("POSIXct"),
        interner.intern_string("POSIXt"),
    ]));
    let stamp_id =
        copy_with_attrib(heap, interner, stamp_id, "class", ts_class).unwrap_or(stamp_id);
    let ts_sym = interner.intern_symbol("timestamp");
    let _ = r_core::env::define(heap, env, ts_sym, stamp_id);
    let class = heap.alloc(RObject::String(vec![
        interner.intern_string("srcfilecopy"),
        interner.intern_string("srcfile"),
    ]));
    copy_with_attrib(heap, interner, env, "class", class).unwrap_or(env)
}

/// GNU's brace-block deparsing exactly — nested braces and if/else
/// blocks rendering across lines with four-space indentation, the
/// keyword prefixes riding the emission exactly as deparse.c arranges.
pub(in crate::primitives) fn format_block_stmt(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    obj: ValueId,
    depth: usize,
    prefix: &str,
    lines: &mut Vec<String>,
) {
    let indent = "    ".repeat(depth);
    let head_name = match heap.object(obj) {
        Some(RObject::Language { car, .. }) => match heap.object(*car) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        },
        _ => None,
    };
    if head_name.as_deref() == Some("{") {
        lines.push(format!("{indent}{prefix}{{"));
        if let Some(RObject::Language { cdr, .. }) = heap.object(obj) {
            let mut cursor = *cdr;
            let mut visited = std::collections::HashSet::new();
            while cursor != ValueId::NIL && visited.insert(cursor) {
                let step = match heap.object(cursor) {
                    Some(RObject::Pairlist { car, cdr, .. }) => Some((*car, *cdr)),
                    _ => None,
                };
                match step {
                    Some((car, cdr)) => {
                        format_block_stmt(heap, interner, car, depth + 1, "", lines);
                        cursor = cdr;
                    }
                    _ => break,
                }
            }
        }
        lines.push(format!("{indent}}}"));
        return;
    }
    if head_name.as_deref() == Some("if") {
        let cells: Vec<ValueId> = match heap.object(obj) {
            Some(RObject::Language { cdr, .. }) => {
                let mut out = Vec::new();
                let mut cursor = *cdr;
                let mut visited = std::collections::HashSet::new();
                while cursor != ValueId::NIL && visited.insert(cursor) {
                    match heap.object(cursor) {
                        Some(RObject::Pairlist { car, cdr, .. }) => {
                            out.push(*car);
                            cursor = *cdr;
                        }
                        _ => break,
                    }
                }
                out
            }
            _ => Vec::new(),
        };
        if cells.len() >= 2 {
            let cond = r_core::print::deparse(heap, interner, cells[0]);
            let header = format!("{prefix}if ({cond}) ");
            let body = cells[1];
            let body_braced = match heap.object(body) {
                Some(RObject::Language { car, .. }) => match heap.object(*car) {
                    Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name) == "{",
                    _ => false,
                },
                _ => false,
            };
            if body_braced {
                format_block_stmt(heap, interner, body, depth, &header, lines);
            } else {
                lines.push(format!("{indent}{header}"));
                format_block_stmt(heap, interner, body, depth + 1, "", lines);
            }
            if let Some(alt) = cells.get(2) {
                format_block_stmt(heap, interner, *alt, depth, "else ", lines);
            }
            return;
        }
    }
    let stmt = r_core::print::deparse(heap, interner, obj);
    lines.push(format!("{indent}{prefix}{stmt}"));
}

/// Parse source text into the expression vector through the new world's
/// own parser — no legacy session, no bridge import: the migration's
/// canonical path. Syntax errors surface as conditions exactly as GNU's
/// parse() raises them.
pub fn parse_source(heap: &mut Heap, interner: &mut SymbolInterner, source: &str) -> EvalResult {
    // Empty source parses to the empty expression vector exactly as GNU.
    if source.trim().is_empty() {
        return Ok(heap.alloc(RObject::Expression(Vec::new())));
    }
    let expressions = r_core::parser::parse_native_expressions(source, heap, interner)
        .map_err(|error| RSignal::from(EvalError::Condition(error.0)))?;
    Ok(heap.alloc(RObject::Expression(expressions)))
}

#[cfg(test)]
mod native_parse_tests {
    #[test]
    fn native_labels_survive_deparse_parse_in_c_locale() {
        let mut session = crate::session::Session::try_new().expect("initialize session");
        session.heap.io.native_encoding = r_core::locale::NativeEncoding::Ascii;
        let result = session.eval_full(
            r#"x <- setNames(3.5^(1:3), paste0("3½^",1:3))
names(x)[2] <- ""
s <- deparse(x, backtick=TRUE, control="all")
dput(Encoding(s))
dput(identical(eval(parse(text=s)), x))
"#,
        );
        assert!(result.error.is_none(), "{:?}", result.error);
        assert_eq!(result.stdout_bytes, b"\"unknown\"\nTRUE\n");
    }

    #[test]
    fn parse_c_locale_translates_marked_text_and_rejects_raw_symbol_bytes() {
        let mut session = crate::session::Session::try_new().expect("initialize session");
        session.heap.io.native_encoding = r_core::locale::NativeEncoding::Ascii;
        let result = session.eval_full(r##"x <- rawToChar(as.raw(c(195,169)))
check <- function(s,enc="unknown") tryCatch(dput(parse(text=s, encoding=enc)), error=function(e)dput(conditionMessage(e)))
check(x)
check(paste0("a",x))
check(paste0('"',x,'"'))
check(paste0("#",x,"\n2"))
Encoding(x) <- "UTF-8"
check(paste0(x," <- 2"))
check(paste0('"',x,'"'))
check(x,"UTF-8")
Encoding(x) <- "bytes"
check(x)
"##);
        assert!(result.error.is_none(), "{:?}", result.error);
        assert_eq!(
            result.stdout_bytes,
            br##""<text>:1:1: unexpected invalid token\n1: \303\n    ^"
"<text>:1:2: unexpected invalid token\n1: a\303\n     ^"
expression("\303\251")
expression(2)
"<text>:1:1: unexpected '<'\n1: <\n    ^"
expression("<U+00E9>")
"<text>:1:1: unexpected invalid token\n1: \303\n    ^"
"translating strings with \"bytes\" encoding is not allowed"
"##
        );
    }
}
