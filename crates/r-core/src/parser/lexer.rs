use super::ParseValue;

// ---------------------------------------------------------------------------
// Tokens
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    Number(f64),
    Complex(f64),
    Int(i32),
    Str(String),
    /// String literal containing a `\\u`/`\\U` escape (marked UTF-8 even in C locale).
    StrUtf8(String),
    /// Octal/hex escapes that are not valid UTF-8 (`"\\xf4..."`).
    StrBytes(Vec<u8>),
    Ident(String),
    // Arithmetic
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    Percent(String), // %% or %/% or %in% etc. — the full %...% operator text
    // Comparison
    Lt,
    Gt,
    Le,
    Ge,
    Eq,
    Ne,
    // Logical
    And,
    And2,
    Or,
    Or2,
    Not,
    // Pipe
    Pipe,
    // Pipe bind (`=>`, gated by the _R_USE_PIPEBIND_ envvar)
    PipeBind,
    // Pipe placeholder (`_`)
    Placeholder,
    // Assignment
    Assign,      // =
    LeftAssign,  // <-
    RightAssign, // ->
    RightSuper,  // ->>
    LeftSuper,   // <<-
    // Help operator: `?topic` (unary) and `topic ? help` (binary)
    Question,
    // Delimiters
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    LDoubleBracket,
    Comma,
    Semicolon,
    Newline,
    // Special
    Tilde,
    Colon,
    DoubleColon,
    TripleColon,
    Dollar,
    At,
    DotDotDot,
    // Keywords
    KwIf,
    KwElse,
    KwFor,
    KwIn,
    KwWhile,
    KwRepeat,
    KwFunction,
    KwLambda,
    KwBreak,
    KwNext,
    // Eof
    Eof,
    // Malformed numeric lexeme ("0x", "0x1p", "1e") — upstream's
    // lexer-level ERROR, rendered as "unexpected input".
    Invalid,
    IncompleteString,
    EmptyName,
    LexError(Box<LexError>),
}

// Delay signaling until the parser actually consumes this token. Input after
// parse(n=...) or an earlier syntax error need never reach the R evaluator.
#[derive(Debug, Clone, PartialEq)]
pub struct LexError {
    pub subclass: &'static str,
    pub message: String,
    pub value: ParseValue,
}

// ---------------------------------------------------------------------------
// Lexer
// ---------------------------------------------------------------------------

pub struct Lexer {
    chars: Vec<char>,
    // C locale scans one native byte at a time, including invalid UTF-8.
    native_bytes: bool,
    utf8_literals: bool,
    pub pos: usize,
    /// Numeric-literal warnings queued during lexing — upstream routes
    /// these through a global; the lexer owns them here and the parser
    /// drains them per token exactly as the legacy port did.
    pub pending_literal_warnings: Vec<String>,
    /// Position where the most recently returned token starts, i.e. after
    /// leading whitespace and comments — gram.y captures yylloc in
    /// token() right after SkipSpace, so this (not the pre-skip position)
    /// is what upstream location reporting uses.
    pub last_token_start: usize,
    pub(super) directives: Vec<super::directives::Directive>,
}

impl Lexer {
    pub fn new(input: &str) -> Self {
        Self::from_chars(input.chars().collect(), false, false)
    }

    pub(super) fn ascii(input: &[u8], utf8_literals: bool) -> Self {
        Self::from_chars(
            input.iter().copied().map(char::from).collect(),
            true,
            utf8_literals,
        )
    }

    fn from_chars(chars: Vec<char>, native_bytes: bool, utf8_literals: bool) -> Self {
        Lexer {
            chars,
            native_bytes,
            utf8_literals,
            pos: 0,
            last_token_start: 0,
            directives: Vec::new(),
            pending_literal_warnings: Vec::new(),
        }
    }

    pub(super) fn into_chars(self) -> Vec<char> {
        self.chars
    }

    pub fn warn_literal(&mut self, message: &str) {
        self.pending_literal_warnings.push(message.to_string());
    }

