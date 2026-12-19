//! Native R parser producing new-world heap objects directly.
//!
//! Recursive-descent parser mirroring the legacy SEXP parser's grammar
//! exactly — same precedence, same newline-`else` semantics, same upstream
//! error rendering — but allocating parse trees straight into the
//! generational `Heap` as `Language`/`Pairlist`/`Symbol` objects, the very
//! shapes the bridge importer pins and the evaluator consumes.

mod blocks;
mod control;
mod core;
mod data;
mod directives;
mod expr;
mod lexer;
mod postfix;
mod primary;
mod support;

pub use lexer::{Lexer, Token};
pub use support::{PARSE_CONTEXT_WINDOW, is_special_rhs_function, pipebind_enabled, token_display};

use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::RObject;

/// A parse failure rendered in upstream's exact shape.
#[derive(Debug, Clone)]
pub struct ParseError(pub String, pub Option<ParseCondition>);

/// Parser-owned condition data preserved until parse() can signal it in R.
/// The call is an expression in the same session heap, never reparsed text.
#[derive(Debug, Clone)]
pub struct ParseCondition {
    pub filename: String,
    pub value: ParseValue,
    pub subclass: &'static str,
    pub call: ValueId,
    pub line: usize,
    pub column: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ParseValue {
    Name(crate::intern::InternedStr),
    Null,
    Character(char),
    Integer(i32),
}

impl ParseError {
    /// The interactive reader needs another line only for an unfinished
    /// construct. An offending source excerpt can contain either phrase.
    pub fn is_incomplete(&self) -> bool {
        self.0 == "unexpected end of input" || self.0.starts_with("unexpected INCOMPLETE_STRING")
    }

    fn plain(message: String) -> Self {
        Self(message, None)
    }
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

// ---------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------

pub struct Parser<'h, 'i> {
    tokens: Vec<Token>,
    /// Half-open char span `[start, end)` of each token in `source`,
    /// parallel to `tokens`. Used to render upstream-style parse errors
    /// (`unexpected ')' in "<context>"`); the EOF token has an empty span.
    spans: Vec<(usize, usize)>,
    /// The parsed source as chars, for slicing token context windows.
    source: Vec<char>,
    pos: usize,
    heap: &'h mut Heap,
    interner: &'i mut SymbolInterner,
    /// The shared node representing the pipe placeholder `_`.
    ///
    /// Upstream represents the placeholder as a distinguished string, so it
    /// prints as `"_"` in error messages and can be spotted by identity in
    /// the post-parse scan. One node per parser keeps identity comparisons
    /// valid while user `"_"` string literals remain distinct objects.
    placeholder: ValueId,
    /// Whether the lexer produced any `=>` (PIPEBIND) token. gram.y's
    /// `HavePipeBind`: it arms the post-parse "invalid use of pipe bind
    /// symbol" scan so inputs without `=>` skip it entirely.
    have_pipebind: bool,
    /// Newline before an infix operator continues only inside `(` / `[`.
    inside_nest: Vec<bool>,
    /// Token index of the innermost unclosed `(`/`[`/`{` opener at each
    /// position.
    group_opener: Vec<Option<usize>>,
    /// Newline-crossing `else` attaches only inside a group.
    token_literal_warnings: Vec<(usize, String)>,
    /// The srcfile environment srcrefs point at when metadata is active —
    /// NIL parsing without positions exactly as keep.source=FALSE.
    pub(crate) srcfile: ValueId,
    /// File inputs count lines as readLines arranges — no extra line
    /// from a final terminator, unlike parse(text=)'s raw string.
    pub(crate) is_file_input: bool,
    /// Explicit parse() reports numbered source lines even without srcrefs.
    diagnostic_filename: Option<String>,
    /// Entries are ordered by physical input line. The original srcfile
    /// remains the owner of the input lines and parseData.
    directives: Vec<directives::Directive>,
    /// 1-based physical line at each char index, len+1 entries.
    pub(crate) pos_line: Vec<usize>,
    /// 1-based byte-in-line (UTF-8 units) at each char index.
    pub(crate) pos_byte: Vec<usize>,
    /// 1-based display column at each char index — tabs advancing the
    /// cursor to the next multiple of 8 exactly as gram.c's xxgetc.
    pub(crate) pos_col: Vec<usize>,
    /// The parser's own stack-watermark baseline for top-level parses —
    /// zero until the first guard check, exactly as the evaluator's
    /// baseline arranges. Parses nested inside evaluation measure against
    /// the evaluation's baseline instead.
    pub(crate) stack_base: usize,
    pub(crate) context_depth: usize,
}

/// Parse R source into top-level expressions as new-world heap objects —
/// the entry point the runtime surface uses once the SEXP parser retires.
pub fn parse_native_expressions(
    input: &str,
    heap: &mut Heap,
    interner: &mut SymbolInterner,
) -> Result<Vec<ValueId>, ParseError> {
    let mut parser = Parser::new(input, heap, interner);
    parser.parse_top_level_expressions()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_source_symbols_share_one_live_node() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let parsed = parse_native_expressions("x + x", &mut heap, &mut interner)
            .expect("simple infix parse");
        let Some(RObject::Language { cdr, .. }) = heap.object(parsed[0]) else {
            panic!("expected infix language node");
        };
        let Some(RObject::Pairlist {
            car: first,
            cdr: rest,
            ..
        }) = heap.object(*cdr)
        else {
            panic!("expected first argument cell");
        };
        let Some(RObject::Pairlist { car: second, .. }) = heap.object(*rest) else {
            panic!("expected second argument cell");
        };
        assert!(matches!(heap.object(*first), Some(RObject::Symbol { .. })));
        assert_eq!(first, second);
    }

    #[test]
    fn prefix_unary_operators_follow_gnu_precedence_in_any_operand_position() {
        fn sexpr(heap: &Heap, names: &SymbolInterner, id: ValueId) -> String {
            match heap.object(id) {
                Some(RObject::Symbol { name, .. }) => names.symbol_name(*name).to_string(),
                Some(RObject::Real(v)) => format!("{}", v[0]),
                Some(RObject::Language { car, cdr, .. }) => {
                    let mut out = format!("({}", sexpr(heap, names, *car));
                    let mut cur = *cdr;
                    while let Some(RObject::Pairlist { car, cdr, .. }) = heap.object(cur) {
                        out.push(' ');
                        out.push_str(&sexpr(heap, names, *car));
                        cur = *cdr;
                    }
                    out.push(')');
                    out
                }
                other => panic!("unexpected parsed node: {other:?}"),
            }
        }

        let cases = [
            ("~+-!?x", "(~ (+ (- (! (? x)))))"),
            ("a + ?b + c", "(+ a (? (+ b c)))"),
            ("a + ?b ? c", "(? (+ a (? b)) c)"),
            ("a + ~b & c", "(+ a (~ (& b c)))"),
            ("a + !b | c", "(| (+ a (! b)) c)"),
            ("a + !b == c", "(+ a (! (== b c)))"),
            ("a == !b == c", "(== a (! (== b c)))"),
            ("2^?a", "(^ 2 (? a))"),
            ("-\n1", "(- 1)"),
        ];
        for (source, expected) in cases {
            let mut heap = Heap::new();
            let mut interner = SymbolInterner::new();
            let parsed = parse_native_expressions(source, &mut heap, &mut interner)
                .unwrap_or_else(|e| panic!("failed to parse `{source}`: {e:?}"));
            assert_eq!(parsed.len(), 1);
            assert_eq!(
                sexpr(&heap, &interner, parsed[0]),
                expected,
                "mismatch for `{source}`"
            );
        }
    }
}
