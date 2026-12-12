//! Decode quoted labels into the portable engine's owned math tree.
//! Neither function heads nor their arguments are evaluated.
use super::*;
use MathExpr::{Row, Space, Text, Upright, Variable};
use r_graphics_engine::FontFace;
use r_graphics_engine::math::{MathExpr, MathStyle};

pub(super) fn label(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Result<MathExpr, EvalError> {
    Decoder {
        heap,
        interner,
        nodes: 4096,
        bytes: 16384,
    }
    .expression(value, 0, false)
}

// A quoted call can share strings, contain long pairlists or come from an
// imported object graph. Limit both traversal and the expanded text copied
// into the layout (variables produce one drawing operation per character).
struct Decoder<'a> {
    heap: &'a Heap,
    interner: &'a SymbolInterner,
    nodes: usize,
    bytes: usize,
}

const TOO_COMPLEX: EvalError = EvalError::TypeError("plotmath expression too complex");

impl Decoder<'_> {
    fn expression(
        &mut self,
        value: ValueId,
        depth: usize,
        symbol_face: bool,
    ) -> Result<MathExpr, EvalError> {
        if depth >= 48 {
            return Err(TOO_COMPLEX);
        }
        self.nodes = self.nodes.checked_sub(1).ok_or(TOO_COMPLEX)?;
        if value == ValueId::MISSING || value == ValueId::NIL {
            return Ok(Text(String::new()));
        }
        let heap = self.heap;
        let interner = self.interner;
        Ok(match heap.object(value) {
            Some(RObject::Symbol { name, .. }) => {
                let name = interner.symbol_name(*name);
                if name == "..." {
                    MathExpr::Ellipsis
                } else {
                    self.named(name, symbol_face, Variable)?
                }
            }
            Some(RObject::String(values)) if values.len() == 1 => {
                let raw = interner.string_bytes(values[0]);
                let missing = raw == b"\0NA";
                if symbol_face {
                    Text(self.symbol_text(if missing { b"NA" } else { raw })?)
                } else if missing {
                    Text("NA".into())
                } else {
                    Text(self.copy_text(interner.string_text(values[0]))?)
                }
            }
            Some(RObject::Language { car, cdr, .. }) => {
                let head = match heap.object(*car) {
                    Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name)),
                    _ => None,
                };
                let child_face = match head {
                    Some("symbol") => true,
                    Some("plain" | "bold" | "italic" | "bolditalic" | "math") => false,
                    _ => symbol_face,
                };
                let mut args = Vec::new();
                let mut cursor = *cdr;
                while cursor != ValueId::NIL {
                    let Some(RObject::Pairlist {
                        car: item,
                        cdr: tail,
                        ..
                    }) = heap.object(cursor)
                    else {
                        return Err(EvalError::TypeError("invalid plotmath arguments"));
                    };
                    // Delimiter names and strings are syntax, not rendered text.
                    let delimiter = matches!(head, Some("group" | "bgroup")) && args.len() != 1;
                    args.push(self.expression(*item, depth + 1, child_face && !delimiter)?);
                    cursor = *tail;
                }
                if let Some(name) = head {
                    call(name, args, || self.named(name, symbol_face, Text))?
                } else {
                    function(self.expression(*car, depth + 1, symbol_face)?, args)
                }
            }
            Some(RObject::Integer(values)) if values.len() == 1 => {
                Upright(if values[0] == i32::MIN {
                    "NA".into()
                } else {
                    values[0].to_string()
                })
            }
            Some(RObject::Real(values))
                if values.len() == 1 && r_core::object::is_na_real(values[0]) =>
            {
                Upright("NA".into())
            }
            Some(RObject::Real(values)) if values.len() == 1 => Upright(
                r_core::print::deparse_with_width_control(heap, interner, value, false, 500, 0),
            ),
            Some(RObject::Logical(_)) => Row(Vec::new()),
            _ => return Err(EvalError::TypeError("invalid plotmath atom")),
        })
    }
}

