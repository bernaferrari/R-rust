//! Source metadata for parse(keep.source=TRUE). The native parser has
//! already accepted the input and constructed the AST. Replay the grammar
//! on its token spans for GNU's location IDs: both lookahead and invisible
//! reductions consume identifiers, so numbering the AST cannot recover them.
use super::{ParseError, Parser, RObject, Token, ValueId};
mod tables;
use tables::*;

const NEWLINE: i16 = 10;
const COMMENT: i16 = 290;
const LINE_DIRECTIVE: i16 = 291;
const SYMBOL: i16 = 263;
const TERMINALS: i16 = 75;

fn code(token: &Token, first: char) -> i16 {
    use Token::*;
    match token {
        Str(_) | StrUtf8(_) | StrBytes(_) => 260,
        Number(_) | Int(_) | Complex(_) => 261,
        Ident(name) if first != '`' => match name.as_str() {
            "NULL" => 262,
            "TRUE" | "FALSE" | "NA" | "NaN" | "Inf" | "NA_real_" | "NA_integer_"
            | "NA_character_" | "NA_complex_" => 261,
            _ => SYMBOL,
        },
        Ident(_) | DotDotDot => SYMBOL,
        KwFunction => 264,
        LeftAssign | LeftSuper => 266,
        Assign => 267,
        RightAssign | RightSuper => 268,
        LDoubleBracket => 269,
        KwFor => 270,
        KwIn => 271,
        KwIf => 272,
        KwElse => 273,
        KwWhile => 274,
        KwNext => 275,
        KwBreak => 276,
        KwRepeat => 277,
        Gt => 278,
        Ge => 279,
        Lt => 280,
        Le => 281,
        Eq => 282,
        Ne => 283,
        And => 284,
        Or => 285,
        And2 => 286,
        Or2 => 287,
        DoubleColon => 288,
        TripleColon => 289,
        Pipe => 299,
        Placeholder => 300,
        PipeBind => 301,
        Percent(_) => 306,
        Caret => 94,
        Newline => NEWLINE,
        _ => first as i16,
    }
}

#[derive(Default, Clone, Copy)]
struct Location {
    start: usize,
    end: usize,
    parent: usize,
    last_child: usize,
    token: i16,
    terminal: bool,
}

struct Replay {
    nodes: Vec<Location>,
    stack: Vec<(usize, usize)>,
    lookahead: Option<(i16, usize)>,
    cursor: usize,
    consumed: usize,
    eat_lines: bool,
}

fn lookup(base: i16, key: i16, default: i16) -> i16 {
    let index = (base + key) as usize;
    if CHECK.get(index) == Some(&key) {
        TABLE[index]
    } else {
        default
    }
}

impl Replay {
    fn scan(&mut self, p: &Parser<'_, '_>) -> Option<(i16, usize)> {
        loop {
            let index = self.cursor;
            let synthetic = index == p.pos;
            let (start, end, kind) = if synthetic {
                let end = if matches!(p.tokens.get(index), Some(Token::Eof)) {
                    p.source.len()
                } else {
                    self.consumed
                };
                (end, end, NEWLINE)
            } else {
                let &(s, e) = p.spans.get(index)?;
                (s, e, code(p.tokens.get(index)?, *p.source.get(s)?))
            };
            // The lexer skips comments. Preserve spans from the gaps it
            // leaves, without scanning quoted or escaped token contents.
            if let Some(offset) = p
                .source
                .get(self.consumed..start)?
                .iter()
                .position(|&c| c == '#')
            {
                self.nodes.push(Location {
                    start: self.consumed + offset,
                    end: start,
                    token: COMMENT,
                    terminal: true,
                    ..Location::default()
                });
            }
            self.consumed = end;
            self.cursor += 1;
            let id = self.nodes.len();
            self.nodes.push(Location {
                start,
                end,
                token: if kind == NEWLINE { 0 } else { kind },
                terminal: true,
                ..Location::default()
            });
            if !synthetic
                && kind == NEWLINE
                && (self.eat_lines
                    || p.inside_nest[index]
                    || (p.group_opener[index].is_some()
                        && matches!(p.tokens.get(index + 1), Some(Token::KwElse))))
            {
                continue;
            }
            match kind {
                260..=263 | 275 | 276 | 300 | 41 | 93 | 125 => self.eat_lines = false,
                123
                | 264
                | 266..=268
                | 270..=274
                | 277..=287
                | 299
                | 301
                | 306
                | 33
                | 36
                | 42
                | 43
                | 45
                | 47
                | 58
                | 63
                | 64
                | 94
                | 126 => self.eat_lines = true,
                _ => {}
            }
            return Some((*TRANSLATE.get(kind as usize)?, id));
        }
    }

