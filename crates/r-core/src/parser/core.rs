use super::*;

/// Shared top-level parse result — the expressions, their char spans, and
/// the terminator end position (line, byte, col) when the parse truncated.
type TopLevelParse = (
    Vec<ValueId>,
    Vec<(usize, usize)>,
    Option<(usize, usize, usize)>,
);

impl<'h, 'i> Parser<'h, 'i> {
    /// Kept so callers can request file-parse mode. Newline-`else` follows
    /// the group opener either way.
    pub fn set_strict_newline_else(&mut self, _strict: bool) {}

    pub fn new(input: &str, heap: &'h mut Heap, interner: &'i mut SymbolInterner) -> Self {
        if heap.io.native_encoding == crate::locale::NativeEncoding::Ascii {
            return Self::from_ascii_bytes(input.as_bytes(), false, heap, interner);
        }
        Self::from_lexer(Lexer::new(input), heap, interner)
    }

    pub fn from_ascii_bytes(
        input: &[u8],
        utf8_literals: bool,
        heap: &'h mut Heap,
        interner: &'i mut SymbolInterner,
    ) -> Self {
        Self::from_lexer(Lexer::ascii(input, utf8_literals), heap, interner)
    }

    fn from_lexer(mut lexer: Lexer, heap: &'h mut Heap, interner: &'i mut SymbolInterner) -> Self {
        let mut tokens = Vec::new();
        let mut spans = Vec::new();
        let mut token_literal_warnings = Vec::new();
        let mut have_pipebind = false;
        loop {
            let tok = lexer.next_token();
            let end = lexer.pos;
            let start = lexer.last_token_start;
            let is_eof = tok == Token::Eof;
            if tok == Token::PipeBind {
                have_pipebind = true;
            }
            for message in lexer.take_pending_literal_warnings() {
                token_literal_warnings.push((tokens.len(), message));
            }
            tokens.push(tok);
            spans.push((start, end));
            if is_eof {
                break;
            }
        }
        let mut inside_nest = Vec::with_capacity(tokens.len());
        let mut group_opener: Vec<Option<usize>> = Vec::with_capacity(tokens.len());
        let mut groups: Vec<(usize, bool)> = Vec::new();
        for (idx, tok) in tokens.iter().enumerate() {
            let group = groups.last().copied();
            inside_nest.push(group.is_some_and(|(_, nested)| nested));
            group_opener.push(group.map(|(position, _)| position));
            match tok {
                Token::LParen | Token::LBracket => {
                    groups.push((idx, true));
                }
                Token::LBrace => {
                    groups.push((idx, false));
                }
                Token::LDoubleBracket => {
                    groups.extend([(idx, true); 2]);
                }
                Token::RParen | Token::RBracket | Token::RBrace => {
                    groups.pop();
                }
                _ => {}
            }
        }
        Parser {
            tokens,
            spans,
            directives: std::mem::take(&mut lexer.directives),
            source: lexer.into_chars(),
            pos: 0,
            heap,
            interner,
            placeholder: ValueId::NIL,
            have_pipebind,
            inside_nest,
            group_opener,
            token_literal_warnings,
            srcfile: ValueId::NIL,
            is_file_input: false,
            diagnostic_filename: None,
            pos_line: Vec::new(),
            pos_byte: Vec::new(),
            pos_col: Vec::new(),
            stack_base: 0,
            context_depth: 0,
        }
    }

    /// GNU R `gram.y`'s `#define CONTEXTSTACK_SIZE 50` guard (PR#18458):
    /// `{`, `(`, `[`, and `if` push one context slot and `[[` pushes two.
    pub(crate) fn push_context(&mut self, slots: usize, index: usize) -> Result<(), ParseError> {
        if self.context_depth + slots >= 50 {
            return Err(self.token_condition(
                index,
                "contextstackOverflow",
                ValueId::NIL,
                ParseValue::Null,
                "contextstack overflow",
            ));
        }
        self.context_depth += slots;
        Ok(())
    }

    pub(crate) fn pop_context(&mut self, slots: usize) {
        self.context_depth = self.context_depth.saturating_sub(slots);
    }