fn comma_list(args: Vec<MathExpr>) -> MathExpr {
    let mut row = Vec::new();
    for arg in args {
        if !row.is_empty() {
            row.push(Upright(", ".into()));
        }
        if matches!(arg, MathExpr::Ellipsis) {
            // GNU's comma list places ... on the baseline, with an
            // additional 1/15 em of space after the final dot.
            row.push(Upright("…".into()));
            row.push(Space(1. / 15.));
        } else {
            row.push(arg);
        }
    }
    Row(row)
}

fn fixed(symbol: &str) -> MathExpr {
    MathExpr::Scale(Box::new(Upright(symbol.into())), 1.25)
}

fn function(head: MathExpr, args: Vec<MathExpr>) -> MathExpr {
    Row(vec![head, fixed("("), comma_list(args), fixed(")")])
}

fn delimiter(value: MathExpr, stretchy: bool) -> Result<String, EvalError> {
    let glyph = match value {
        Text(s) => {
            return match s.as_str() {
                "." | "" => Ok(String::new()),
                // GNU group() accepts both spellings for a single vertical bar.
                "||" => Ok("|".into()),
                "(" | ")" | "[" | "]" | "{" | "}" | "|" => Ok(s),
                _ => Err(EvalError::TypeError("invalid group delimiter")),
            };
        }
        Variable(s) => match s.as_str() {
            "lceil" => "⌈",
            "rceil" => "⌉",
            "lfloor" => "⌊",
            "rfloor" => "⌋",
            "langle" => "⟨",
            "rangle" => "⟩",
            _ => return Err(EvalError::TypeError("invalid group delimiter")),
        },
        _ => return Err(EvalError::TypeError("invalid group delimiter")),
    };
    if stretchy {
        return Err(EvalError::TypeError("group is incomplete"));
    }
    Ok(glyph.into())
}

impl Decoder<'_> {
    fn copy_text(&mut self, text: &str) -> Result<String, EvalError> {
        self.bytes = self.bytes.checked_sub(text.len()).ok_or(TOO_COMPLEX)?;
        Ok(text.to_owned())
    }

    fn symbol_text(&mut self, bytes: &[u8]) -> Result<String, EvalError> {
        // Adobe Symbol is an encoding of individual bytes, including octal
        // string escapes which need not form valid UTF-8. Bound expansion
        // before allocating the portable Unicode run.
        if bytes.len() > self.bytes {
            return Err(TOO_COMPLEX);
        }
        let glyphs = bytes.iter().copied().map(adobe_symbol);
        let size = glyphs.clone().map(char::len_utf8).sum::<usize>();
        self.bytes = self.bytes.checked_sub(size).ok_or(TOO_COMPLEX)?;
        let mut result = String::with_capacity(size);
        result.extend(glyphs);
        Ok(result)
    }

    fn named(
        &mut self,
        name: &str,
        symbol_face: bool,
        ordinary: fn(String) -> MathExpr,
    ) -> Result<MathExpr, EvalError> {
        if let Some(glyph) = symbol(name) {
            Ok(Upright(self.copy_text(glyph)?))
        } else if symbol_face {
            Ok(ordinary(self.symbol_text(name.as_bytes())?))
        } else {
            Ok(ordinary(self.copy_text(name)?))
        }
    }
}