    fn reduce(&mut self, rule: usize) -> Option<()> {
        let n = *R2.get(rule)? as usize;
        let base = self.stack.len().checked_sub(n)?;
        let &(state, previous) = self.stack.get(base.checked_sub(1)?)?;
        let lhs = R1[rule];
        let children = &self.stack[base..];
        let start = children.first().map_or_else(
            || self.nodes[previous].end.saturating_sub(1),
            |&(_, id)| self.nodes[id].start,
        );
        let last = children.last().map_or(0, |&(_, id)| id);
        let end = if n == 0 { start } else { self.nodes[last].end };
        // Empty rules have a location immediately preceding the next
        // token, but consume no ID. Store that location in reserved row 0.
        let id = if n == 0 { 0 } else { self.nodes.len() };
        let visible = matches!(rule, 8 | 9 | 11..=69 | 72 | 76);
        let loc = Location {
            start,
            end,
            parent: 0,
            last_child: last,
            token: if visible { lhs } else { 0 },
            terminal: false,
        };
        if n == 0 {
            self.nodes[0] = loc;
        } else {
            self.nodes.push(loc);
            for &(_, child) in children {
                if child != 0 {
                    self.nodes[child].parent = id;
                }
            }
        }
        // gram.y's contextual token names rely on the reduced production.
        let child = |i: usize| children[i].1;
        match rule {
            48 => {
                let name = self.nodes[child(0)].last_child;
                if self.nodes[name].token == SYMBOL {
                    self.nodes[name].token = 296;
                }
            }
            56 | 57 | 60 | 61 => self.nodes[child(0)].token = 297,
            66 => self.nodes[child(2)].token = 298,
            83..=88 => {
                self.nodes[child(1)].token = 294;
                if rule <= 84 {
                    self.nodes[child(0)].token = 295;
                }
            }
            90..=93 => {
                let i = if rule >= 92 { 2 } else { 0 };
                self.nodes[child(i)].token = 292;
                if rule % 2 == 1 {
                    self.nodes[child(i + 1)].token = 293;
                }
            }
            70..=72 | 94 => self.eat_lines = true,
            _ => {}
        }
        self.stack.truncate(base);
        if lhs != 76 {
            let k = (lhs - TERMINALS) as usize;
            let next = lookup(PGOTO[k], state as i16, DEFGOTO[k]);
            self.stack.push((next as usize, id));
        }
        Some(())
    }

    fn run(mut self, p: &Parser<'_, '_>) -> Option<Vec<Location>> {
        // The same finite token stream and table can reduce repeatedly,
        // including empty productions. Bound both metadata and work.
        let steps = p.pos.checked_add(2)?.checked_mul(16)?;
        for _ in 0..steps {
            if self.cursor > p.pos && self.lookahead.is_none() && self.stack.len() == 1 {
                return Some(self.nodes);
            }
            let state = self.stack.last()?.0;
            let mut action = -*DEFACT.get(state)?;
            if PACT[state] != -130 {
                if self.lookahead.is_none() {
                    self.lookahead = Some(self.scan(p)?);
                }
                action = lookup(PACT[state], self.lookahead?.0, action);
            }
            if action > 0 {
                self.stack.push((action as usize, self.lookahead.take()?.1));
            } else if action < -1 {
                self.reduce((-action) as usize)?;
            } else {
                return None;
            }
        }
        None
    }
}

