use super::*;

impl<'h, 'i> Parser<'h, 'i> {
    // -----------------------------------------------------------------------
    // Blocks
    // -----------------------------------------------------------------------

    /// { expr; expr; ... }
    pub fn parse_block(&mut self) -> Result<ValueId, ParseError> {
        let lbrace_span = self.spans.get(self.pos).copied().unwrap_or((0, 0));
        self.push_context(1, self.pos)?;
        self.advance(); // consume '{'
        self.skip_terminators();

        let mut exprs = Vec::new();
        let mut stmt_spans = Vec::new();
        while self.peek() != &Token::RBrace && self.peek() != &Token::Eof {
            let stmt_start = self
                .spans
                .get(self.pos)
                .map(|&(a, _)| a)
                .unwrap_or(lbrace_span.0);
            let expr = self.parse_expr()?;
            self.check_separator(true)?;
            let stmt_end = if self.pos > 0 {
                self.spans
                    .get(self.pos - 1)
                    .map(|&(_, b)| b)
                    .unwrap_or(stmt_start)
            } else {
                stmt_start
            };
            exprs.push(expr);
            stmt_spans.push((stmt_start, stmt_end));
            self.skip_terminators();
        }
        let rbrace_span = self.spans.get(self.pos).copied().unwrap_or((0, 0));
        self.expect(&Token::RBrace)?;
        self.pop_context(1);

        let call = if exprs.is_empty() {
            {
                // GNU parses the empty block as the bare one-element call —
                // no NIL argument cell, as.list answering length 1 exactly.
                let brace_sym = self.install_symbol("{");
                self.lang_cons(brace_sym, ValueId::NIL)?
            }
        } else if exprs.len() == 1 {
            {
                let brace_sym = self.install_symbol("{");
                self.lang2(brace_sym, exprs.pop().unwrap_or(ValueId::NIL))?
            }
        } else {
            {
                let brace_sym = self.install_symbol("{");
                let nil = ValueId::NIL;
                let mut list = self.cons(exprs.pop().unwrap_or(nil), nil)?;
                while let Some(e) = exprs.pop() {
                    list = self.cons(e, list)?;
                }
                self.lang_cons(brace_sym, list)?
            }
        };

        // Position metadata rides brace calls exactly as gram.c arranges —
        // the opening brace's own reference heading the per-statement
        // list, the whole reference ending at the closing brace.
        let call = if self.srcrefs_active() {
            let mut out = call;
            let mut refs = Vec::with_capacity(stmt_spans.len() + 1);
            let rl = self.pos_line.get(rbrace_span.0).copied().unwrap_or(1);
            let srcfile = self.srcfile_for_line(rl)?;
            // gram.y constructs the opening-brace reference at the
            // closing reduction, in the file active at that point.
            let mut opening = self.srcref_for_span(lbrace_span.0, lbrace_span.1)?;
            if !self.directives.is_empty() {
                opening = crate::prim::copy_with_attrib(
                    self.heap,
                    self.interner,
                    opening,
                    "srcfile",
                    srcfile,
                )
                .map_err(|_| self.allocation_error())?;
            }
            refs.push(opening);
            for &(s, e) in &stmt_spans {
                refs.push(self.srcref_for_span(s, e)?);
            }
            let rb = self.pos_byte.get(rbrace_span.0).copied().unwrap_or(1);
            let rc = self.pos_col.get(rbrace_span.0).copied().unwrap_or(1);
            let whole = self.srcref_from_ints(1, 0, rl, rb, 0, rc)?;
            let refs_id = self.heap.alloc(RObject::List(refs));
            out = crate::prim::copy_with_attrib(self.heap, self.interner, out, "srcref", refs_id)
                .map_err(|_| ParseError::plain("srcref attribute".to_string()))?;
            out = crate::prim::copy_with_attrib(self.heap, self.interner, out, "srcfile", srcfile)
                .map_err(|_| ParseError::plain("srcfile attribute".to_string()))?;
            crate::prim::copy_with_attrib(self.heap, self.interner, out, "wholeSrcref", whole)
                .map_err(|_| ParseError::plain("wholeSrcref attribute".to_string()))?
        } else {
            call
        };

        Ok(call)
    }

    // -----------------------------------------------------------------------
    // Atoms
    // -----------------------------------------------------------------------