    /// The measured native-stack guard exactly as the evaluator's
    /// CStackThreshold arrangement: recursive descent for nested input —
    /// parenthesized expressions, brace blocks, call chains — consumes
    /// host stack per level, so deep input must unwind as a parse error
    /// before the thread's guard page rather than crashing the embedder.
    /// GNU's exact node-stack text rides the error exactly as evaluation
    /// arranges; GNU's own parser ceilings are platform-dependent the
    /// same way. Parses inside evaluation measure against the evaluation
    /// baseline so the total consumption is what the budget bounds.
    pub(crate) fn parse_stack_guard(&mut self) -> Result<(), ParseError> {
        if cfg!(miri) {
            if crate::eval::EVAL_STACK_RESERVE > crate::eval::effective_stack_budget(self.heap) {
                return Err(ParseError::plain("node stack overflow".to_string()));
            }
            return Ok(());
        }
        let watermark = crate::eval::stack_watermark();
        let base = if self.heap.limits.eval_depth > 0 {
            self.heap.limits.eval_stack_base
        } else {
            if self.stack_base == 0 {
                self.stack_base = watermark;
                // The parse's outermost checkpoint is this thread's
                // baseline exactly as the eval entry arranges — measure
                // the thread's real remainder here so small embedder
                // threads bound deep input before their guard pages.
                crate::eval::measure_thread_stack_into(self.heap);
            }
            self.stack_base
        };
        let usage = base.abs_diff(watermark);
        if usage + crate::eval::EVAL_STACK_RESERVE > crate::eval::effective_stack_budget(self.heap)
        {
            return Err(ParseError::plain("node stack overflow".to_string()));
        }
        Ok(())
    }

    pub fn set_srcfile(&mut self, env: ValueId) {
        self.srcfile = env;
        // One O(n) pass mapping char indices to positions — lines and
        // columns 1-based, bytes counting UTF-8 units within the line.
        if !self.pos_line.is_empty() {
            return;
        }
        let mut line = 1usize;
        let mut bytecol = 1usize;
        let mut col0 = 0usize;
        for &ch in &self.source {
            self.pos_line.push(line);
            self.pos_byte.push(bytecol);
            self.pos_col.push(col0 + 1);
            match ch {
                '\n' | '\r' => {
                    line += 1;
                    bytecol = 1;
                    col0 = 0;
                }
                '\t' => {
                    bytecol += 1;
                    col0 = col0 - col0 % 8 + 8;
                }
                _ => {
                    bytecol +=
                        if self.heap.io.native_encoding == crate::locale::NativeEncoding::Ascii {
                            1
                        } else {
                            ch.len_utf8()
                        };
                    col0 += 1;
                }
            }
        }
        self.pos_line.push(line);
        self.pos_byte.push(bytecol);
        self.pos_col.push(col0 + 1);
    }

    /// File input counts lines as readLines arranges for the whole-input
    /// reference — no extra line from a final terminator.
    pub fn set_file_input(&mut self, is_file: bool) {
        self.is_file_input = is_file;
    }

    /// Whether position metadata is active for this parse.
    pub fn srcrefs_active(&self) -> bool {
        self.srcfile != ValueId::NIL
    }

    /// The eight-integer srcref for a half-open char span exactly as
    /// gram.c's layout arranges — lines 1-based, bytes inclusive UTF-8
    /// units within the line, columns display positions with tab stops,
    /// the physical line pair retained in fields seven and eight.
    pub fn srcref_for_span(&mut self, start: usize, end: usize) -> Result<ValueId, ParseError> {
        let last = end.max(start + 1) - 1;
        let idx = |i: usize, table: &[usize]| table.get(i).copied().unwrap_or(1);
        let sl = idx(start, &self.pos_line);
        let sb = idx(start, &self.pos_byte);
        let el = idx(last, &self.pos_line);
        let width = self.source.get(last).map(|ch| ch.len_utf8()).unwrap_or(1);
        let eb = idx(last, &self.pos_byte) + width - 1;
        let sc = idx(start, &self.pos_col);
        let ec = idx(last, &self.pos_col);
        self.srcref_from_ints(sl, sb, el, eb, sc, ec)
    }