impl Parser<'_, '_> {
    /// Store the 8-by-n parseData matrix and its parallel strings on
    /// srcfile. Only explicit parse() requests incur the metadata cost.
    pub fn record_parse_data(&mut self) -> Result<(), ParseError> {
        if !self.srcrefs_active() {
            return Ok(());
        }
        let n = self
            .pos
            .checked_add(2)
            .ok_or_else(|| self.allocation_error())?;
        self.heap
            .check_allocation(n, 8 * size_of::<Location>() + 128)
            .map_err(|_| self.allocation_error())?;
        let replay = Replay {
            nodes: vec![Location::default()],
            stack: vec![(0, 0)],
            lookahead: None,
            cursor: 0,
            consumed: 0,
            eat_lines: false,
        };
        let Some(mut nodes) = replay.run(self) else {
            // A native syntax extension has no GNU production. Preserve
            // its parsed expression and source references without a
            // partial or mis-parented metadata table.
            return Ok(());
        };
        // Parents always have greater identifiers. Resolve hidden
        // productions in reverse order to avoid quadratic ancestor walks.
        let mut following: usize = 0;
        let mut comment_steps = nodes.len().saturating_mul(4);
        for i in (1..nodes.len()).rev() {
            let mut parent = nodes[i].parent;
            if parent != 0 && nodes[parent].token == 0 {
                parent = nodes[parent].parent;
            }
            if nodes[i].token == COMMENT {
                let mut owner = following;
                while owner != 0 && nodes[owner].start > nodes[i].start {
                    if comment_steps == 0 {
                        return Ok(());
                    }
                    comment_steps -= 1;
                    owner = nodes[owner].parent;
                }
                if owner != 0 && nodes[owner].end > nodes[i].start {
                    parent = owner;
                }
            } else if nodes[i].token != 0 && nodes[i].terminal {
                following = i;
            }
            nodes[i].parent = parent;
        }
        let len = nodes.iter().skip(1).filter(|r| r.token != 0).count();
        self.heap
            .check_allocation(len, 48)
            .map_err(|_| self.allocation_error())?;
        let mut data = Vec::with_capacity(8 * len);
        let mut tokens = Vec::with_capacity(len);
        let mut text = Vec::with_capacity(len);
        let mut pending = Vec::new();
        for (id, loc) in nodes
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, r)| r.token != 0)
        {
            let start = loc.start;
            let end = loc.end.saturating_sub(1);
            if loc.token == COMMENT && loc.parent == 0 {
                pending.push(data.len() + 7);
            } else if loc.parent == 0 && loc.token != COMMENT {
                for index in pending.drain(..) {
                    data[index] = -(id as i32);
                }
            }
            // LINE_DIRECTIVE shares comment ownership but carries its
            // own terminal number and empty text in the raw parseData.
            let token = if loc.token == COMMENT
                && self
                    .directives
                    .binary_search_by_key(&start, |d| d.offset)
                    .is_ok()
            {
                LINE_DIRECTIVE
            } else {
                loc.token
            };
            data.extend([
                self.pos_line[start] as i32,
                self.pos_col[start] as i32,
                self.pos_line[end] as i32,
                self.pos_col[end] as i32,
                i32::from(loc.terminal),
                i32::from(token),
                id as i32,
                loc.parent as i32,
            ]);
            let symbol = if loc.terminal {
                TRANSLATE[token as usize]
            } else {
                loc.token
            };
            tokens.push(self.interner.intern_string(NAMES[symbol as usize]));
            let raw = if loc.terminal && token != LINE_DIRECTIVE {
                self.source[start..loc.end].iter().collect::<String>()
            } else {
                String::new()
            };
            text.push(self.interner.intern_string(&raw));
        }
        let mut attrs = ValueId::NIL;
        let class = self.interner.intern_string("parseData");
        for (name, obj) in [
            ("dim", RObject::Integer(vec![8, len as i32])),
            ("tokens", RObject::String(tokens)),
            ("text", RObject::String(text)),
            ("class", RObject::String(vec![class])),
        ]
        .into_iter()
        .rev()
        {
            let attr = self.heap.alloc(obj);
            let tag = self.install_symbol(name);
            attrs = self.heap.alloc(RObject::Pairlist {
                car: attr,
                cdr: attrs,
                tag,
            });
        }
        let matrix = self.heap.alloc(RObject::Integer(data));
        let Some(slot) = self.heap.get_mut(matrix) else {
            return Err(self.allocation_error());
        };
        slot.attrib = attrs;
        let key = self.interner.intern_symbol("parseData");
        if crate::env::binding_is_locked(self.heap, self.srcfile, key) {
            return Err(ParseError::plain(
                "cannot change value of locked binding for 'parseData'".to_string(),
            ));
        }
        crate::env::define(self.heap, self.srcfile, key, matrix)
            .map_err(|_| ParseError::plain("cannot attach parse data to srcfile".to_string()))
    }
}
