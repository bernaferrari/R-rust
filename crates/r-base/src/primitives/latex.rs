//! Pure-Rust LaTeX parser backing `tools::parseLatex` (`.External2(C_parseLatex, ...)`).
//!
//! Mirrors GNU `r-source/src/library/tools/src/gramLatex.y`: produces a list of
//! nodes tagged with `latex_tag` (`TEXT`, `MACRO`, `BLOCK`, `COMMENT`, `MATH`,
//! `DISPLAYMATH`, `ENVIRONMENT`, `VERB`, `DEFINITION`), `srcref` attributes
//! referencing the caller's `srcfile`, and `class = "LaTeX"` on the top-level list.

use std::collections::HashSet;

use super::*;

#[derive(Clone, Copy)]
struct Pos {
    line: i32,
    col: i32,
}

#[derive(Clone, Copy)]
struct Span {
    start: Pos,
    end: Pos,
}

enum LatexNode {
    Leaf {
        tag: &'static str,
        text: String,
        span: Span,
    },
    List {
        tag: &'static str,
        items: Vec<LatexNode>,
        span: Span,
    },
    Environment {
        name: String,
        body: Vec<LatexNode>,
        span: Span,
    },
}

struct LatexParser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    line: i32,
    col: i32,
    verbatim_envs: HashSet<String>,
    verb_macros: HashSet<String>,
    def_cmds: HashSet<String>,
    def_envs: HashSet<String>,
    in_definition: bool,
}