    pub fn take_pending_literal_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pending_literal_warnings)
    }

    pub fn peek_char(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    pub fn peek_char_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    pub fn advance(&mut self) -> Option<char> {
        let ch = self.chars.get(self.pos).copied();
        if ch.is_some() {
            self.pos += 1;
        }
        ch
    }

    pub fn skip_whitespace(&mut self) {
        while let Some(ch) = self.peek_char() {
            // GNU gram.y SkipSpace: space, tab, form-feed. Newlines stay tokens.
            if ch == ' ' || ch == '\t' || ch == '\r' || ch == '\u{0C}' {
                self.advance();
            } else {
                break;
            }
        }
    }

    pub fn skip_comment(&mut self) {
        if self.peek_char() == Some('#') {
            while let Some(ch) = self.peek_char() {
                if ch == '\n' || ch == '\r' {
                    break;
                }
                self.advance();
            }
        }
    }
    // gram.y checks for #line only at column one, and scans the
    // number and optional quoted filename with the regular lexer.
    fn line_directive(&mut self) -> Option<Token> {
        let start = self.pos;
        if (start != 0 && self.chars[start - 1] != '\n')
            || !self.chars[start..].starts_with(&['#', 'l', 'i', 'n', 'e'])
        {
            return None;
        }
        self.pos += 5;
        self.skip_whitespace();
        if !self.peek_char().is_some_and(|ch| ch.is_ascii_digit()) {
            self.pos = start;
            return None;
        }
        let number = self.pos;
        self.read_number();
        // atoi reads the initial decimal digits even for e.g. 5L.
        let line = self.chars[number..self.pos]
            .iter()
            .take_while(|ch| ch.is_ascii_digit())
            .fold(0usize, |n, &ch| {
                n.saturating_mul(10)
                    .saturating_add(ch as usize - '0' as usize)
            })
            .min(i32::MAX as usize);
        self.skip_whitespace();
        let filename = if self.peek_char() == Some('"') {
            self.last_token_start = self.pos;
            match self.read_string() {
                Token::Str(s) | Token::StrUtf8(s) => Some(s.into_bytes()),
                Token::StrBytes(bytes) => Some(bytes),
                error => return Some(error),
            }
        } else {
            None
        };
        super::directives::record(&mut self.directives, &self.chars, start, line, filename);
        // Leave the newline to the ordinary token stream.
        while self
            .peek_char()
            .is_some_and(|ch| !matches!(ch, '\n' | '\r'))
        {
            self.advance();
        }
        None
    }

    pub fn next_token(&mut self) -> Token {
        self.skip_whitespace();
        if self.peek_char() == Some('#')
            && let Some(error) = self.line_directive()
        {
            return error;
        }
        self.skip_comment();
        self.last_token_start = self.pos;

        let ch = match self.peek_char() {
            Some(c) => c,
            None => return Token::Eof,
        };

        if ch == '\n' {
            self.advance();
            return Token::Newline;
        }
        // A CR terminates a comment (unlike other CR whitespace consumed by
        // skip_whitespace); preserve it as the statement boundary here.
        if ch == '\r' {
            self.advance();
            if self.peek_char() == Some('\n') {
                self.advance();
            }
            return Token::Newline;
        }

        if (ch == 'r' || ch == 'R') && matches!(self.peek_char_at(1), Some('"') | Some('\'')) {
            self.advance();
            return self.read_raw_string();
        }

        if ch == '"' || ch == '\'' {
            return self.read_string();
        }

        if ch == '\\' && self.peek_char_at(1) == Some('(') {
            self.advance();
            return Token::KwLambda;
        }

        // Backtick names
        if ch == '`' {
            return self.read_backtick_name();
        }

        // Numbers: digit or .digit
        if ch.is_ascii_digit()
            || (ch == '.' && self.peek_char_at(1).is_some_and(|c| c.is_ascii_digit()))
        {
            return self.read_number();
        }

        if self.native_bytes && !ch.is_ascii() {
            self.advance();
            return Token::Invalid;
        }

        // Identifiers and keywords
        if crate::support::identifier::identifier_alpha(ch) || ch == '.' || ch == '_' {
            return self.read_ident();
        }

        self.advance();

        match ch {
            '+' => Token::Plus,
            '-' => {
                if self.peek_char() == Some('>') {
                    self.advance();
                    if self.peek_char() == Some('>') {
                        self.advance();
                        Token::RightSuper
                    } else {
                        Token::RightAssign
                    }
                } else {
                    Token::Minus
                }
            }
            '*' => {
                if self.peek_char() == Some('*') {
                    self.advance();
                    Token::Caret
                } else {
                    Token::Star
                }
            }
            '/' => Token::Slash,
            '^' => Token::Caret,
            '%' => {
                // Custom infix operators: %...%
                // Also handles %% and %/%
                if self.peek_char() == Some('/') && self.peek_char_at(1) == Some('%') {
                    // %/% integer division
                    self.advance(); // skip /
                    self.advance(); // skip %
                    Token::Percent("%/%".to_string())
                } else if self.peek_char() == Some('%') {
                    self.advance();
                    Token::Percent("%%".to_string())
                } else {
                    // Read custom %...% operator
                    let mut op = String::from("%");
                    while let Some(c) = self.peek_char() {
                        if c == '%' {
                            self.advance();
                            op.push('%');
                            break;
                        }
                        op.push(c);
                        self.advance();
                    }
                    Token::Percent(op)
                }
            }
            '<' => {
                if self.peek_char() == Some('-') {
                    self.advance();
                    Token::LeftAssign
                } else if self.peek_char() == Some('=') {
                    self.advance();
                    Token::Le
                } else if self.peek_char() == Some('<') {
                    self.advance();
                    if self.peek_char() == Some('-') {
                        self.advance();
                        Token::LeftSuper
                    } else {
                        Token::Lt // fallback, shouldn't happen
                    }
                } else {
                    Token::Lt
                }
            }
            '>' => {
                if self.peek_char() == Some('=') {
                    self.advance();
                    Token::Ge
                } else {
                    Token::Gt
                }
            }
            '=' => {
                if self.peek_char() == Some('=') {
                    self.advance();
                    Token::Eq
                } else if self.peek_char() == Some('>') {
                    // gram.y: '=' + '>' → PIPEBIND ("=>"), the pipe-bind
                    // symbol; the feature gate is applied at reduce time.
                    self.advance();
                    Token::PipeBind
                } else {
                    Token::Assign
                }
            }
            '!' => {
                if self.peek_char() == Some('=') {
                    self.advance();
                    Token::Ne
                } else {
                    Token::Not
                }
            }
            '&' => {
                if self.peek_char() == Some('&') {
                    self.advance();
                    Token::And2
                } else {
                    Token::And
                }
            }
            '|' => {
                if self.peek_char() == Some('|') {
                    self.advance();
                    Token::Or2
                } else if self.peek_char() == Some('>') {
                    self.advance();
                    Token::Pipe
                } else {
                    Token::Or
                }
            }
            '(' => Token::LParen,
            ')' => Token::RParen,
            '{' => Token::LBrace,
            '}' => Token::RBrace,
            '[' => {
                if self.peek_char() == Some('[') {
                    self.advance();
                    Token::LDoubleBracket
                } else {
                    Token::LBracket
                }
            }
            // A `]` closes one subscript level; `]]` closes two. The lexer
            // must NOT greedily fuse adjacent closes: in `v[c(1,2)[1]]`
            // the inner `[1]` consumes the first `]` and the outer `[...]`
            // consumes the second. Always emit a single close here; the
            // `[[` parse rule consumes two `]` positionally.
            ']' => Token::RBracket,
            ',' => Token::Comma,
            ';' => Token::Semicolon,
            '?' => Token::Question,
            '~' => Token::Tilde,
            ':' => {
                if self.peek_char() == Some(':') {
                    self.advance();
                    if self.peek_char() == Some(':') {
                        self.advance();
                        Token::TripleColon
                    } else {
                        Token::DoubleColon
                    }
                } else {
                    Token::Colon
                }
            }
            '$' => Token::Dollar,
            '@' => Token::At,
            '.' => {
                // Check for ...
                if self.peek_char() == Some('.') && self.peek_char_at(1) == Some('.') {
                    self.advance();
                    self.advance();
                    Token::DotDotDot
                } else {
                    Token::Ident(".".to_string())
                }
            }
            // Never reinterpret an unrecognized source character as EOF:
            // doing so silently accepts the valid prefix of a malformed
            // script and lets its side effects run.
            _ => Token::Invalid,
        }
    }

    pub fn read_number(&mut self) -> Token {
        let mut s = String::new();
        let mut has_dot = false;
        let mut has_e = false;

        // Hex literals: 0x... (gram.y `NumericValue`). The mantissa takes
        // hex digits and at most one '.', needs at least one character, and
        // may carry a [pP][+-]?[0-9]+ binary exponent (fractions do not
        // require one, and "0x.8p1" / "0x1." are accepted).
        if self.peek_char() == Some('0')
            && (self.peek_char_at(1) == Some('x') || self.peek_char_at(1) == Some('X'))
        {
            let Some(zero) = self.advance() else {
                return Token::Eof;
            };
            let Some(prefix) = self.advance() else {
                return Token::Eof;
            };
            s.push(zero);
            s.push(prefix);
            let mut nd = 0usize;
            while let Some(ch) = self.peek_char() {
                if ch.is_ascii_hexdigit() {
                    s.push(ch);
                    self.advance();
                    nd += 1;
                } else if ch == '.' && !has_dot {
                    has_dot = true;
                    s.push(ch);
                    self.advance();
                    nd += 1;
                } else {
                    break;
                }
            }
            if nd == 0 {
                // "0x" with no mantissa: upstream lexical error.
                return Token::Invalid;
            }
            if matches!(self.peek_char(), Some('p') | Some('P')) {
                has_e = true;
                if let Some(ch) = self.advance() {
                    s.push(ch);
                }
                if matches!(self.peek_char(), Some('+') | Some('-'))
                    && let Some(ch) = self.advance()
                {
                    s.push(ch);
                }
                let mut ed = 0usize;
                loop {
                    match self.peek_char() {
                        Some(d) if d.is_ascii_digit() => {
                            s.push(d);
                            self.advance();
                            ed += 1;
                        }
                        _ => break,
                    }
                }
                if ed == 0 {
                    // "0x1p" without exponent digits: upstream lexical error.
                    return Token::Invalid;
                }
            }
            // Use the bounded GNU numeric parser for accepted hexadecimal
            // syntax, including integers longer than u64. The lexer above
            // remains responsible for the source-language token boundaries.
            let Some(v) = crate::support::number_parse::parse_double_str(&s) else {
                return Token::Invalid;
            };
            if self.peek_char() == Some('i') {
                self.advance();
                return Token::Complex(v);
            }
            if self.peek_char() == Some('L') {
                self.advance();
                return self.integer_or_float(v, &s, has_dot, has_e);
            }
            return Token::Number(v);
        }

        // Decimal literals. `exp_digits` counts digits after the exponent
        // marker so "1e" / "1e+" can be rejected like upstream.
        let mut exp_digits: Option<usize> = None;
        while let Some(ch) = self.peek_char() {
            if ch.is_ascii_digit() {
                s.push(ch);
                self.advance();
                if let Some(n) = exp_digits.as_mut() {
                    *n += 1;
                }
            } else if ch == '.' && !has_dot && !has_e {
                has_dot = true;
                s.push(ch);
                self.advance();
            } else if (ch == 'e' || ch == 'E') && !has_e {
                has_e = true;
                has_dot = true;
                s.push(ch);
                self.advance();
                if (self.peek_char() == Some('+') || self.peek_char() == Some('-'))
                    && let Some(sign) = self.advance()
                {
                    s.push(sign);
                }
                exp_digits = Some(0);
            } else {
                // 'L' and everything else ends the literal; the L suffix is
                // handled after the loop (left unconsumed here).
                break;
            }
        }
        if exp_digits == Some(0) {
            // "1e" / "1e+": upstream lexical error.
            return Token::Invalid;
        }

        // NumericValue in GNU gram.y uses R_atof for source literals too.
        // Its long-mantissa rounding and underflow differ from C strtod and
        // Rust's correctly rounded parser; reuse our bounded GNU seam.
        let Some(v) = crate::support::number_parse::parse_double_str(&s) else {
            return Token::Invalid;
        };
        if self.peek_char() == Some('i') {
            self.advance();
            if self.peek_char() == Some('L') {
                self.advance();
                return Token::Invalid;
            }
            return Token::Complex(v);
        }
        if self.peek_char() == Some('L') {
            self.advance();
            return self.integer_or_float(v, &s, has_dot, has_e);
        }
        // Bare decimal literals are double in R and there are no octal
        // source literals ("010" is ten); only the L suffix makes an integer.
        Token::Number(v)
    }

    /// Trunk's L-suffix rule (gram.y `NumericValue`): the literal becomes an
    /// integer only when its value is integral and fits in `int`; otherwise
    /// the numeric value wins, with one of upstream's literal warnings.
    pub fn integer_or_float(&mut self, v: f64, lexeme: &str, has_dot: bool, has_e: bool) -> Token {
        let fits = v.is_finite() && v == v.trunc() && i32::try_from(v as i64).is_ok();
        let lexeme = format!("{lexeme}L");
        if fits {
            if has_dot && !has_e {
                self.warn_literal(&format!(
                    "integer literal {lexeme} contains unnecessary decimal point"
                ));
            }
            return Token::Int(v as i32);
        }
        if has_dot && !has_e {
            self.warn_literal(&format!(
                "integer literal {lexeme} contains decimal; using numeric value"
            ));
        } else {
            self.warn_literal(&format!(
                "non-integer value {lexeme} qualified with L; using numeric value"
            ));
        }
        Token::Number(v)
    }

    pub fn read_raw_string(&mut self) -> Token {
        let quote = match self.advance() {
            Some('"') => '"',
            Some('\'') => '\'',
            _ => return Token::Invalid,
        };

        // Raw constants use matching (), [], {} or || delimiters and may put the
        // same number of dashes on both sides. Keep accepting the historical
        // single-quote spelling, while applying the same strict termination
        // rule to it.
        let mut dashes = 0usize;
        while self.peek_char_at(dashes) == Some('-') {
            dashes += 1;
        }
        for _ in 0..dashes {
            self.advance();
        }
        let close = match self.advance() {
            Some('(') => ')',
            Some('[') => ']',
            Some('{') => '}',
            Some('|') => '|',
            _ => {
                return Self::lex_error(
                    "invalidRawLiteral",
                    "malformed raw string literal",
                    ParseValue::Null,
                );
            }
        };
        let mut s = String::new();
        loop {
            match self.advance() {
                Some(c) if c == close => {
                    let matching_dashes =
                        (0..dashes).all(|offset| self.peek_char_at(offset) == Some('-'));
                    if matching_dashes && self.peek_char_at(dashes) == Some(quote) {
                        for _ in 0..dashes {
                            self.advance();
                        }
                        self.advance();
                        return if self.native_bytes {
                            self.string_token(s.chars().map(|c| c as u8).collect(), false)
                        } else {
                            Token::Str(s)
                        };
                    }
                    s.push(c);
                }
                Some(c) if Self::forbidden_bidi(c) => return Self::bidi_error(c),
                Some(c) => s.push(c),
                None => return Token::IncompleteString,
            }
        }
    }

    pub fn take_hex_digits(&mut self, max: usize) -> Option<u32> {
        let mut val = 0u32;
        let mut n = 0usize;
        while n < max {
            match self.peek_char() {
                Some(c) if c.is_ascii_hexdigit() => {
                    self.advance();
                    let Some(digit) = c.to_digit(16) else {
                        break;
                    };
                    val = val * 16 + digit;
                    n += 1;
                }
                _ => break,
            }
        }
        if n == 0 { None } else { Some(val) }
    }

    fn lex_error(subclass: &'static str, message: impl Into<String>, value: ParseValue) -> Token {
        Token::LexError(Box::new(LexError {
            subclass,
            message: message.into(),
            value,
        }))
    }

    // gram.y BIDI_CHECK applies only to literal source characters.
    // Explicit escapes, direction marks and ordinary RTL text are allowed.
    fn forbidden_bidi(ch: char) -> bool {
        matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    }

    fn bidi_error(ch: char) -> Token {
        Self::lex_error(
            "bidiNotAllowed",
            format!(
                "bidi formatting not allowed, use escapes instead (\\u{:04x})",
                ch as u32
            ),
            ParseValue::Character(ch),
        )
    }

    fn nul_error() -> Token {
        Self::lex_error(
            "nulNotAllowed",
            "nul character not allowed",
            ParseValue::Null,
        )
    }

    /// GNU gram.y `StringValue`: \\a \\b \\f \\n \\r \\t \\v \\\\ \\' \\" \\`
    /// \\  \\<newline>, octal, \\xHH, \\u / \\U. Mix of Unicode and octal/hex
    /// is an error. Nul is an error. The reported column is the character
    /// just consumed, not the opening quote.
    pub fn read_string(&mut self) -> Token {
        let quote = self.advance().unwrap_or('"');
        let mut bytes = Vec::new();
        let mut oct_or_hex = false;
        let mut use_wcs = false;
        loop {
            let Some(c) = self.advance() else {
                return Token::IncompleteString;
            };
            if c == quote {
                break;
            }
            if c != '\\' {
                if Self::forbidden_bidi(c) {
                    return Self::bidi_error(c);
                }
                if self.native_bytes {
                    bytes.push(c as u8);
                } else {
                    let mut buf = [0u8; 4];
                    bytes.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                }
                continue;
            }
            let Some(esc) = self.advance() else {
                return Token::IncompleteString;
            };
            match esc {
                'a' => bytes.push(0x07),
                'b' => bytes.push(0x08),
                'f' => bytes.push(0x0c),
                'n' => bytes.push(b'\n'),
                'r' => bytes.push(b'\r'),
                't' => bytes.push(b'\t'),
                'v' => bytes.push(0x0b),
                '\\' | '"' | '\'' | '`' | ' ' | '\n' => {
                    let mut buf = [0u8; 4];
                    bytes.extend_from_slice(esc.encode_utf8(&mut buf).as_bytes());
                }
                '0'..='7' => {
                    let mut octal = esc as u32 - '0' as u32;
                    if let Some(d) = self.peek_char()
                        && ('0'..='7').contains(&d)
                    {
                        self.advance();
                        octal = 8 * octal + d as u32 - '0' as u32;
                        if let Some(e) = self.peek_char()
                            && ('0'..='7').contains(&e)
                        {
                            self.advance();
                            octal = 8 * octal + e as u32 - '0' as u32;
                        }
                    }
                    if octal == 0 {
                        return Self::nul_error();
                    }
                    if octal > 0xff {
                        return Self::lex_error(
                            "invalidOctal",
                            format!("\\{octal:o} exceeds maximum allowed octal value \\377"),
                            ParseValue::Integer(octal as i32),
                        );
                    }
                    bytes.push(octal as u8);
                    oct_or_hex = true;
                }
                'x' => {
                    let Some(val) = self.take_hex_digits(2) else {
                        return Self::lex_error(
                            "badHex",
                            "'\\x' used without hex digits in character string",
                            ParseValue::Null,
                        );
                    };
                    if val == 0 {
                        return Self::nul_error();
                    }
                    bytes.push(val as u8);
                    oct_or_hex = true;
                }
                'u' | 'U' => {
                    let pattern = if esc == 'u' { "xxxx" } else { "xxxxxxxx" };
                    if quote == '`' {
                        return Self::lex_error(
                            "unicodeInBackticks",
                            format!("\\{esc}{pattern} sequences not supported inside backticks"),
                            ParseValue::Null,
                        );
                    }
                    let max = if esc == 'u' { 4 } else { 8 };
                    let delim = self.peek_char() == Some('{');
                    if delim {
                        self.advance();
                    }
                    let Some(val) = self.take_hex_digits(max) else {
                        return Self::lex_error(
                            "badUnicodeHex",
                            format!("'\\{esc}' used without hex digits in character string"),
                            ParseValue::Null,
                        );
                    };
                    if delim && self.advance() != Some('}') {
                        return Self::lex_error(
                            "invalidUnicode",
                            format!("invalid \\{esc}{{{pattern}}} sequence"),
                            ParseValue::Null,
                        );
                    }
                    if val == 0 {
                        return Self::nul_error();
                    }
                    let Some(ch) = char::from_u32(val) else {
                        let form = if delim {
                            format!("{{{pattern}}}")
                        } else {
                            pattern.to_string()
                        };
                        return Self::lex_error(
                            "invalidUnicode",
                            format!("invalid \\{esc}{form} value {val:6x}"),
                            ParseValue::Integer(val as i32),
                        );
                    };
                    let mut buf = [0u8; 4];
                    bytes.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                    use_wcs = true;
                }
                _ => {
                    return Self::lex_error(
                        "unrecognizedEscape",
                        format!("'\\{esc}' is an unrecognized escape in character string"),
                        ParseValue::Character(esc),
                    );
                }
            }
        }
        if quote == '`' {
            if bytes.is_empty() {
                return Token::EmptyName;
            }
            return Token::Ident(match String::from_utf8(bytes) {
                Ok(name) => name,
                Err(error) => String::from_utf8_lossy(error.as_bytes()).into_owned(),
            });
        }
        if use_wcs {
            // StringValue checks these after consuming the closing quote.
            if oct_or_hex {
                return Self::lex_error(
                    "mixedEscapes",
                    "mixing Unicode and octal/hex escapes in a string is not allowed",
                    ParseValue::Null,
                );
            }
            // GNU's 10000-element wide buffer counts the terminator as well.
            if bytes.len() >= 9999
                && std::str::from_utf8(&bytes).is_ok_and(|s| s.chars().nth(9998).is_some())
            {
                return Self::lex_error(
                    "UnicodeTooLong",
                    "string containing Unicode escapes not in this locale\nis too long (max 10000 chars)",
                    ParseValue::Null,
                );
            }
        }
        self.string_token(bytes, use_wcs)
    }

    fn string_token(&self, bytes: Vec<u8>, unicode_escape: bool) -> Token {
        match String::from_utf8(bytes) {
            Ok(s) if unicode_escape || self.utf8_literals => Token::StrUtf8(s),
            Ok(s) => Token::Str(s),
            Err(error) => Token::StrBytes(error.into_bytes()),
        }
    }

    pub fn read_backtick_name(&mut self) -> Token {
        self.read_string()
    }

    pub fn read_ident(&mut self) -> Token {
        let mut s = String::new();
        while let Some(ch) = self.peek_char() {
            if self.native_bytes && !ch.is_ascii() {
                break;
            }
            if crate::support::identifier::identifier_alnum(ch) || ch == '.' || ch == '_' {
                s.push(ch);
                self.advance();
            } else {
                break;
            }
        }
        if (s == "r" || s == "R") && matches!(self.peek_char(), Some('"') | Some('\'')) {
            return self.read_raw_string();
        }

        // A standalone `_` is the pipe placeholder (R 4.2+ `|>`); it is
        // only valid inside the RHS of a pipe and is rejected elsewhere by
        // the post-parse scan.
        if s == "_" {
            return Token::Placeholder;
        }
        if s.starts_with('_') {
            return Token::Invalid;
        }
        // Check keywords
        match s.as_str() {
            "if" => Token::KwIf,
            "else" => Token::KwElse,
            "for" => Token::KwFor,
            "in" => Token::KwIn,
            "while" => Token::KwWhile,
            "repeat" => Token::KwRepeat,
            "function" => Token::KwFunction,
            "break" => Token::KwBreak,
            "next" => Token::KwNext,
            _ => Token::Ident(s),
        }
    }
}