fn call(
    name: &str,
    args: Vec<MathExpr>,
    head: impl FnOnce() -> Result<MathExpr, EvalError>,
) -> Result<MathExpr, EvalError> {
    use MathExpr::{
        Accent, Atop, BGroup, DisplayOperator, Fraction, IndexedRadical, Phantom, Radical, Scripts,
        SetStyle, Style, Underline, WideAccent,
    };
    let n = args.len();
    let mut args = args.into_iter();
    let mut next = || args.next().unwrap_or_else(|| Text(String::new()));
    Ok(match name {
        "frac" | "over" => Fraction(Box::new(next()), Box::new(next())),
        "atop" => Atop(Box::new(next()), Box::new(next())),
        "sqrt" if n >= 2 => IndexedRadical {
            body: Box::new(next()),
            index: Box::new(next()),
        },
        "sqrt" => Radical(Box::new(next())),
        "[" => Scripts {
            base: Box::new(next()),
            sub: Some(Box::new(next())),
            sup: None,
        },
        "^" => {
            // Only merge a direct subscript. Chained powers retain the inner exponent.
            let (base, sub) = match next() {
                Scripts {
                    base,
                    sub,
                    sup: None,
                } => (base, sub),
                base => (Box::new(base), None),
            };
            Scripts {
                base,
                sub,
                sup: Some(Box::new(next())),
            }
        }
        "group" | "bgroup" => {
            if n != 3 {
                return Err(EvalError::TypeError("invalid group specification"));
            }
            let stretchy = name == "bgroup";
            let left = delimiter(next(), stretchy)?;
            let body = next();
            let right = delimiter(next(), stretchy)?;
            if stretchy {
                BGroup {
                    left,
                    body: Box::new(body),
                    right,
                }
            } else {
                Row(vec![fixed(&left), body, fixed(&right)])
            }
        }
        "sum" | "prod" | "integral" | "union" | "intersect" | "lim" | "liminf" | "limsup"
        | "min" | "max" | "inf" | "sup" => {
            let symbol = match name {
                "sum" => "∑",
                "prod" => "∏",
                "integral" => "∫",
                "union" => "∪",
                "intersect" => "∩",
                _ => name,
            };
            DisplayOperator {
                symbol: symbol.into(),
                body: Box::new(next()),
                sub: args.next().map(Box::new),
                sup: args.next().map(Box::new),
            }
        }
        "hat" | "tilde" | "dot" | "ring" | "bar" => {
            if name != "bar" && n != 1 {
                return Err(EvalError::TypeError("invalid accent"));
            }
            let mark = match name {
                "hat" => "^",
                "tilde" => "~",
                "dot" => "⋅",
                "ring" => "°",
                _ => "¯",
            };
            Accent(Box::new(next()), mark.into())
        }
        "widehat" | "widetilde" => WideAccent(
            Box::new(next()),
            if name == "widehat" { "hat" } else { "tilde" }.into(),
        ),
        "underline" => Underline(Box::new(next())),
        "phantom" => Phantom(Box::new(next())),
        "symbol" | "bold" | "italic" | "bolditalic" | "plain" | "math" => {
            let face = match name {
                "bold" => FontFace::Bold,
                "italic" | "math" => FontFace::Italic,
                "bolditalic" => FontFace::BoldItalic,
                _ => FontFace::Plain,
            };
            Style(Box::new(next()), face)
        }
        "displaystyle" | "textstyle" | "scriptstyle" | "scriptscriptstyle" => {
            let style = match name {
                "displaystyle" => MathStyle::Display,
                "textstyle" => MathStyle::Text,
                "scriptstyle" => MathStyle::Script,
                _ => MathStyle::ScriptScript,
            };
            SetStyle(Box::new(next()), style)
        }
        "{" => next(),
        "(" => Row(vec![fixed("("), next(), fixed(")")]),
        "paste" | "*" => Row(args.collect()),
        "/" => Row(vec![next(), MathExpr::Slash, next()]),
        "list" => comma_list(args.collect()),
        "~" if n == 1 => Row(vec![Upright(" ".into()), next()]),
        "~" => Row(vec![next(), Upright(" ".into()), next()]),
        _ => {
            let Some((glyph, gap)) = operator(name) else {
                return Ok(function(head()?, args.collect()));
            };
            let mark = if name == "%~%" {
                Text(glyph.into())
            } else {
                Upright(glyph.into())
            };
            if n == 1 {
                Row(vec![mark, Space(1. / 6.), next()])
            } else {
                Row(vec![next(), Space(gap), mark, Space(gap), next()])
            }
        }
    })
}