impl<'a> LatexParser<'a> {
    fn new(
        src: &'a str,
        verbatim_envs: HashSet<String>,
        verb_macros: HashSet<String>,
        def_cmds: HashSet<String>,
        def_envs: HashSet<String>,
    ) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
            line: 1,
            col: 1,
            verbatim_envs,
            verb_macros,
            def_cmds,
            def_envs,
            in_definition: false,
        }
    }

    fn cur_pos(&self) -> Pos {
        Pos {
            line: self.line,
            col: self.col,
        }
    }

    fn prev_char_pos(&self) -> Pos {
        Pos {
            line: self.line,
            col: (self.col - 1).max(1),
        }
    }

    fn peek_byte(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn next_char(&mut self) -> Option<char> {
        let ch = self.src[self.pos..].chars().next()?;
        self.pos += ch.len_utf8();
        if ch == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(ch)
    }

    fn parse_error(&self, pos: Pos, msg: impl std::fmt::Display) -> RSignal {
        EvalError::Condition(format!("Parse error at {}:{}: {msg}", pos.line, pos.col)).into()
    }

    fn skip_ws_and_comments_into(&mut self, out: &mut Vec<LatexNode>) {
        while let Some(b) = self.peek_byte() {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.next_char();
            } else if b == b'%' {
                out.push(self.read_comment());
            } else {
                break;
            }
        }
    }

    fn read_comment(&mut self) -> LatexNode {
        let start = self.cur_pos();
        let begin = self.pos;
        let mut last_end = start;
        while let Some(ch) = self.next_char() {
            last_end = if ch == '\n' {
                Pos {
                    line: self.line - 1,
                    col: last_end.col + 1,
                }
            } else {
                self.prev_char_pos()
            };
            if ch == '\n' {
                break;
            }
        }
        LatexNode::Leaf {
            tag: "COMMENT",
            text: self.src[begin..self.pos].to_string(),
            span: Span {
                start,
                end: last_end,
            },
        }
    }

    fn read_macro_token(&mut self) -> (String, Span) {
        let start = self.cur_pos();
        let begin = self.pos;
        self.next_char(); // '\\'
        let Some(first) = self.peek_byte() else {
            return (
                "\\".to_string(),
                Span {
                    start,
                    end: self.prev_char_pos(),
                },
            );
        };
        if first.is_ascii_alphabetic() {
            while let Some(b) = self.peek_byte() {
                if b.is_ascii_alphabetic() {
                    self.next_char();
                } else {
                    break;
                }
            }
            let text = self.src[begin..self.pos].to_string();
            // GNU gramLatex.y swallows one trailing space after an alphabetic
            // control word into its srcref while keeping the macro string clean.
            let mut end = self.prev_char_pos();
            if self.peek_byte() == Some(b' ') {
                self.next_char();
                end = self.prev_char_pos();
            }
            (text, Span { start, end })
        } else {
            self.next_char();
            let text = self.src[begin..self.pos].to_string();
            (
                text,
                Span {
                    start,
                    end: self.prev_char_pos(),
                },
            )
        }
    }

    fn read_verb_command(&mut self, macro_text: String, start: Pos) -> Result<LatexNode, RSignal> {
        let mut text = macro_text;
        if self.peek_byte() == Some(b'*') {
            self.next_char();
            text.push('*');
        }
        let Some(delim) = self.next_char() else {
            return Err(self.parse_error(start, "unexpected end of input in \\verb"));
        };
        text.push(delim);
        let mut closed = false;
        while let Some(ch) = self.next_char() {
            text.push(ch);
            if ch == delim {
                closed = true;
                break;
            }
        }
        if !closed {
            return Err(self.parse_error(start, "unterminated \\verb"));
        }
        Ok(LatexNode::Leaf {
            tag: "VERB",
            text,
            span: Span {
                start,
                end: self.prev_char_pos(),
            },
        })
    }

    fn read_verb_keyword(&mut self, macro_text: String, start: Pos) -> Result<LatexNode, RSignal> {
        let mut text = macro_text;
        // Read optional [...] followed by required {...} (e.g. \Sexpr[stage=render]{1+1}).
        if self.peek_byte() == Some(b'[') {
            let mut depth = 0usize;
            while let Some(ch) = self.next_char() {
                text.push(ch);
                if ch == '[' {
                    depth += 1;
                } else if ch == ']' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
        }
        if self.peek_byte() == Some(b'{') {
            let mut depth = 0usize;
            let mut closed = false;
            while let Some(ch) = self.next_char() {
                text.push(ch);
                if ch == '{' {
                    depth += 1;
                } else if ch == '}' {
                    depth -= 1;
                    if depth == 0 {
                        closed = true;
                        break;
                    }
                }
            }
            if !closed {
                return Err(self.parse_error(start, "unterminated verbatim macro block"));
            }
        }
        Ok(LatexNode::Leaf {
            tag: "VERB",
            text,
            span: Span {
                start,
                end: self.prev_char_pos(),
            },
        })
    }

    fn read_braced_raw(&mut self) -> Result<String, RSignal> {
        let err_pos = self.cur_pos();
        if self.next_char() != Some('{') {
            return Err(self.parse_error(err_pos, "expected '{'"));
        }
        let begin = self.pos;
        while let Some(b) = self.peek_byte() {
            if b == b'}' {
                let name = self.src[begin..self.pos].to_string();
                self.next_char();
                return Ok(name);
            }
            self.next_char();
        }
        Err(self.parse_error(err_pos, "unterminated '{'"))
    }

    fn read_block(&mut self) -> Result<LatexNode, RSignal> {
        let start = self.cur_pos();
        self.next_char(); // '{'
        let items = self.parse_sequence(Stop::Brace, None)?;
        if self.next_char() != Some('}') {
            return Err(self.parse_error(start, "unexpected end of input"));
        }
        Ok(LatexNode::List {
            tag: "BLOCK",
            items,
            span: Span {
                start,
                end: self.prev_char_pos(),
            },
        })
    }

    fn read_optional_bracket_chars(&mut self, out: &mut Vec<LatexNode>) -> Result<(), RSignal> {
        let start = self.cur_pos();
        self.next_char(); // '['
        let p = start;
        out.push(LatexNode::Leaf {
            tag: "TEXT",
            text: "[".to_string(),
            span: Span { start: p, end: p },
        });
        while let Some(ch) = self.next_char() {
            let cp = self.prev_char_pos();
            out.push(LatexNode::Leaf {
                tag: "TEXT",
                text: ch.to_string(),
                span: Span { start: cp, end: cp },
            });
            if ch == ']' {
                return Ok(());
            }
        }
        Err(self.parse_error(start, "unterminated '['"))
    }

    fn read_definition(&mut self, macro_text: String, span: Span) -> Result<LatexNode, RSignal> {
        let mut items = vec![LatexNode::Leaf {
            tag: "MACRO",
            text: macro_text.clone(),
            span,
        }];
        let start = span.start;
        if macro_text == "\\def" {
            self.skip_ws_and_comments_into(&mut items);
            if self.peek_byte() == Some(b'\\') {
                let (name, nspan) = self.read_macro_token();
                items.push(LatexNode::Leaf {
                    tag: "MACRO",
                    text: name,
                    span: nspan,
                });
            }
            // Optional parameter text up to '{'.
            while let Some(b) = self.peek_byte() {
                if b == b'{' {
                    break;
                }
                if b == b'%' {
                    items.push(self.read_comment());
                } else if b == b'\\' {
                    let (m, mspan) = self.read_macro_token();
                    items.push(LatexNode::Leaf {
                        tag: "MACRO",
                        text: m,
                        span: mspan,
                    });
                } else {
                    let ts = self.cur_pos();
                    let begin = self.pos;
                    while let Some(c) = self.peek_byte() {
                        if matches!(c, b'{' | b'\\' | b'%') {
                            break;
                        }
                        self.next_char();
                    }
                    items.push(LatexNode::Leaf {
                        tag: "TEXT",
                        text: self.src[begin..self.pos].to_string(),
                        span: Span {
                            start: ts,
                            end: self.prev_char_pos(),
                        },
                    });
                }
            }
            if self.peek_byte() == Some(b'{') {
                let prev = self.in_definition;
                self.in_definition = true;
                let block = self.read_block();
                self.in_definition = prev;
                items.push(block?);
            }
        } else if macro_text == "\\let" {
            self.skip_ws_and_comments_into(&mut items);
            if self.peek_byte() == Some(b'\\') {
                let (name, nspan) = self.read_macro_token();
                items.push(LatexNode::Leaf {
                    tag: "MACRO",
                    text: name,
                    span: nspan,
                });
            }
            self.skip_ws_and_comments_into(&mut items);
            if self.peek_byte() == Some(b'=') {
                let p = self.cur_pos();
                self.next_char();
                items.push(LatexNode::Leaf {
                    tag: "TEXT",
                    text: "=".to_string(),
                    span: Span { start: p, end: p },
                });
                self.skip_ws_and_comments_into(&mut items);
            }
            if self.peek_byte() == Some(b'\\') {
                let (rhs, rspan) = self.read_macro_token();
                items.push(LatexNode::Leaf {
                    tag: "MACRO",
                    text: rhs,
                    span: rspan,
                });
            } else if let Some(ch) = self.next_char() {
                let p = self.prev_char_pos();
                items.push(LatexNode::Leaf {
                    tag: "TEXT",
                    text: ch.to_string(),
                    span: Span { start: p, end: p },
                });
            }
        } else {
            // \newcommand, \renewcommand, \providecommand, \newenvironment, \renewenvironment
            let is_env = self.def_envs.contains(&macro_text);
            self.skip_ws_and_comments_into(&mut items);
            if self.peek_byte() == Some(b'*') {
                let p = self.cur_pos();
                self.next_char();
                items.push(LatexNode::Leaf {
                    tag: "TEXT",
                    text: "*".to_string(),
                    span: Span { start: p, end: p },
                });
                self.skip_ws_and_comments_into(&mut items);
            }
            // Name: {..} or \foo
            if self.peek_byte() == Some(b'{') {
                items.push(self.read_block()?);
            } else if self.peek_byte() == Some(b'\\') {
                let (name, nspan) = self.read_macro_token();
                items.push(LatexNode::Leaf {
                    tag: "MACRO",
                    text: name,
                    span: nspan,
                });
            }
            // Up to two optional [...] clauses (nargs, default)
            for _ in 0..2 {
                self.skip_ws_and_comments_into(&mut items);
                if self.peek_byte() == Some(b'[') {
                    self.read_optional_bracket_chars(&mut items)?;
                } else {
                    break;
                }
            }
            // Definition body {..} (and second {..} for environments)
            let body_count = if is_env { 2 } else { 1 };
            for _ in 0..body_count {
                self.skip_ws_and_comments_into(&mut items);
                if self.peek_byte() == Some(b'{') {
                    let prev = self.in_definition;
                    self.in_definition = true;
                    let block = self.read_block();
                    self.in_definition = prev;
                    items.push(block?);
                }
            }
        }
        Ok(LatexNode::List {
            tag: "DEFINITION",
            items,
            span: Span {
                start,
                end: self.prev_char_pos(),
            },
        })
    }

    fn read_environment(&mut self, start: Pos) -> Result<LatexNode, RSignal> {
        // Optional whitespace before '{'
        while matches!(self.peek_byte(), Some(b' ' | b'\t')) {
            self.next_char();
        }
        let env_name = self.read_braced_raw()?;
        if self.verbatim_envs.contains(&env_name) {
            let needle = format!("\\end{{{env_name}}}");
            let vstart = self.cur_pos();
            let begin = self.pos;
            let Some(rel) = self.src[begin..].find(&needle) else {
                return Err(self.parse_error(start, format!("unterminated \\begin{{{env_name}}}")));
            };
            let raw = self.src[begin..begin + rel].to_string();
            for _ in raw.chars() {
                self.next_char();
            }
            let vend = self.prev_char_pos();
            for _ in needle.chars() {
                self.next_char();
            }
            let body = if raw.is_empty() {
                Vec::new()
            } else {
                vec![LatexNode::Leaf {
                    tag: "VERB",
                    text: raw,
                    span: Span {
                        start: vstart,
                        end: vend,
                    },
                }]
            };
            Ok(LatexNode::Environment {
                name: env_name,
                body,
                span: Span {
                    start,
                    end: self.prev_char_pos(),
                },
            })
        } else {
            let body = self.parse_sequence(Stop::Environment, Some(&env_name))?;
            Ok(LatexNode::Environment {
                name: env_name,
                body,
                span: Span {
                    start,
                    end: self.prev_char_pos(),
                },
            })
        }
    }

    fn parse_sequence(
        &mut self,
        stop: Stop,
        expected_env: Option<&str>,
    ) -> Result<Vec<LatexNode>, RSignal> {
        let mut nodes = Vec::new();
        while let Some(b) = self.peek_byte() {
            match b {
                b'{' => nodes.push(self.read_block()?),
                b'}' => {
                    if stop == Stop::Brace {
                        return Ok(nodes);
                    }
                    return Err(self.parse_error(self.cur_pos(), "unexpected '}'"));
                }
                b'$' => {
                    if stop == Stop::DisplayMath
                        && self.pos + 1 < self.bytes.len()
                        && self.bytes[self.pos + 1] == b'$'
                    {
                        return Ok(nodes);
                    }
                    if stop == Stop::Math {
                        return Ok(nodes);
                    }
                    let start = self.cur_pos();
                    let is_display =
                        self.pos + 1 < self.bytes.len() && self.bytes[self.pos + 1] == b'$';
                    self.next_char();
                    if is_display {
                        self.next_char();
                        let items = self.parse_sequence(Stop::DisplayMath, None)?;
                        if self.next_char() != Some('$') || self.next_char() != Some('$') {
                            return Err(self.parse_error(start, "unterminated '$$'"));
                        }
                        nodes.push(LatexNode::List {
                            tag: "DISPLAYMATH",
                            items,
                            span: Span {
                                start,
                                end: self.prev_char_pos(),
                            },
                        });
                    } else {
                        let items = self.parse_sequence(Stop::Math, None)?;
                        if self.next_char() != Some('$') {
                            return Err(self.parse_error(start, "unterminated '$'"));
                        }
                        nodes.push(LatexNode::List {
                            tag: "MATH",
                            items,
                            span: Span {
                                start,
                                end: self.prev_char_pos(),
                            },
                        });
                    }
                }
                b'%' => nodes.push(self.read_comment()),
                b'\\' => {
                    let (macro_text, span) = self.read_macro_token();
                    if !self.in_definition && macro_text == "\\begin" {
                        nodes.push(self.read_environment(span.start)?);
                    } else if !self.in_definition && macro_text == "\\end" {
                        if stop != Stop::Environment {
                            return Err(self.parse_error(span.start, "unexpected END '\\end'"));
                        }
                        while matches!(self.peek_byte(), Some(b' ' | b'\t')) {
                            self.next_char();
                        }
                        let end_name = self.read_braced_raw()?;
                        if Some(end_name.as_str()) != expected_env {
                            return Err(self.parse_error(
                                span.start,
                                format!("unexpected END '\\end{{{end_name}}}'"),
                            ));
                        }
                        return Ok(nodes);
                    } else if macro_text == "\\verb" {
                        nodes.push(self.read_verb_command(macro_text, span.start)?);
                    } else if self.verb_macros.contains(&macro_text) {
                        nodes.push(self.read_verb_keyword(macro_text, span.start)?);
                    } else if self.def_cmds.contains(&macro_text)
                        || self.def_envs.contains(&macro_text)
                    {
                        nodes.push(self.read_definition(macro_text, span)?);
                    } else {
                        nodes.push(LatexNode::Leaf {
                            tag: "MACRO",
                            text: macro_text,
                            span,
                        });
                    }
                }
                _ => {
                    let start = self.cur_pos();
                    let begin = self.pos;
                    while let Some(c) = self.peek_byte() {
                        if matches!(c, b'\\' | b'{' | b'}' | b'$' | b'%') {
                            break;
                        }
                        self.next_char();
                    }
                    nodes.push(LatexNode::Leaf {
                        tag: "TEXT",
                        text: self.src[begin..self.pos].to_string(),
                        span: Span {
                            start,
                            end: self.prev_char_pos(),
                        },
                    });
                }
            }
        }
        if stop == Stop::Environment {
            return Err(self.parse_error(self.cur_pos(), "unexpected end of input"));
        }
        if stop != Stop::Eof {
            return Err(self.parse_error(self.cur_pos(), "unexpected end of input"));
        }
        Ok(nodes)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stop {
    Eof,
    Brace,
    Math,
    DisplayMath,
    Environment,
}

fn alloc_srcref(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    span: Span,
    srcfile: ValueId,
) -> Result<ValueId, RSignal> {
    let vals = vec![
        span.start.line,
        span.start.col,
        span.end.line,
        span.end.col,
        span.start.col,
        span.end.col,
    ];
    let vec_id = heap.alloc(RObject::Integer(vals));
    let with_sf = copy_with_attrib(heap, interner, vec_id, "srcfile", srcfile)?;
    let cls = heap.alloc(RObject::String(vec![interner.intern_string("srcref")]));
    copy_with_attrib(heap, interner, with_sf, "class", cls).map_err(RSignal::from)
}

fn materialize_node(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    node: LatexNode,
    srcfile: ValueId,
) -> Result<ValueId, RSignal> {
    match node {
        LatexNode::Leaf { tag, text, span } => {
            let val = heap.alloc(RObject::String(vec![interner.intern_string(&text)]));
            let tag_val = heap.alloc(RObject::String(vec![interner.intern_string(tag)]));
            let val = copy_with_attrib(heap, interner, val, "latex_tag", tag_val)?;
            let srcref = alloc_srcref(heap, interner, span, srcfile)?;
            copy_with_attrib(heap, interner, val, "srcref", srcref).map_err(RSignal::from)
        }
        LatexNode::List { tag, items, span } => {
            let mut elems = Vec::with_capacity(items.len());
            for item in items {
                elems.push(materialize_node(heap, interner, item, srcfile)?);
            }
            let list = heap.alloc(RObject::List(elems));
            let srcref = alloc_srcref(heap, interner, span, srcfile)?;
            let list = copy_with_attrib(heap, interner, list, "srcref", srcref)?;
            let tag_val = heap.alloc(RObject::String(vec![interner.intern_string(tag)]));
            copy_with_attrib(heap, interner, list, "latex_tag", tag_val).map_err(RSignal::from)
        }
        LatexNode::Environment { name, body, span } => {
            let name_val = heap.alloc(RObject::String(vec![interner.intern_string(&name)]));
            let mut body_elems = Vec::with_capacity(body.len());
            for item in body {
                body_elems.push(materialize_node(heap, interner, item, srcfile)?);
            }
            let body_list = heap.alloc(RObject::List(body_elems));
            let env_list = heap.alloc(RObject::List(vec![name_val, body_list]));
            let srcref = alloc_srcref(heap, interner, span, srcfile)?;
            let env_list = copy_with_attrib(heap, interner, env_list, "srcref", srcref)?;
            let tag_val = heap.alloc(RObject::String(vec![interner.intern_string("ENVIRONMENT")]));
            copy_with_attrib(heap, interner, env_list, "latex_tag", tag_val).map_err(RSignal::from)
        }
    }
}

fn char_vec_set(heap: &Heap, interner: &SymbolInterner, val: ValueId) -> HashSet<String> {
    let mut set = HashSet::new();
    if let Some(RObject::String(items)) = heap.object(val) {
        for &sym in items {
            set.insert(interner.string_text(sym).to_string());
        }
    }
    set
}

/// `.External2(C_parseLatex, text, srcfile, verbose, verbatim, keywords, keywordtype)`
pub(super) fn parse_latex_external(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() < 6 {
        return Err(EvalError::TypeError("parseLatex expects 6 arguments").into());
    }
    let text = match heap.object(values[0]) {
        Some(RObject::String(items)) if !items.is_empty() => {
            interner.string_text(items[0]).to_string()
        }
        _ => return Err(EvalError::TypeError("invalid 'text' argument").into()),
    };
    let srcfile = values[1];
    let verbatim_envs = char_vec_set(heap, interner, values[3]);

    let mut verb_macros = HashSet::new();
    let mut def_cmds = HashSet::new();
    let mut def_envs = HashSet::new();
    if let (Some(RObject::String(kws)), Some(RObject::Integer(types))) =
        (heap.object(values[4]), heap.object(values[5]))
    {
        for (&kw, &ty) in kws.iter().zip(types.iter()) {
            let s = interner.string_text(kw).to_string();
            match ty {
                1 => {
                    verb_macros.insert(s);
                }
                2 => {
                    def_cmds.insert(s);
                }
                3 => {
                    def_envs.insert(s);
                }
                _ => {}
            }
        }
    }

    let mut parser = LatexParser::new(&text, verbatim_envs, verb_macros, def_cmds, def_envs);
    let nodes = parser.parse_sequence(Stop::Eof, None)?;
    let end_pos = parser.cur_pos();

    let elems = if nodes.is_empty() {
        let empty = heap.alloc(RObject::String(vec![interner.intern_string("")]));
        let tag_val = heap.alloc(RObject::String(vec![interner.intern_string("TEXT")]));
        vec![copy_with_attrib(
            heap,
            interner,
            empty,
            "latex_tag",
            tag_val,
        )?]
    } else {
        let mut out = Vec::with_capacity(nodes.len());
        for node in nodes {
            out.push(materialize_node(heap, interner, node, srcfile)?);
        }
        out
    };

    let list = heap.alloc(RObject::List(elems));
    let cls = heap.alloc(RObject::String(vec![interner.intern_string("LaTeX")]));
    let list = copy_with_attrib(heap, interner, list, "class", cls)?;
    let top_span = Span {
        start: Pos { line: 1, col: 1 },
        end: end_pos,
    };
    let srcref = alloc_srcref(heap, interner, top_span, srcfile)?;
    copy_with_attrib(heap, interner, list, "srcref", srcref).map_err(RSignal::from)
}