    /// Assemble a classed srcref integer vector from resolved positions.
    pub fn srcref_from_ints(
        &mut self,
        sl: usize,
        sb: usize,
        el: usize,
        eb: usize,
        sc: usize,
        ec: usize,
    ) -> Result<ValueId, ParseError> {
        let srcfile = self.srcfile_for_line(el)?;
        let ints = vec![
            self.directive_location(sl, "").0 as i32,
            sb as i32,
            self.directive_location(el, "").0 as i32,
            eb as i32,
            sc as i32,
            ec as i32,
            sl as i32,
            el as i32,
        ];
        let id = self.heap.alloc(RObject::Integer(ints));
        let id = crate::prim::copy_with_attrib(self.heap, self.interner, id, "srcfile", srcfile)
            .map_err(|_| ParseError::plain("srcref attribute".to_string()))?;
        let class = self
            .heap
            .alloc(RObject::String(vec![self.interner.intern_string("srcref")]));
        let id = crate::prim::copy_with_attrib(self.heap, self.interner, id, "class", class)
            .map_err(|_| ParseError::plain("srcref class".to_string()))?;
        Ok(id)
    }

    /// Parse top-level expressions with position metadata, producing the
    /// expression vector carrying srcref/srcfile/wholeSrcref attributes
    /// exactly as R_parse arranges — capped at the first `max_exprs`
    /// when provided so invalid trailing code never parses.
    pub fn parse_with_srcrefs(&mut self, max_exprs: Option<usize>) -> Result<ValueId, ParseError> {
        let (exprs, spans, truncated_end) = self.parse_top_level_impl(max_exprs, true)?;

        let mut refs = Vec::with_capacity(exprs.len());
        if self.srcrefs_active() {
            for &(s, e) in &spans {
                refs.push(self.srcref_for_span(s, e)?);
            }
        }
        // wholeSrcref ends at the consumed terminator when truncated, at
        // the phantom line past the input otherwise — readLines counting
        // for files, newline count plus two for text.
        let end_pos = if let Some(end) = truncated_end {
            end
        } else {
            let newlines = self.source.iter().filter(|&&ch| ch == '\n').count();
            let end_line = if self.is_file_input {
                let lines = if self.source.last() == Some(&'\n') {
                    newlines.max(1)
                } else {
                    newlines + 1
                };
                lines + 1
            } else {
                newlines + 2
            };
            (end_line, 0, 0)
        };
        let expr_id = self.heap.alloc(RObject::Expression(exprs));
        if !self.srcrefs_active() {
            return Ok(expr_id);
        }
        let whole = self.srcref_from_ints(1, 0, end_pos.0, end_pos.1, 0, end_pos.2)?;
        let srcfile = self.srcfile_for_line(end_pos.0)?;
        let refs_id = self.heap.alloc(RObject::List(refs));
        let mut id =
            crate::prim::copy_with_attrib(self.heap, self.interner, expr_id, "srcref", refs_id)
                .map_err(|_| ParseError::plain("srcref attribute".to_string()))?;
        id = crate::prim::copy_with_attrib(self.heap, self.interner, id, "srcfile", srcfile)
            .map_err(|_| ParseError::plain("srcfile attribute".to_string()))?;
        id = crate::prim::copy_with_attrib(self.heap, self.interner, id, "wholeSrcref", whole)
            .map_err(|_| ParseError::plain("wholeSrcref attribute".to_string()))?;
        Ok(id)
    }

    /// The shared placeholder node for `_`, allocated on first use.
    pub fn placeholder_node(&mut self) -> Result<ValueId, ParseError> {
        if self.placeholder == ValueId::NIL {
            self.placeholder = self.scalar_string("_")?;
        }
        Ok(self.placeholder)
    }

    /// Install the interned symbol object exactly as GNU's symbol table
    /// does: one live node per interned name, with NIL value/internal
    /// edges for parser-produced source symbols.
    pub fn install_symbol(&mut self, name: &str) -> ValueId {
        let sym = self.interner.intern_symbol(name);
        self.heap
            .install_symbol_object(sym, ValueId::NIL, ValueId::NIL)
    }

    pub fn allocation_error(&self) -> ParseError {
        self.token_position_error(
            self.pos.saturating_sub(1),
            "parser allocation failed: arena resource limit exceeded",
        )
    }

    /// A pairlist cell — the argument-chain node exactly as the importer's
    /// LISTSXP conversion pins it.
    pub fn cons(&mut self, car: ValueId, cdr: ValueId) -> Result<ValueId, ParseError> {
        Ok(self.heap.alloc(RObject::Pairlist {
            car,
            cdr,
            tag: ValueId::NIL,
        }))
    }

