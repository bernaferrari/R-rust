//! Pure-Rust Rd parser backing `tools::parse_Rd` (`.External2(C_parseRd, ...)`).
//!
//! Mirrors GNU `r-source/src/library/tools/src/gramRd.y` for top-level Rd
//! sections, comments, `\newcommand`/`\renewcommand` macro definitions,
//! user macro expansion with `#1`..`#9` parameter substitution and comment
//! stripping inside macro arguments, escaped characters (`\%`, `\\`, `\{`, `\}`),
//! and `Rd_tag` / `macros` / `class = "Rd"` attribution.

use std::collections::HashMap;

use super::*;

const MAX_MACRO_EXPANSIONS: usize = 4096;

/// Zero-argument Rd macros (matching `tools:::as.character.Rd`'s `ZEROARG`).
const ZERO_ARG_MACROS: &[&str] = &["\\cr", "\\dots", "\\ldots", "\\R", "\\tab"];

/// Two-argument Rd macros (matching `tools:::as.character.Rd`'s `MULTIARG`).
const TWO_ARG_MACROS: &[&str] = &[
    "\\section",
    "\\subsection",
    "\\enc",
    "\\method",
    "\\S3method",
    "\\S4method",
    "\\tabular",
    "\\if",
    "\\href",
];

/// Three-argument Rd macros.
const THREE_ARG_MACROS: &[&str] = &["\\ifelse"];

/// One-or-two-argument Rd macros (`\eqn`, `\deqn`, `\figure`, `\item`).
const ONE_OR_TWO_ARG_MACROS: &[&str] = &["\\eqn", "\\deqn", "\\figure", "\\item"];

/// Code/verbatim macros whose contents use `RCODE` or `VERB` text tags and
/// preserve inner `{...}` braces as balanced code blocks.
const RCODE_MACROS: &[&str] = &["\\usage", "\\examples", "\\Sexpr", "\\RdOpts"];
const VERB_MACROS: &[&str] = &[
    "\\verb",
    "\\out",
    "\\preformatted",
    "\\kbd",
    "\\samp",
    "\\option",
    "\\file",
    "\\env",
    "\\email",
    "\\url",
    "\\name",
    "\\alias",
    "\\docType",
    "\\keyword",
    "\\concept",
    "\\encoding",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum ParseMode {
    Text,
    RCode,
    Verb,
}

impl ParseMode {
    fn leaf_tag(self) -> &'static str {
        match self {
            ParseMode::Text => "TEXT",
            ParseMode::RCode => "RCODE",
            ParseMode::Verb => "VERB",
        }
    }
}

struct RdParser {
    buf: Vec<char>,
    pos: usize,
    macros: HashMap<String, (usize, String)>,
    new_macros: Vec<(String, String)>,
    expansions: usize,
    dynamic_flag: i32,
}

impl RdParser {
    fn new(input: &str, initial_macros: HashMap<String, (usize, String)>) -> Self {
        Self {
            buf: input.chars().collect(),
            pos: 0,
            macros: initial_macros,
            new_macros: Vec::new(),
            expansions: 0,
            dynamic_flag: 0,
        }
    }

    fn peek(&self) -> Option<char> {
        self.buf.get(self.pos).copied()
    }

    fn next_char(&mut self) -> Option<char> {
        let ch = self.buf.get(self.pos).copied()?;
        self.pos += 1;
        Some(ch)
    }