// Adobe Symbol byte positions from r-graphics-engine/assets/afm/Symbol.afm,
// expressed in Unicode for the portable font. Rows are indexed by high
// nibble. Undefined slots have no portable ink and use the replacement glyph.
fn adobe_symbol(byte: u8) -> char {
    const ROWS: [&str; 16] = [
        "",
        "",
        " !∀#∃%&∋()∗+,−./",
        "0123456789:;<=>?",
        "≅ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟ",
        "ΠΘΡΣΤΥςΩΞΨΖ[∴]⊥_",
        "⎯αβχδεφγηιϕκλμνο",
        "πθρστυϖωξψζ{|}∼",
        "",
        "",
        "€ϒ′≤⁄∞ƒ♣♦♥♠↔←↑→↓",
        "°±″≥×∝∂•÷≠≡≈…⏐⎯↵",
        "ℵℑℜ℘⊗⊕∅∩∪⊃⊇⊄⊂⊆∈∉",
        "∠∇®©™∏√⋅¬∧∨⇔⇐⇑⇒⇓",
        "◊⟨®©™∑⎛⎜⎝⎡⎢⎣⎧⎨⎩⎪",
        "�⟩∫⌠⎮⌡⎞⎟⎠⎤⎥⎦⎫⎬⎭",
    ];
    ROWS[usize::from(byte >> 4)]
        .chars()
        .nth(usize::from(byte & 15))
        .unwrap_or(char::REPLACEMENT_CHARACTER)
}

fn operator(name: &str) -> Option<(&str, f32)> {
    let glyph = match name {
        "+" | "!" | ":" | "<" | ">" => name,
        "-" => "−",
        "==" => "=",
        "!=" => "≠",
        "<=" => "≤",
        ">=" => "≥",
        "%+-%" => "±",
        "%*%" => "×",
        "%/%" => "÷",
        "%in%" => "∈",
        "%notin%" => "∉",
        "%=~%" => "≅",
        "%==%" => "≡",
        "%~~%" => "≈",
        "%prop%" => "∝",
        "%~%" => "~",
        "%<->%" => "↔",
        "%<-%" => "←",
        "%up%" => "↑",
        "%->%" => "→",
        "%down%" => "↓",
        "%<=>%" => "⇔",
        "%<=%" => "⇐",
        "%dblup%" => "⇑",
        "%=>%" => "⇒",
        "%dbldown%" => "⇓",
        "%supset%" => "⊃",
        "%supseteq%" => "⊇",
        "%notsubset%" => "⊄",
        "%subset%" => "⊂",
        "%subseteq%" => "⊆",
        "%intersection%" => "∩",
        "%union%" => "∪",
        "%.%" => "⋅",

        _ => return None,
    };
    // Medium skips flank binary operators, thick skips flank relations.
    let gap = match name {
        "+" | "-" | ":" | "%+-%" | "%*%" | "%/%" | "%intersection%" | "%union%" | "%.%" => 2. / 9.,
        _ => 5. / 18.,
    };
    Some((glyph, gap))
}