    /// A one-argument call: Language head whose cdr is the pairlist chain,
    /// exactly the importer's LANGSXP shape.
    pub fn lang2(&mut self, car: ValueId, arg: ValueId) -> Result<ValueId, ParseError> {
        let arg_cell = self.cons(arg, ValueId::NIL)?;
        Ok(self.heap.alloc(RObject::Language {
            car,
            cdr: arg_cell,
            tag: ValueId::NIL,
        }))
    }

    pub fn lang3(
        &mut self,
        car: ValueId,
        arg1: ValueId,
        arg2: ValueId,
    ) -> Result<ValueId, ParseError> {
        let arg2_cell = self.cons(arg2, ValueId::NIL)?;
        let arg1_cell = self.cons(arg1, arg2_cell)?;
        Ok(self.heap.alloc(RObject::Language {
            car,
            cdr: arg1_cell,
            tag: ValueId::NIL,
        }))
    }

    /// Patch a pairlist cell's tag in place — the heap-native form of
    /// the legacy parser's SETTAG, used when formal arguments and named
    /// call arguments gain their names after construction.
    pub fn set_tag(&mut self, cell: ValueId, tag: ValueId) {
        if let Some(slot @ RObject::Pairlist { .. }) = self.heap.object_mut(cell)
            && let RObject::Pairlist { tag: slot_tag, .. } = slot
        {
            *slot_tag = tag;
        }
    }

    /// Patch a cell's car in place — used by pipe rewriting exactly as the
    /// legacy parser's SETCAR.
    pub fn set_car(&mut self, cell: ValueId, new_car: ValueId) {
        match self.heap.object_mut(cell) {
            Some(RObject::Pairlist { car, .. }) | Some(RObject::Language { car, .. }) => {
                *car = new_car
            }
            _ => {}
        }
    }

    /// Tree accessors mirroring the legacy CAR/CDR/TAG — NIL when the
    /// node is not a chain cell, exactly as the C macros never fire on
    /// non-cells in the parser's controlled usage.
    pub fn car(&self, value: ValueId) -> ValueId {
        match self.heap.object(value) {
            Some(RObject::Pairlist { car, .. }) | Some(RObject::Language { car, .. }) => *car,
            _ => ValueId::NIL,
        }
    }

    pub fn cdr(&self, value: ValueId) -> ValueId {
        match self.heap.object(value) {
            Some(RObject::Pairlist { cdr, .. }) | Some(RObject::Language { cdr, .. }) => *cdr,
            _ => ValueId::NIL,
        }
    }

    pub fn tag(&self, value: ValueId) -> ValueId {
        match self.heap.object(value) {
            Some(RObject::Pairlist { tag, .. }) | Some(RObject::Language { tag, .. }) => *tag,
            _ => ValueId::NIL,
        }
    }

    pub fn cadr(&self, value: ValueId) -> ValueId {
        self.car(self.cdr(value))
    }

    pub fn caddr(&self, value: ValueId) -> ValueId {
        self.car(self.cdr(self.cdr(value)))
    }

    /// Whether the node is a language call — the LANGSXP type test.
    pub fn is_language(&self, value: ValueId) -> bool {
        matches!(self.heap.object(value), Some(RObject::Language { .. }))
    }

    /// Whether the node is a symbol — and if so whether its interned name
    /// matches. The new world allocates per-node symbols, so the parser's
    /// identity comparisons against fresh operator symbols become name
    /// comparisons exactly as gram.y's interned-string equality intended.
    pub fn sym_is(&self, value: ValueId, name: &str) -> bool {
        match self.heap.object(value) {
            Some(RObject::Symbol { name: sym, .. }) => self.interner.symbol_name(*sym) == name,
            _ => false,
        }
    }

    pub fn is_symbol(&self, value: ValueId) -> bool {
        matches!(self.heap.object(value), Some(RObject::Symbol { .. }))
    }

    /// The print name of a symbol node, when it is one.
    pub fn symbol_name_string(&self, value: ValueId) -> String {
        match self.heap.object(value) {
            Some(RObject::Symbol { name, .. }) => self.interner.symbol_name(*name).to_string(),
            _ => String::new(),
        }
    }

    /// The language-head variant of cons for chains built manually —
    /// blocks assemble their call with the head cell typed Language.
    pub fn lang_cons(&mut self, car: ValueId, cdr: ValueId) -> Result<ValueId, ParseError> {
        Ok(self.heap.alloc(RObject::Language {
            car,
            cdr,
            tag: ValueId::NIL,
        }))
    }