    pub fn parse_atom(&mut self) -> Result<ValueId, ParseError> {
        // An operand position never terminates on a newline (gram.l's
        // EatLines): `1 +\n2` continues on the next line and `1 +\n` runs
        // out of input, exactly like upstream.
        self.skip_newlines();
        match self.peek().clone() {
            Token::Number(n) => {
                self.advance();
                self.scalar_real(n)
            }
            Token::Complex(n) => {
                self.advance();
                self.scalar_complex(n)
            }
            Token::Int(n) => {
                self.advance();
                self.scalar_integer(n)
            }
            Token::Str(s) => {
                self.advance();
                self.scalar_string(&s)
            }
            Token::StrUtf8(s) => {
                self.advance();
                self.scalar_utf8_string(&s)
            }
            Token::StrBytes(bytes) => {
                self.advance();
                self.scalar_bytes(&bytes)
            }
            Token::DotDotDot => {
                self.advance();
                {
                    let sym = self.install_symbol("...");
                    Ok(sym)
                }
            }
            Token::Placeholder => {
                self.advance();
                self.placeholder_node()
            }
            Token::Ident(ref name) => {
                let name = name.clone();
                self.advance();
                if self.source.get(self.spans[self.pos - 1].0) == Some(&'`') {
                    return Ok(self.install_symbol(&name));
                }
                match name.as_str() {
                    "TRUE" => self.scalar_logical(1),
                    "FALSE" => self.scalar_logical(0),

                    "NULL" => Ok(ValueId::NIL),
                    "NA" => self.scalar_logical(crate::object::NA_INTEGER),
                    "Inf" => self.scalar_real(f64::INFINITY),
                    "NaN" => self.scalar_real(f64::NAN),
                    "NA_real_" => self.scalar_real(f64::from_bits(crate::object::NA_REAL_BITS)),
                    "NA_integer_" => self.scalar_integer(crate::object::NA_INTEGER),
                    "NA_complex_" => self.scalar_complex_parts(
                        f64::from_bits(crate::object::NA_REAL_BITS),
                        f64::from_bits(crate::object::NA_REAL_BITS),
                    ),
                    "NA_character_" => self.scalar_na_string(),
                    _ => Ok(self.install_symbol(&name)),
                }
            }
            _ => Err(self.unexpected_at(self.pos)),
        }
    }
    // -----------------------------------------------------------------------

    pub fn parse_arglist(&mut self) -> Result<Vec<(Option<String>, ValueId)>, ParseError> {
        let mut args = Vec::new();
        self.skip_newlines();
        if self.peek() == &Token::RParen {
            return Ok(args);
        }

        loop {
            self.skip_newlines();
            if self.peek() == &Token::Comma {
                args.push((None, ValueId::MISSING));
                self.advance();
                self.skip_newlines();
                if self.peek() == &Token::RParen {
                    args.push((None, ValueId::MISSING));
                    break;
                }
                continue;
            }
            let (name, val) = self.parse_arg()?;
            args.push((name, val));
            self.skip_newlines();

            if self.peek() == &Token::Comma {
                self.advance();
                self.skip_newlines();
                if self.peek() == &Token::RParen {
                    args.push((None, ValueId::MISSING));
                    break;
                }
            } else {
                break;
            }
        }

        Ok(args)
    }

    pub fn parse_arg(&mut self) -> Result<(Option<String>, ValueId), ParseError> {
        match self.peek().clone() {
            Token::Ident(name) | Token::Str(name) | Token::StrUtf8(name) => {
                let saved = self.pos;
                let name = name.clone();
                self.advance();
                match self.peek() {
                    Token::Assign => {
                        self.advance();
                        self.skip_newlines();
                        let val = if self.peek() == &Token::Comma || self.peek() == &Token::RParen {
                            ValueId::MISSING
                        } else {
                            self.parse_expr()?
                        };
                        Ok((Some(name), val))
                    }
                    _ => {
                        self.pos = saved;
                        let val = self.parse_expr()?;
                        Ok((None, val))
                    }
                }
            }
            Token::DotDotDot => {
                self.advance();
                {
                    let sym = self.install_symbol("...");
                    Ok((None, sym))
                }
            }
            _ => {
                let val = self.parse_expr()?;
                Ok((None, val))
            }
        }
    }
}