    fn skip_horizontal_ws(&mut self) {
        while let Some(c) = self.peek() {
            if c == ' ' || c == '\t' {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    /// Read a balanced `{...}` group as raw text (excluding outer braces).
    /// When `strip_comments` is true, unescaped `%` comments up to (but not
    /// including) `\n` are stripped, matching GNU `gramRd.y` macro argument
    /// collection.
    fn read_raw_brace_group(&mut self, strip_comments: bool) -> Result<String, EvalError> {
        if self.peek() != Some('{') {
            return Err(EvalError::Condition(
                "Rd syntax error: expected '{'".to_string(),
            ));
        }
        self.pos += 1;
        let mut depth = 1usize;
        let mut out = String::new();
        while let Some(c) = self.next_char() {
            if c == '\\' {
                out.push(c);
                if let Some(esc) = self.next_char() {
                    out.push(esc);
                }
                continue;
            }
            if c == '%' && strip_comments {
                while let Some(cc) = self.peek() {
                    if cc == '\n' {
                        break;
                    }
                    self.pos += 1;
                }
                continue;
            }
            if c == '{' {
                depth += 1;
                out.push(c);
            } else if c == '}' {
                depth -= 1;
                if depth == 0 {
                    return Ok(out);
                }
                out.push(c);
            } else {
                out.push(c);
            }
        }
        Err(EvalError::Condition(
            "Rd syntax error: unexpected end of input in brace group".to_string(),
        ))
    }

    /// Read an optional `[...]` option immediately following a macro name.
    fn read_optional_bracket(&mut self) -> Option<String> {
        if self.peek() != Some('[') {
            return None;
        }
        self.pos += 1;
        let mut depth = 1usize;
        let mut out = String::new();
        while let Some(c) = self.next_char() {
            if c == '\\' {
                out.push(c);
                if let Some(esc) = self.next_char() {
                    out.push(esc);
                }
                continue;
            }
            if c == '[' {
                depth += 1;
                out.push(c);
            } else if c == ']' {
                depth -= 1;
                if depth == 0 {
                    return Some(out);
                }
                out.push(c);
            } else {
                out.push(c);
            }
        }
        Some(out)
    }

    /// Read a `\name` macro identifier after the leading backslash has been consumed.
    fn read_macro_name(&mut self) -> String {
        let mut name = String::from("\\");
        while let Some(c) = self.peek() {
            if c.is_ascii_alphanumeric() || c == '_' {
                name.push(c);
                self.pos += 1;
            } else {
                break;
            }
        }
        name
    }

    fn parse_nodes(
        &mut self,
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        stop_on_close_brace: bool,
        mode: ParseMode,
    ) -> Result<Vec<ValueId>, RSignal> {
        let mut nodes: Vec<ValueId> = Vec::new();
        let mut text_buf = String::new();
        let mut inner_braces = 0usize;

        let flush_text = |text_buf: &mut String,
                          nodes: &mut Vec<ValueId>,
                          heap: &mut Heap,
                          interner: &mut SymbolInterner,
                          mode: ParseMode|
         -> Result<(), RSignal> {
            if !text_buf.is_empty() {
                let s = std::mem::take(text_buf);
                let node = alloc_tagged_string(heap, interner, &s, mode.leaf_tag())?;
                nodes.push(node);
            }
            Ok(())
        };

        while let Some(c) = self.peek() {
            if stop_on_close_brace && c == '}' {
                if inner_braces == 0 {
                    self.pos += 1;
                    flush_text(&mut text_buf, &mut nodes, heap, interner, mode)?;
                    return Ok(nodes);
                }
                inner_braces -= 1;
                self.pos += 1;
                text_buf.push('}');
                continue;
            }

            if mode != ParseMode::Text && c == '{' {
                inner_braces += 1;
                self.pos += 1;
                text_buf.push('{');
                continue;
            }

            if c == '\n' {
                self.pos += 1;
                text_buf.push('\n');
                flush_text(&mut text_buf, &mut nodes, heap, interner, mode)?;
                continue;
            }

            if c == '%' {
                flush_text(&mut text_buf, &mut nodes, heap, interner, mode)?;
                let mut comment = String::new();
                while let Some(cc) = self.peek() {
                    if cc == '\n' {
                        break;
                    }
                    comment.push(cc);
                    self.pos += 1;
                }
                let node = alloc_tagged_string(heap, interner, &comment, "COMMENT")?;
                nodes.push(node);
                continue;
            }

            if c == '\\' {
                // Peek next character to distinguish escapes vs macros.
                let next = self.buf.get(self.pos + 1).copied();
                match next {
                    Some(esc @ ('%' | '\\' | '{' | '}')) => {
                        self.pos += 2;
                        if mode == ParseMode::Verb {
                            text_buf.push('\\');
                            text_buf.push(esc);
                        } else {
                            text_buf.push(esc);
                        }
                        continue;
                    }
                    Some(ch) if ch.is_ascii_alphabetic() => {
                        self.pos += 1; // consume '\'
                        let macro_name = self.read_macro_name();
                        if mode == ParseMode::Verb && !self.macros.contains_key(&macro_name) {
                            text_buf.push_str(&macro_name);
                            continue;
                        }
                        if macro_name == "\\newcommand" || macro_name == "\\renewcommand" {
                            flush_text(&mut text_buf, &mut nodes, heap, interner, mode)?;
                            let target_name =
                                self.read_raw_brace_group(false).map_err(RSignal::from)?;
                            let body = self.read_raw_brace_group(false).map_err(RSignal::from)?;
                            let arity = macro_arity(&body);
                            let key = if target_name.starts_with('\\') {
                                target_name
                            } else {
                                format!("\\{target_name}")
                            };
                            self.macros.insert(key.clone(), (arity, body.clone()));
                            self.new_macros.push((key, body.clone()));
                            let raw_int = heap.alloc(RObject::Integer(vec![280 + arity as i32]));
                            let node = attach_rd_tag(heap, interner, raw_int, &macro_name)?;
                            let def_val =
                                heap.alloc(RObject::String(vec![interner.intern_string(&body)]));
                            let node =
                                copy_with_attrib(heap, interner, node, "definition", def_val)
                                    .map_err(RSignal::from)?;
                            nodes.push(node);
                            continue;
                        }

                        if let Some((arity, body)) = self.macros.get(&macro_name).cloned() {
                            flush_text(&mut text_buf, &mut nodes, heap, interner, mode)?;
                            self.expansions += 1;
                            if self.expansions > MAX_MACRO_EXPANSIONS {
                                return Err(EvalError::Condition(
                                    "Rd macro expansion exceeded maximum depth".to_string(),
                                )
                                .into());
                            }
                            let mut macro_args = Vec::with_capacity(arity);
                            for _ in 0..arity {
                                let arg = self.read_raw_brace_group(true).map_err(RSignal::from)?;
                                macro_args.push(arg);
                            }
                            let mut um_vec = Vec::with_capacity(1 + macro_args.len());
                            um_vec.push(interner.intern_string(&body));
                            for a in &macro_args {
                                um_vec.push(interner.intern_string(a));
                            }
                            let um_raw = heap.alloc(RObject::String(um_vec));
                            let um_node = attach_rd_tag(heap, interner, um_raw, "USERMACRO")?;
                            let mac_attr = heap
                                .alloc(RObject::String(vec![interner.intern_string(&macro_name)]));
                            let um_node =
                                copy_with_attrib(heap, interner, um_node, "macro", mac_attr)
                                    .map_err(RSignal::from)?;
                            nodes.push(um_node);

                            let expanded = substitute_macro_body(&body, &macro_args);
                            let expanded_chars: Vec<char> = expanded.chars().collect();
                            self.buf.splice(self.pos..self.pos, expanded_chars);
                            continue;
                        }

                        if mode == ParseMode::RCode {
                            // Inside \usage / \examples, standard Rd formatting macros
                            // like \dots or \method are parsed if followed by `{` or zero-arg;
                            // otherwise keep literal text.
                            if !ZERO_ARG_MACROS.contains(&macro_name.as_str())
                                && self.peek() != Some('{')
                                && self.peek() != Some('[')
                            {
                                text_buf.push_str(&macro_name);
                                continue;
                            }
                        }

                        flush_text(&mut text_buf, &mut nodes, heap, interner, mode)?;

                        if ZERO_ARG_MACROS.contains(&macro_name.as_str()) {
                            let empty = heap.alloc(RObject::List(Vec::new()));
                            let node = attach_rd_tag(heap, interner, empty, &macro_name)?;
                            nodes.push(node);
                            continue;
                        }

                        let option = self.read_optional_bracket();
                        let child_mode = if RCODE_MACROS.contains(&macro_name.as_str()) {
                            ParseMode::RCode
                        } else if VERB_MACROS.contains(&macro_name.as_str()) {
                            ParseMode::Verb
                        } else {
                            ParseMode::Text
                        };

                        let multi_count = if THREE_ARG_MACROS.contains(&macro_name.as_str()) {
                            Some(3usize)
                        } else if TWO_ARG_MACROS.contains(&macro_name.as_str()) {
                            Some(2usize)
                        } else if ONE_OR_TWO_ARG_MACROS.contains(&macro_name.as_str()) {
                            Some(0usize) // 1 or 2 args
                        } else {
                            None
                        };

                        let node = if let Some(count) = multi_count {
                            let mut groups = Vec::new();
                            let max_groups = if count == 0 { 2 } else { count };
                            for gi in 0..max_groups {
                                if gi > 0 {
                                    let saved = self.pos;
                                    self.skip_horizontal_ws();
                                    if self.peek() != Some('{') {
                                        self.pos = saved;
                                        break;
                                    }
                                }
                                if self.peek() != Some('{') {
                                    break;
                                }
                                self.pos += 1;
                                let sub = self.parse_nodes(heap, interner, true, child_mode)?;
                                let group_list = heap.alloc(RObject::List(sub));
                                groups.push(group_list);
                            }
                            let list = heap.alloc(RObject::List(groups));
                            attach_rd_tag(heap, interner, list, &macro_name)?
                        } else if self.peek() == Some('{') {
                            self.pos += 1;
                            let sub = self.parse_nodes(heap, interner, true, child_mode)?;
                            let list = heap.alloc(RObject::List(sub));
                            attach_rd_tag(heap, interner, list, &macro_name)?
                        } else {
                            let empty = heap.alloc(RObject::List(Vec::new()));
                            attach_rd_tag(heap, interner, empty, &macro_name)?
                        };

                        let node = if let Some(ref opt_text) = option {
                            let opt_val = alloc_tagged_string(heap, interner, opt_text, "TEXT")?;
                            copy_with_attrib(heap, interner, node, "Rd_option", opt_val)
                                .map_err(RSignal::from)?
                        } else {
                            node
                        };
                        let node = if macro_name == "\\Sexpr" {
                            // GNU gramRd.y dynamicFlag bits: 2=build, 4=install, 8=render;
                            // an explicit stage=... picks that stage, otherwise default 10 (2|8).
                            let flag = match option.as_deref() {
                                Some(opt) if opt.contains("stage=build") => 2,
                                Some(opt) if opt.contains("stage=install") => 4,
                                Some(opt) if opt.contains("stage=render") => 8,
                                _ => 10,
                            };
                            self.dynamic_flag |= flag;
                            let flag_val = heap.alloc(RObject::Integer(vec![flag]));
                            copy_with_attrib(heap, interner, node, "dynamicFlag", flag_val)
                                .map_err(RSignal::from)?
                        } else {
                            node
                        };
                        nodes.push(node);
                        continue;
                    }
                    _ => {
                        self.pos += 1;
                        text_buf.push('\\');
                        continue;
                    }
                }
            }

            if c == '{' && mode == ParseMode::Text {
                flush_text(&mut text_buf, &mut nodes, heap, interner, mode)?;
                self.pos += 1;
                let sub = self.parse_nodes(heap, interner, true, ParseMode::Text)?;
                let list = heap.alloc(RObject::List(sub));
                let node = attach_rd_tag(heap, interner, list, "LIST")?;
                nodes.push(node);
                continue;
            }

            self.pos += 1;
            text_buf.push(c);
        }

        flush_text(&mut text_buf, &mut nodes, heap, interner, mode)?;
        Ok(nodes)
    }
}

fn macro_arity(body: &str) -> usize {
    let mut max_arg = 0usize;
    let chars: Vec<char> = body.chars().collect();
    let mut i = 0;
    while i + 1 < chars.len() {
        if chars[i] == '#' {
            if let Some(d) = chars[i + 1].to_digit(10)
                && (1..=9).contains(&d)
            {
                max_arg = max_arg.max(d as usize);
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    max_arg
}

fn substitute_macro_body(body: &str, args: &[String]) -> String {
    let chars: Vec<char> = body.chars().collect();
    let mut out = String::with_capacity(body.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '#'
            && i + 1 < chars.len()
            && let Some(d) = chars[i + 1].to_digit(10)
            && (1..=9).contains(&d)
        {
            if let Some(arg) = args.get((d - 1) as usize) {
                out.push_str(arg);
            }
            i += 2;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn attach_rd_tag(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
    tag: &str,
) -> Result<ValueId, RSignal> {
    let tag_obj = heap.alloc(RObject::String(vec![interner.intern_string(tag)]));
    copy_with_attrib(heap, interner, value, "Rd_tag", tag_obj).map_err(RSignal::from)
}

fn alloc_tagged_string(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    text: &str,
    tag: &str,
) -> Result<ValueId, RSignal> {
    let raw = heap.alloc(RObject::String(vec![interner.intern_string(text)]));
    attach_rd_tag(heap, interner, raw, tag)
}

fn collect_macros_from_env(
    heap: &Heap,
    interner: &SymbolInterner,
    mut env_id: ValueId,
) -> HashMap<String, (usize, String)> {
    let mut chain = Vec::new();
    let mut hops = 0usize;
    while env_id != ValueId::EMPTY_ENV && env_id != ValueId::NIL && hops < 64 {
        chain.push(env_id);
        env_id = match heap.object(env_id) {
            Some(RObject::Environment { enclos, .. }) => *enclos,
            _ => break,
        };
        hops += 1;
    }
    let mut out = HashMap::new();
    for env in chain.into_iter().rev() {
        for sym in r_core::env::frame_symbols(heap, env) {
            if let Some(binding) = r_core::env::lookup_in_frame(heap, env, sym)
                && let Some(RObject::String(vals)) = heap.object(binding.value)
                && let Some(&s) = vals.first()
            {
                let name = interner.symbol_name(sym).to_string();
                let body = interner.string_text(s).to_string();
                let arity = macro_arity(&body);
                out.insert(name, (arity, body));
            }
        }
    }
    out
}

/// `.External2(C_parseRd, con, srcfile, encoding, verbose, basename, fragment, warningCalls, macros, warndups)`
pub(super) fn parse_rd_external(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
    caller_env: ValueId,
) -> EvalResult {
    if values.len() < 8 {
        return Err(
            EvalError::Condition("C_parseRd requires at least 8 arguments".to_string()).into(),
        );
    }
    let con = values[0];
    let macros_arg = values[7];

    // Read all lines from the connection using readLines(con, warn = FALSE).
    let warn_false = heap.alloc(RObject::Logical(vec![0]));
    let warn_sym = interner.intern_symbol("warn");
    let warn_tag = evaluation::name_sym_obj(heap, interner, warn_sym);
    let con_prom = heap.alloc(RObject::Promise {
        expr: con,
        env: caller_env,
        value: con,
    });
    let warn_prom = heap.alloc(RObject::Promise {
        expr: warn_false,
        env: caller_env,
        value: warn_false,
    });
    let tail = heap.alloc(RObject::Pairlist {
        car: warn_prom,
        cdr: ValueId::NIL,
        tag: warn_tag,
    });
    let rl_args = heap.alloc(RObject::Pairlist {
        car: con_prom,
        cdr: tail,
        tag: ValueId::NIL,
    });
    let lines_val = connections::readlines_primitive(heap, interner, rl_args, caller_env)?;
    let lines = string_vec(heap, interner, lines_val);
    let mut input = String::new();
    for line in &lines {
        input.push_str(line);
        input.push('\n');
    }

    let (macros_env, initial_macros) =
        if matches!(heap.object(macros_arg), Some(RObject::Environment { .. })) {
            let env = r_core::env::new_environment(heap, macros_arg);
            let collected = collect_macros_from_env(heap, interner, macros_arg);
            (env, collected)
        } else {
            (
                r_core::env::new_environment(heap, ValueId::EMPTY_ENV),
                HashMap::new(),
            )
        };

    let mut parser = RdParser::new(&input, initial_macros);
    let nodes = parser.parse_nodes(heap, interner, false, ParseMode::Text)?;

    for (name, body) in &parser.new_macros {
        let sym = interner.intern_symbol(name);
        let val = heap.alloc(RObject::String(vec![interner.intern_string(body)]));
        let _ = r_core::env::define(heap, macros_env, sym, val);
    }

    let rd_list = heap.alloc(RObject::List(nodes));
    let cls = heap.alloc(RObject::String(vec![interner.intern_string("Rd")]));
    let rd_list = copy_with_attrib(heap, interner, rd_list, "class", cls).map_err(RSignal::from)?;
    let rd_list = if parser.dynamic_flag != 0 {
        let flag_val = heap.alloc(RObject::Integer(vec![parser.dynamic_flag]));
        copy_with_attrib(heap, interner, rd_list, "dynamicFlag", flag_val).map_err(RSignal::from)?
    } else {
        rd_list
    };
    copy_with_attrib(heap, interner, rd_list, "macros", macros_env).map_err(RSignal::from)
}

/// `.Call(C_deparseRd, element, state)` — GNU `tools::deparseRd` (`gramRd.c`).
/// Escapes `%`, `\`, `{`, `}` according to `(braceDepth, inRString, mode, inEqn, quoteBraces)`
/// and returns `list(deparsed_string, updated_state)`.
pub(super) fn deparse_rd_call(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    element: ValueId,
    state_val: ValueId,
) -> EvalResult {
    let text = match heap.object(element) {
        Some(RObject::String(vals)) if !vals.is_empty() => {
            interner.string_text(vals[0]).to_string()
        }
        _ => return Err(EvalError::TypeError("element must be a character scalar").into()),
    };
    let mut state: Vec<i32> = match heap.object(state_val) {
        Some(RObject::Integer(vals)) => vals.clone(),
        Some(RObject::Real(vals)) => vals.iter().map(|&v| v as i32).collect(),
        _ => return Err(EvalError::TypeError("state must be an integer vector").into()),
    };
    if state.len() < 5 {
        return Err(EvalError::TypeError("state must have length 5").into());
    }
    let mut brace_depth = state[0];
    let mut in_r_string = state[1];
    let mode = state[2]; // 1=RLIKE, 2=LATEXLIKE, 3=VERB, 4=INOPTION, 5=COMMENT, 6=UNKNOWN
    let in_eqn = state[3] != 0;
    let quote_braces = state[4] != 0 || mode == 2;

    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut escaped_in_r_str = false;

    while let Some(ch) = chars.next() {
        if in_eqn {
            if mode == 1 {
                if in_r_string != 0 {
                    if !escaped_in_r_str && ch as i32 == in_r_string {
                        in_r_string = 0;
                    }
                    escaped_in_r_str = ch == '\\' && !escaped_in_r_str;
                } else if matches!(ch, '"' | '\'' | '`') {
                    in_r_string = ch as i32;
                    escaped_in_r_str = false;
                }
            }
            if quote_braces {
                match ch {
                    '\\' => {
                        if matches!(chars.peek(), Some('{' | '}')) {
                            out.push('\\');
                            out.push('\\');
                            if let Some(brace) = chars.next() {
                                out.push(brace);
                            }
                            continue;
                        }
                        out.push(ch);
                    }
                    '{' | '}' => {
                        out.push('\\');
                        out.push(ch);
                    }
                    _ => out.push(ch),
                }
            } else {
                out.push(ch);
            }
            continue;
        }

        if mode == 5 {
            if quote_braces {
                match ch {
                    '\\' => {
                        if matches!(chars.peek(), Some('{' | '}')) {
                            out.push('\\');
                            out.push('\\');
                            if let Some(brace) = chars.next() {
                                out.push(brace);
                            }
                            continue;
                        }
                        out.push(ch);
                    }
                    '{' | '}' => {
                        out.push('\\');
                        out.push(ch);
                    }
                    _ => out.push(ch),
                }
            } else {
                out.push(ch);
            }
            continue;
        }

        if mode == 6 {
            out.push(ch);
            continue;
        }

        if mode == 1 && in_r_string != 0 {
            if !escaped_in_r_str && ch as i32 == in_r_string {
                in_r_string = 0;
                out.push(ch);
                continue;
            }
            escaped_in_r_str = ch == '\\' && !escaped_in_r_str;
            match ch {
                '%' => {
                    out.push('\\');
                    out.push('%');
                }
                '{' | '}' if quote_braces => {
                    out.push('\\');
                    out.push(ch);
                }
                _ => out.push(ch),
            }
            continue;
        }

        match ch {
            '"' | '\'' | '`' if mode == 1 => {
                in_r_string = ch as i32;
                escaped_in_r_str = false;
                out.push(ch);
            }
            '%' => {
                out.push('\\');
                out.push('%');
            }
            '\\' => {
                out.push('\\');
                out.push('\\');
            }
            '{' => {
                if quote_braces {
                    out.push('\\');
                    out.push('{');
                } else {
                    brace_depth += 1;
                    out.push('{');
                }
            }
            '}' => {
                if quote_braces || brace_depth == 0 {
                    out.push('\\');
                    out.push('}');
                } else {
                    brace_depth -= 1;
                    out.push('}');
                }
            }
            _ => out.push(ch),
        }
    }

    state[0] = brace_depth;
    state[1] = in_r_string;
    let deparsed = heap.alloc(RObject::String(vec![interner.intern_string(&out)]));
    let state_out = heap.alloc(RObject::Integer(state));
    Ok(heap.alloc(RObject::List(vec![deparsed, state_out])))
}