    pub fn scalar_real(&mut self, value: f64) -> Result<ValueId, ParseError> {
        Ok(self.heap.alloc(RObject::Real(vec![value])))
    }

    pub fn scalar_complex(&mut self, imaginary: f64) -> Result<ValueId, ParseError> {
        Ok(self
            .heap
            .alloc(RObject::Complex(vec![crate::object::RComplex {
                r: 0.0,
                i: imaginary,
            }])))
    }

    pub fn scalar_complex_parts(
        &mut self,
        real: f64,
        imaginary: f64,
    ) -> Result<ValueId, ParseError> {
        Ok(self
            .heap
            .alloc(RObject::Complex(vec![crate::object::RComplex {
                r: real,
                i: imaginary,
            }])))
    }

    pub fn scalar_integer(&mut self, value: i32) -> Result<ValueId, ParseError> {
        Ok(self.heap.alloc(RObject::Integer(vec![value])))
    }

    pub fn scalar_logical(&mut self, value: i32) -> Result<ValueId, ParseError> {
        Ok(self.heap.alloc(RObject::Logical(vec![value])))
    }

    pub fn scalar_string(&mut self, value: &str) -> Result<ValueId, ParseError> {
        let interned = if self.heap.io.native_encoding == crate::locale::NativeEncoding::Ascii
            && !value.is_ascii()
        {
            self.interner
                .intern_bytes_marked(value.as_bytes(), crate::intern::EncMark::Unknown)
        } else {
            self.interner.intern_string(value)
        };
        Ok(self.heap.alloc(RObject::String(vec![interned])))
    }

    pub fn scalar_utf8_string(&mut self, value: &str) -> Result<ValueId, ParseError> {
        let interned = if value.is_ascii() {
            self.interner.intern_string(value)
        } else {
            self.interner
                .intern_string_marked(value, crate::intern::EncMark::Utf8)
        };
        Ok(self.heap.alloc(RObject::String(vec![interned])))
    }

    /// Byte literals that are not valid UTF-8: the legacy parser carries
    /// them as raw-byte CHARSXP strings. The new world interner is
    /// str-native; lossy conversion matches the sweep's coverage since no
    /// golden exercises non-UTF-8 literals through the native parser yet.
    pub fn scalar_bytes(&mut self, bytes: &[u8]) -> Result<ValueId, ParseError> {
        // Byte-exact interning exactly as GNU's CHARSXP behavior — invalid
        // UTF-8 retains the raw sequence rather than lossy replacement.
        let interned = self.interner.intern_bytes(bytes);
        Ok(self.heap.alloc(RObject::String(vec![interned])))
    }

    /// NA_character_ — the NUL-prefixed sentinel encoding the importer
    /// chose for collision-free round-trips.
    pub fn scalar_na_string(&mut self) -> Result<ValueId, ParseError> {
        let interned = self.interner.intern_string("\u{0}NA");
        Ok(self.heap.alloc(RObject::String(vec![interned])))
    }

    pub fn peek(&self) -> &Token {
        self.tokens.get(self.pos).unwrap_or(&Token::Eof)
    }

    pub fn advance(&mut self) -> Token {
        let tok = self.tokens.get(self.pos).cloned().unwrap_or(Token::Eof);
        self.pos += 1;
        tok
    }

    pub fn expect(&mut self, expected: &Token) -> Result<(), ParseError> {
        let tok = self.advance();
        if &tok == expected {
            Ok(())
        } else {
            Err(self.unexpected_at(self.pos - 1))
        }
    }

    /// Select source.c's parseError layout for explicit parse() calls.
    /// The interactive reader retains its compact, unnumbered diagnostics.
    pub fn set_diagnostic_filename(&mut self, filename: String) {
        self.diagnostic_filename = Some(filename);
    }