// Only GNU plotmath's symbolic names select a glyph. The full list of
// Adobe Symbol AFM names includes ordinary identifiers such as union.
fn symbol(name: &str) -> Option<&'static str> {
    Some(match name {
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "epsilon" => "ε",
        "zeta" => "ζ",
        "eta" => "η",
        "theta" => "θ",
        "iota" => "ι",
        "kappa" => "κ",
        "lambda" => "λ",
        "mu" => "μ",
        "nu" => "ν",
        "xi" => "ξ",
        "omicron" => "ο",
        "pi" => "π",
        "rho" => "ρ",
        "sigma" => "σ",
        "tau" => "τ",
        "upsilon" => "υ",
        "phi" => "φ",
        "chi" => "χ",
        "psi" => "ψ",
        "omega" => "ω",
        "Alpha" => "Α",
        "Beta" => "Β",
        "Epsilon" => "Ε",
        "Zeta" => "Ζ",
        "Eta" => "Η",
        "Iota" => "Ι",
        "Kappa" => "Κ",
        "Mu" => "Μ",
        "Nu" => "Ν",
        "Omicron" => "Ο",
        "Rho" => "Ρ",
        "Tau" => "Τ",
        "Chi" => "Χ",
        "Upsilon1" => "ϒ",
        "Gamma" => "Γ",
        "Delta" => "Δ",
        "Theta" => "Θ",
        "Lambda" => "Λ",
        "Xi" => "Ξ",
        "Pi" => "Π",
        "Sigma" => "Σ",
        "Upsilon" => "Υ",
        "Phi" => "Φ",
        "Psi" => "Ψ",
        "Omega" => "Ω",
        "infinity" => "∞",
        "partialdiff" => "∂",
        "nabla" => "∇",
        "degree" => "°",
        "omega1" => "ϖ",
        "ldots" => "…",
        "cdots" => "⋯",
        "theta1" | "vartheta" => "ϑ",
        "phi1" | "varphi" => "ϕ",
        "sigma1" | "varsigma" | "stigma" => "ς",
        "aleph" => "ℵ",
        "minute" => "′",
        "second" => "″",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use r_graphics_engine::{DrawOperation, PlotParameters, Point, Scene};

    fn decode(source: &str) -> Result<MathExpr, EvalError> {
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        let expr =
            r_core::parser::parse_native_expressions(source, &mut heap, &mut names).unwrap()[0];
        label(&heap, &names, expr)
    }

    #[test]
    fn decoded_expressions_match_gnu_r_same_font_metrics() {
        let corpus = [
            ("alpha", "alpha"),
            ("bold", "bold(x)"),
            ("italic", "italic(x)"),
            ("phantom", "phantom(x)"),
            ("hat", "hat(x)"),
            ("tilde", "tilde(x)"),
            ("dot", "dot(x)"),
            ("ring", "ring(x)"),
            ("nested", "frac(1, frac(x, y))"),
            ("fraction", "frac(alpha[1]^2, sqrt(beta))"),
            ("radical", "sqrt(x)"),
            ("delimiters", "bgroup(\"(\", alpha[1]^2, \")\")"),
            ("sum", "sum(i == 1, n, i^2)"),
            ("integral", "integral(f(x) * dx)"),
        ];
        let expected: Vec<_> = include_str!("../../../../scripts/plotmath_font_oracle.expected")
            .lines()
            .filter(|line| !line.starts_with('#') && !line.is_empty())
            .collect();
        assert_eq!(expected.len(), corpus.len() * 3);
        for expected in expected {
            let columns: Vec<_> = expected.split_whitespace().collect();
            let name = columns[0];
            let expression = corpus.iter().find(|(key, _)| *key == name).unwrap().1;
            let size: f32 = columns[1].parse().unwrap();
            let width: f32 = columns[2].parse().unwrap();
            let height: f32 = columns[3].parse().unwrap();

            let layout = decode(expression).unwrap().layout(
                &Scene::new(300, 200),
                &PlotParameters {
                    font_size: size,
                    ..Default::default()
                },
            );
            let (w, h) = (layout.width, layout.ascent + layout.descent);
            assert!(
                (w - width * 72.).abs() < 0.00002,
                "{name} width: {w} != {}",
                width * 72.
            );
            assert!(
                (h - height * 72.).abs() < 0.00002,
                "{name} height: {h} != {}",
                height * 72.
            );
        }
    }
    #[test]
    fn expression_labels_emit_styled_glyphs_and_rules_not_r_source() {
        let mut scene = Scene::new(300, 200);
        let params = PlotParameters {
            font_size: 20.,
            text_angle: 30.,
            ..Default::default()
        };
        let expr = decode("paste(widehat(bolditalic(x)), widetilde(y), sum(alpha[i]^2,i==1,n), z %subseteq% B, a %<=>% b)").unwrap();
        let layout = expr.layout(&scene, &params);
        assert!(layout.width > 0. && layout.ascent > 0. && layout.descent > 0.);
        layout.draw(&mut scene, Point { x: 10., y: 10. }, &params);
        let mut glyphs = Vec::new();
        let mut rules = 0;
        for op in scene.operations() {
            match op {
                DrawOperation::Text {
                    text,
                    position,
                    params,
                } => {
                    assert!(position.x.is_finite() && position.y.is_finite());
                    assert_eq!(params.text_angle, 30.);
                    if text == "x" {
                        assert_eq!(params.font_face, FontFace::BoldItalic);
                    }
                    glyphs.push(text.as_str());
                }
                DrawOperation::Path(_) => rules += 1,
                _ => {}
            }
        }
        for glyph in ["x", "y", "∑", "α", "i", "2", "=", "⊆", "⇔"] {
            assert!(glyphs.contains(&glyph), "{glyphs:?} missing {glyph}");
        }
        assert_eq!(rules, 3);
    }

    #[test]
    fn explicit_styles_reset_script_levels_and_preserve_local_scope() {
        let scene = Scene::new(200, 100);
        let params = PlotParameters {
            font_size: 20.,
            ..Default::default()
        };
        let width = |source| decode(source).unwrap().layout(&scene, &params).width;
        assert_eq!(width("scriptstyle(displaystyle(x))"), width("x"));
        assert!(width("scriptscriptstyle(x)") < width("scriptstyle(x)"));
        assert!(width("scriptstyle(x)") < width("textstyle(x)"));
        assert!(width("sqrt(x, 12345)") > width("sqrt(x)"));
        assert_eq!(
            width(r#"bgroup("||",atop(x,y),"||")"#),
            width(r#"bgroup("|",atop(x,y),"|")"#)
        );
        assert_eq!(width(r#"group("||",x,"||")"#), width(r#"group("|",x,"|")"#));
        assert!(decode("bar()").is_ok());
        assert_eq!(decode("omega1").unwrap(), Upright("ϖ".into()));
        for name in ["union", "diamond", "arrowboth", "emptyset"] {
            assert_eq!(decode(name).unwrap(), Variable(name.into()));
        }
        assert_eq!(width("phantom(x)"), width("x"));
        assert_eq!(width("x * y"), width("paste(x,y)"));
        assert!(width("x ~~ y") > width("x ~ y"));
        assert!(width("prod(plain(P)(X==x),x)") > width("x"));
    }

    #[test]
    fn malformed_groups_and_accents_are_rejected_before_drawing() {
        for (source, expected) in [
            ("group(x)", "invalid group specification"),
            (r#"group("lceil",x,"rceil")"#, "invalid group delimiter"),
            (r#"group("?",x,"]")"#, "invalid group delimiter"),
            ("bgroup(lfloor,x,rfloor)", "group is incomplete"),
            ("hat()", "invalid accent"),
        ] {
            assert!(matches!(decode(source), Err(EvalError::TypeError(msg)) if msg==expected));
        }
    }

    fn glyphs(source: &str) -> Vec<(String, FontFace)> {
        let mut scene = Scene::new(300, 200);
        let params = PlotParameters {
            font_size: 16.,
            ..Default::default()
        };
        let layout = decode(source).unwrap().layout(&scene, &params);
        layout.draw(&mut scene, Point { x: 0., y: 0. }, &params);
        scene
            .operations()
            .iter()
            .filter_map(|op| match op {
                DrawOperation::Text { text, params, .. } => Some((text.clone(), params.font_face)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn symbol_face_is_byte_encoded_and_lexically_scoped() {
        // GNU pdf(compress=FALSE) uses Symbol byte runs "abc", a5, "x"
        // and "z", switching to Helvetica for the explicit plain(y).
        use FontFace::{Bold, Italic, Plain};
        assert_eq!(
            glyphs(r#"paste(symbol("abc"),symbol("\245"),symbol(paste(x,plain(y),z)),x)"#),
            [
                ("αβχ".into(), Plain),
                ("∞".into(), Plain),
                ("ξ".into(), Plain),
                ("y".into(), Plain),
                ("ζ".into(), Plain),
                ("x".into(), Plain)
            ]
        );
        assert_eq!(
            glyphs("symbol(bold(x)+y)"),
            [("x".into(), Bold), ("+".into(), Plain), ("ψ".into(), Plain)]
        );
        assert_eq!(glyphs("italic(symbol(alpha))"), [("α".into(), Plain)]);
        assert_eq!(
            glyphs("math(x2)"),
            [("x".into(), Italic), ("2".into(), Plain)]
        );
        assert_eq!(glyphs("symbol(f(x))"), glyphs("phi(xi)"));
        assert_eq!(
            glyphs("symbol(group(lceil,x,rceil))"),
            glyphs("group(lceil,xi,rceil)")
        );
        assert!(glyphs("paste(TRUE,FALSE,NA)").is_empty());
    }

    #[test]
    fn operators_and_dots_follow_their_expression_context() {
        use FontFace::Plain;
        assert_eq!(glyphs("!x"), [("!".into(), Plain), ("x".into(), Plain)]);
        assert_eq!(glyphs("x/y"), [("x".into(), Plain), ("y".into(), Plain)]);
        assert_eq!(glyphs("stigma"), glyphs("sigma1"));
        assert_eq!(glyphs(r#"symbol("\042")"#), [("∀".into(), Plain)]);
        assert_eq!(glyphs("symbol(m)"), glyphs("mu"));
        assert_eq!(glyphs("paste(x,...,y)"), glyphs("paste(x,cdots,y)"));
        assert_eq!(glyphs("list(x,...,y)"), glyphs("list(x,ldots,y)"));
        assert_eq!(glyphs("f(x,...,y)"), glyphs("f(x,ldots,y)"));
        let scene = Scene::new(300, 200);
        let params = PlotParameters {
            font_size: 12.,
            ..Default::default()
        };
        let width = |source| decode(source).unwrap().layout(&scene, &params).width;
        assert!(width("list(...)") > width("list(ldots)"));
        assert!(width("x/y") > width("x*y"));
    }

    #[test]
    fn symbol_encoding_covers_assigned_adobe_byte_positions() {
        for byte in (32..=126).chain(160..=254).filter(|b| *b != 240) {
            assert_ne!(
                adobe_symbol(byte),
                char::REPLACEMENT_CHARACTER,
                "byte {byte}"
            );
        }
        for (byte, glyph) in [
            (34, '∀'),
            (74, 'ϑ'),
            (86, 'ς'),
            (106, 'ϕ'),
            (118, 'ϖ'),
            (165, '∞'),
            (229, '∑'),
            (242, '∫'),
        ] {
            assert_eq!(adobe_symbol(byte), glyph);
        }
    }

    #[test]
    fn expanded_text_depth_and_pairlists_are_bounded() {
        for source in [
            format!("'{}'", "a".repeat(16385)),
            format!("symbol('{}')", "a".repeat(8193)),
        ] {
            assert!(matches!(
                decode(&source),
                Err(EvalError::TypeError("plotmath expression too complex"))
            ));
        }

        // Construct the same calls without depending on the parser's
        // platform- and build-dependent thread stack budget.
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        let [x, hat, paste] = ["x", "hat", "paste"].map(|name| {
            heap.alloc(RObject::Symbol {
                name: names.intern_symbol(name),
                value: ValueId::NIL,
                internal: ValueId::NIL,
            })
        });
        let mut call = |car, args: &[ValueId]| {
            let cdr = crate::par::graphics_call_args(&mut heap, &mut names, args, &[]);
            heap.alloc(RObject::Language {
                car,
                cdr,
                tag: ValueId::NIL,
            })
        };
        let nested = (0..48).fold(x, |arg, _| call(hat, &[arg]));
        let wide = call(paste, &vec![x; 4096]);
        for expr in [nested, wide] {
            assert!(matches!(
                label(&heap, &names, expr),
                Err(EvalError::TypeError("plotmath expression too complex"))
            ));
        }
    }
}