#[cfg(test)]
mod number_tests {
    use super::{Lexer, Token};
    use crate::support::extended::USE_EXTENDED;

    #[test]
    fn gnu_lexical_types_and_bits_match_the_pinned_build() {
        // scripts/number_oracle.R lexical rows, GNU r90451 arm64 and Linux x86-64.
        let number = |bits| Token::Number(f64::from_bits(bits));
        let complex = |bits| Token::Complex(f64::from_bits(bits));
        let target = |binary64, x87| if USE_EXTENDED { x87 } else { binary64 };
        for (text, expected) in [
            (
                "0.99999999999999978",
                target(number(0x3fef_ffff_ffff_fffd), number(0x3fef_ffff_ffff_fffe)),
            ),
            (
                "0.99999999999999977",
                target(number(0x3fef_ffff_ffff_fffd), number(0x3fef_ffff_ffff_fffe)),
            ),
            (
                "0.99999999999999979",
                target(number(0x3fef_ffff_ffff_fffd), number(0x3fef_ffff_ffff_fffe)),
            ),
            (
                "0.99999999999999978i",
                target(
                    complex(0x3fef_ffff_ffff_fffd),
                    complex(0x3fef_ffff_ffff_fffe),
                ),
            ),
            (
                "0.99999999999999978L",
                target(number(0x3fef_ffff_ffff_fffd), number(0x3fef_ffff_ffff_fffe)),
            ),
            (
                "1.9999999999999998",
                target(number(0x4000_0000_0000_0000), number(0x3fff_ffff_ffff_ffff)),
            ),
            (
                "1.9999999999999998i",
                target(
                    complex(0x4000_0000_0000_0000),
                    complex(0x3fff_ffff_ffff_ffff),
                ),
            ),
            (
                "1.9999999999999998L",
                target(Token::Int(2), number(0x3fff_ffff_ffff_ffff)),
            ),
            (
                "1e-308",
                target(number(0x0007_30d6_7819_e8d1), number(0x0007_30d6_7819_e8d2)),
            ),
            ("1e-320", number(0x0000_0000_0000_07e8)),
            ("5e-324", number(0x0000_0000_0000_0001)),
            ("1e309", number(0x7ff0_0000_0000_0000)),
            ("0e99999999999999", number(0x0000_0000_0000_0000)),
            ("1.e0", number(0x3ff0_0000_0000_0000)),
            (".125", number(0x3fc0_0000_0000_0000)),
            ("010", number(0x4024_0000_0000_0000)),
            ("0x1.2", number(0x3ff2_0000_0000_0000)),
            ("0x1p-1074", number(0x0000_0000_0000_0000)),
            ("0x.", number(0x0000_0000_0000_0000)),
            ("2147483647L", Token::Int(2147483647)),
            ("2147483648L", number(0x41e0_0000_0000_0000)),
        ] {
            let mut lexer = Lexer::new(text);
            let actual = lexer.next_token();
            match (actual, expected) {
                (Token::Complex(x), Token::Complex(y)) | (Token::Number(x), Token::Number(y)) => {
                    assert_eq!(x.to_bits(), y.to_bits(), "{text}")
                }
                (actual, expected) => assert_eq!(actual, expected, "{text}"),
            }
            assert_eq!(lexer.next_token(), Token::Eof, "{text}");
        }
    }
}