    fn numbered_error(&self, filename: &str, index: usize, head: &str) -> ParseError {
        let (start, end) = self
            .spans
            .get(index)
            .copied()
            .unwrap_or((self.source.len(), self.source.len()));
        let eof = matches!(self.tokens.get(index), None | Some(Token::Eof));
        let (physical, _) = self.line_col(start);
        let (line, filename) = self.directive_location(physical, filename);
        let col = if eof {
            0
        } else {
            let prefix = &self.source[..start];
            let begin = prefix.iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
            prefix[begin..].iter().fold(
                0usize,
                |n, c| if *c == '\t' { n + 8 - n % 8 } else { n + 1 },
            ) + 1
        };
        let mut message = String::new();
        if !filename.is_empty() {
            message.extend(filename.chars().take(125));
            message.push(':');
        }
        // The text connection supplies a newline after each input element.
        let error_line = line + usize::from(eof);
        message.push_str(&format!("{error_line}:{col}: {head}"));
        let window = &self.source[end.saturating_sub(PARSE_CONTEXT_WINDOW)..end];
        let mut lines = window.rsplit(|c| *c == '\n');
        let current = lines.next().unwrap_or_default();
        // A directive resets GNU's diagnostic context. Earlier input
        // must not appear under the newly selected logical filename.
        let context_physical = physical
            + self.source[start..end]
                .iter()
                .filter(|&&ch| ch == '\n')
                .count();
        let context_line = self.directive_location(context_physical, filename).0;
        let previous = lines
            .next()
            .filter(|_| !self.starts_directive_range(context_physical));
        let expand = |text: &[char]| {
            let mut out = String::new();
            for ch in text {
                if out.len() >= 192 {
                    break;
                }
                if *ch == '\t' {
                    out.extend(std::iter::repeat_n(' ', 8 - out.len() % 8));
                } else {
                    out.push(*ch);
                }
            }
            out
        };
        if let Some(prev) = previous {
            message.push_str(&format!(
                "\n{}: {}",
                context_line.saturating_sub(1),
                expand(prev)
            ));
        }
        message.push_str(&format!("\n{context_line}: {}\n", expand(current)));
        // GNU uses the width of "n: " for one context line and "n:" for two.
        let indent = line.to_string().len() + 1 + usize::from(previous.is_none()) + col;
        message.extend(std::iter::repeat_n(' ', indent.min(1024)));
        message.push('^');
        ParseError::plain(message)
    }

    pub(super) fn check_separator(&self, block: bool) -> Result<(), ParseError> {
        if self.diagnostic_filename.is_some()
            && !matches!(self.peek(), Token::Eof | Token::Newline | Token::Semicolon)
            && !(block && self.peek() == &Token::RBrace)
        {
            return Err(self.unexpected_at(self.pos));
        }
        Ok(())
    }

    /// Build the upstream-shaped parse error for the token at `index`:
    /// `unexpected ')' in "<source context>"`, with no context when the
    /// input ran out.
    pub fn unexpected_at(&self, index: usize) -> ParseError {
        let tok = self.tokens.get(index).cloned().unwrap_or(Token::Eof);
        if let Token::LexError(error) = &tok {
            // GNU raiseLexError uses the scanner cursor after the last
            // consumed character. Counting display columns also handles tabs.
            let end = self.spans[index].1;
            let (physical, mut column) = self.line_col(end);
            let (mut line, filename) = self.condition_location(physical);
            if error.subclass == "invalidRawLiteral"
                && end == self.source.len()
                && !self.is_file_input
                && self.source[self.spans[index].0 + 2..end]
                    .iter()
                    .all(|&ch| ch == '-')
            {
                // Text connections supply a newline even for a bare r".
                line = line.saturating_add(1);
                column = 0;
            }
            return ParseError(
                format!("{} ({filename}:{line}:{column})", error.message),
                Some(ParseCondition {
                    filename: filename.to_owned(),
                    subclass: error.subclass,
                    call: ValueId::NIL,
                    value: error.value,
                    line,
                    column,
                }),
            );
        }
        if tok == Token::EmptyName {
            return ParseError::plain("attempt to use zero-length variable name".to_string());
        }
        let head = if tok == Token::Invalid
            && self.heap.io.native_encoding == crate::locale::NativeEncoding::Ascii
            && self
                .spans
                .get(index)
                .and_then(|&(start, _)| self.source.get(start))
                .is_some_and(|c| !c.is_ascii())
        {
            "unexpected invalid token".to_string()
        } else {
            format!("unexpected {}", token_display(&tok))
        };
        if let Some(filename) = &self.diagnostic_filename {
            return self.numbered_error(filename, index, &head);
        }
        if matches!(tok, Token::Eof) {
            return ParseError::plain(head);
        }
        let (start, end_span) = self
            .spans
            .get(index)
            .copied()
            .unwrap_or((0, self.source.len()));
        let end = end_span;
        let loc = if matches!(tok, Token::Invalid) {
            let (ln, col) = self.line_col(start);
            format!(" (<input>:{ln}:{})", col + 1)
        } else {
            String::new()
        };
        let start_w = end.saturating_sub(PARSE_CONTEXT_WINDOW);
        let window: String = self.source[start_w..end].iter().collect();
        let mut lines: Vec<&str> = window.split('\n').collect();
        if matches!(lines.last(), Some(&"")) {
            lines.pop();
        }
        match lines.as_slice() {
            [] | [""] => ParseError::plain(format!("{head}{loc}")),
            [line] => ParseError::plain(format!("{head} in \"{line}\"{loc}")),
            lines => ParseError::plain(format!(
                "{head} in:\n\"{}\n{}\"{loc}",
                lines[lines.len() - 2],
                lines[lines.len() - 1]
            )),
        }
    }

    /// 1-based line and 0-based column of a char offset in the source.
    pub fn line_col(&self, offset: usize) -> (usize, usize) {
        let offset = offset.min(self.source.len());
        let mut line = 1usize;
        let mut col = 0usize;
        let mut i = 0;
        while i < offset {
            match self.source[i] {
                '\r' => {
                    line += 1;
                    col = 0;
                    i += 1;
                    if i < offset && self.source.get(i) == Some(&'\n') {
                        i += 1;
                    }
                }
                '\n' => {
                    line += 1;
                    col = 0;
                    i += 1;
                }
                '\t' => {
                    col += 8 - col % 8;
                    i += 1;
                }
                _ => {
                    col += 1;
                    i += 1;
                }
            }
        }
        (line, col)
    }

    // raiseParseError and raiseLexError take the filename from the
    // srcfile environment only. #line still remaps physical line numbers
    // when source metadata is disabled.
    fn condition_location(&self, physical: usize) -> (usize, &str) {
        let fallback = self.diagnostic_filename.as_deref().unwrap_or("<input>");
        let (line, filename) = self.directive_location(physical, fallback);
        (
            line,
            if self.srcfile == ValueId::NIL {
                "<input>"
            } else {
                filename
            },
        )
    }

    pub(super) fn token_condition(
        &self,
        index: usize,
        subclass: &'static str,
        call: ValueId,
        value: ParseValue,
        message: &str,
    ) -> ParseError {
        let start = self
            .spans
            .get(index)
            .map_or(self.source.len(), |span| span.0);
        let (physical, col) = self.line_col(start);
        let (line, filename) = self.condition_location(physical);
        let column = match self.tokens.get(index) {
            Some(Token::Newline | Token::Eof) | None => 0,
            _ => col + 1,
        };
        ParseError(
            format!("{message} ({filename}:{line}:{column})"),
            Some(ParseCondition {
                subclass,
                filename: filename.to_owned(),
                value,
                call,
                line,
                column,
            }),
        )
    }

    pub fn token_position_error(&self, index: usize, msg: &str) -> ParseError {
        let (start, _) = self
            .spans
            .get(index)
            .copied()
            .unwrap_or((self.source.len(), self.source.len()));
        let (line, col) = self.line_col(start);
        ParseError::plain(format!("{msg} (<input>:{line}:{})", col + 1))
    }

    /// Skip newlines (but not semicolons).
    pub fn skip_newlines(&mut self) {
        while self.peek() == &Token::Newline {
            self.advance();
        }
    }

    /// Skip semicolons and newlines.
    pub fn skip_terminators(&mut self) {
        while self.peek() == &Token::Semicolon || self.peek() == &Token::Newline {
            self.advance();
        }
    }

    pub fn take_token_warnings(&mut self, start: usize, end: usize) -> Vec<String> {
        let mut out = Vec::new();
        self.token_literal_warnings.retain(|(index, message)| {
            if *index >= start && *index < end {
                out.push(message.clone());
                false
            } else {
                true
            }
        });
        out
    }

    pub fn input_len(&self) -> usize {
        self.spans.last().map(|&(_, b)| b).unwrap_or(0)
    }

    /// Does the tree carry the parser-owned placeholder node anywhere —
    /// identity-compared exactly as upstream's distinguished string.
    pub fn expr_contains_placeholder(&self, expr: ValueId) -> bool {
        if self.placeholder == ValueId::NIL {
            return false;
        }
        let mut stack = vec![expr];
        let mut visited = std::collections::HashSet::new();
        while let Some(node) = stack.pop() {
            if !visited.insert(node) {
                continue;
            }
            if node == self.placeholder {
                return true;
            }
            match self.heap.object(node) {
                Some(RObject::Language { car, cdr, tag })
                | Some(RObject::Pairlist { car, cdr, tag }) => {
                    if *car != ValueId::NIL {
                        stack.push(*car);
                    }
                    if *cdr != ValueId::NIL {
                        stack.push(*cdr);
                    }
                    if *tag != ValueId::NIL {
                        stack.push(*tag);
                    }
                }
                _ => {}
            }
        }
        false
    }

    /// One shared top-level loop — the limit breaking after the first
    /// statement terminator past the cap exactly as R_ParseContext
    /// arranges, spans collected only when position metadata needs them.
    /// Returns the expressions, their char spans, and the terminator end
    /// position (line, byte, col) when the parse truncated.
    fn parse_top_level_impl(
        &mut self,
        max_exprs: Option<usize>,
        want_spans: bool,
    ) -> Result<TopLevelParse, ParseError> {
        let mut exprs = Vec::new();
        let mut spans = Vec::new();
        let mut truncated_end = None;
        loop {
            self.skip_terminators();
            if self.peek() == &Token::Eof {
                break;
            }
            let start = self.pos;
            let start_char = self.spans.get(self.pos).map(|&(a, _)| a).unwrap_or(0);
            let expr = self.parse_expr()?;
            self.check_separator(false)?;
            if self.expr_contains_placeholder(expr) {
                return Err(self.token_condition(
                    self.pos,
                    "invalidPlaceholder",
                    expr,
                    ParseValue::Null,
                    "invalid use of pipe placeholder",
                ));
            }
            if self.have_pipebind && self.expr_contains_pipebind(expr) {
                return Err(self.token_condition(
                    self.pos,
                    "invalidPipeBind",
                    expr,
                    ParseValue::Null,
                    "invalid use of pipe bind symbol",
                ));
            }
            let end_char = if self.pos > 0 {
                self.spans
                    .get(self.pos - 1)
                    .map(|&(_, b)| b)
                    .unwrap_or(start_char)
            } else {
                start_char
            };
            exprs.push(expr);
            if want_spans {
                spans.push((start_char, end_char));
            }
            // GNU defers literal warnings to end-of-task exactly as runtime
            // warnings — the heap's pending channel flushing them after the
            // first visible result prints.
            for message in self.take_token_warnings(start, self.pos) {
                self.heap
                    .conditions
                    .parse_warning_schedule
                    .push((exprs.len() - 1, message));
            }
            if let Some(cap) = max_exprs
                && exprs.len() >= cap
            {
                // The limit break consumes exactly one terminator — a
                // semicolon ending at its own position, a newline at the
                // phantom start of the following line.
                match self.peek() {
                    Token::Semicolon | Token::Newline => {
                        let tok_idx = self.pos;
                        self.pos += 1;
                        if self.srcrefs_active()
                            && let Some(&(ts, _te)) = self.spans.get(tok_idx)
                        {
                            let is_newline = self.source.get(ts) == Some(&'\n');
                            if is_newline {
                                let line = self.pos_line.get(ts).copied().unwrap_or(1) + 1;
                                truncated_end = Some((line, 0, 0));
                            } else {
                                truncated_end = Some((
                                    self.pos_line.get(ts).copied().unwrap_or(1),
                                    self.pos_byte.get(ts).copied().unwrap_or(1),
                                    self.pos_col.get(ts).copied().unwrap_or(1),
                                ));
                            }
                        }
                    }
                    _ => {}
                }
                break;
            }
            self.skip_terminators();
        }

        Ok((exprs, spans, truncated_end))
    }

    pub fn parse_top_level_expressions(&mut self) -> Result<Vec<ValueId>, ParseError> {
        let (exprs, _, _) = self.parse_top_level_impl(None, false)?;
        Ok(exprs)
    }

    pub fn parse_program(&mut self) -> Result<ValueId, ParseError> {
        let exprs = self.parse_top_level_expressions()?;
        if exprs.is_empty() {
            return Ok(ValueId::NIL);
        }
        if exprs.len() == 1 {
            return Ok(exprs.into_iter().next().expect("one parsed expression"));
        }

        let brace_sym = self.install_symbol("{");
        let mut list = ValueId::NIL;
        for expression in exprs.iter().rev() {
            list = self.cons(*expression, list)?;
        }
        self.lang_cons(brace_sym, list)
    }
}
