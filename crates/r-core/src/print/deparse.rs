//! Source reconstruction for language objects and attributed values — GNU's
//! deparse lattice.

use crate::eval::EvalError;
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::{InternedStr, SymbolInterner};
use crate::object::RObject;
use std::cell::Cell;

use super::number::format_real_scalar_with_scipen;

/// GNU's deparse control bit lattice exactly as Defn.h arranges — the
/// integer .deparseOpts(control) computes, each bit governing one
/// rendering decision inside vector2buff/attr1.
pub const KEEPINTEGER: u32 = 1;
pub const QUOTEEXPRESSIONS: u32 = 2;
pub const SHOWATTRIBUTES: u32 = 4;
pub const USESOURCE: u32 = 8;
pub const WARNINCOMPLETE: u32 = 16;
pub const DELAYPROMISES: u32 = 32;
pub const KEEPNA: u32 = 64;
pub const S_COMPAT: u32 = 128;
pub const HEXNUMERIC: u32 = 256;
pub const DIGITS17: u32 = 512;
pub const NICE_NAMES: u32 = 1024;

/// The control the public deparse()/dput() defaults arrange —
/// keepNA + keepInteger + niceNames + showAttributes exactly as the
/// formals pin. Every rendering entry that never threads an explicit
/// control reads this default.
pub const DEFAULT_DEPARSE_OPTS: u32 = KEEPINTEGER | SHOWATTRIBUTES | KEEPNA | NICE_NAMES;

// The heap is immutably borrowed for the entire walk. Each ancestor lives
// in its own Rust stack frame and expires before a sibling is visited.
// ValueId includes the generation, so no pointer or global registry is
// needed. The S4 payload may visit the same value once with skip_s4 set.
struct Ancestor<'a> {
    value: ValueId,
    skip_s4: bool,
    parent: Option<&'a Ancestor<'a>>,
}

impl Ancestor<'_> {
    fn repeats(&self) -> bool {
        let mut cursor = self.parent;
        while let Some(entry) = cursor {
            if entry.value == self.value && entry.skip_s4 == self.skip_s4 {
                return true;
            }
            cursor = entry.parent;
        }
        false
    }
}

/// The immutable state one deparse walk threads through its recursion —
/// the control bitmap exactly as deparse.c's LocalParseData opts arranges,
/// plus the scoped layout counters. The counters copy downward rather than
/// mutating in place: every child frame receives the section it belongs to,
/// so no shared cell can leak state across entries or hosts.
#[derive(Clone, Copy)]
struct DeparseCtx<'a> {
    ancestors: Option<&'a Ancestor<'a>>,
    failure: &'a Cell<Option<&'static str>>,
    retained: &'a Cell<usize>,
    stack_base: usize,
    backtick: bool,
    control: u32,
    incurly: u32,
    inlist: u32,
    skip_s4: bool,
    left_operand: bool,
}

impl<'a> DeparseCtx<'a> {
    fn new(
        control: u32,
        failure: &'a Cell<Option<&'static str>>,
        retained: &'a Cell<usize>,
    ) -> Self {
        DeparseCtx {
            ancestors: None,
            failure,
            retained,
            stack_base: crate::eval::stack_watermark(),
            backtick: true,
            control,
            incurly: 0,
            inlist: 0,
            skip_s4: false,
            left_operand: false,
        }
    }

    // Sibling renderings stay live until their parent assembles its
    // result. Account them once, including repeated edges in a shared DAG.
    fn fits(self, heap: &Heap, more: usize) -> bool {
        if self.failure.get().is_some() {
            return false;
        }
        if let Err(EvalError::TypeError(reason)) =
            heap.check_allocation(self.retained.get().saturating_add(more), 1)
        {
            self.failure.set(Some(reason));
            return false;
        }
        true
    }

    fn hold(self, heap: &Heap, bytes: usize) -> bool {
        if !self.fits(heap, bytes) {
            return false;
        }
        self.retained.set(self.retained.get().saturating_add(bytes));
        true
    }

    // The recursive ancestor stack sees car edges, but never the cdr
    // spine. Check that spine without collecting IDs or reading any lazy
    // elements. An improper tail ends the same prefix as the renderer.
    fn spine_len(self, heap: &Heap, start: ValueId) -> usize {
        let mut count: usize = 0;
        let mut slow = start;
        let mut fast = start;
        while let Some(RObject::Pairlist { cdr, .. }) = heap.object(fast) {
            count += 1;
            fast = *cdr;
            if count.is_multiple_of(2) {
                let Some(RObject::Pairlist { cdr, .. }) = heap.object(slow) else {
                    break;
                };
                slow = *cdr;
            }
            if fast == slow {
                self.failure.set(Some("cannot deparse a cyclic object"));
                return 0;
            }
        }
        count
    }

    fn enter(self, heap: &Heap, mut value: ValueId) -> Option<(Ancestor<'a>, usize)> {
        if self.failure.get().is_some() {
            return None;
        }
        // Use the active evaluator's budget when available. Standalone walks
        // measure from their own entry, even without host stack bounds.
        let evaluating = heap.limits.eval_depth > 0 && heap.limits.eval_stack_base != 0;
        let (base, budget) = if evaluating {
            (
                heap.limits.eval_stack_base,
                crate::eval::effective_stack_budget(heap),
            )
        } else {
            // An earlier evaluation may have measured a different thread.
            (
                self.stack_base,
                heap.limits
                    .eval_stack_budget
                    .unwrap_or(crate::eval::DEFAULT_EVAL_STACK_BUDGET),
            )
        };
        let here = crate::eval::stack_watermark();
        let needed = base.abs_diff(here).saturating_add(DEPARSE_STACK_RESERVE);
        let remaining = stacker::remaining_stack();
        // stacker 0.1.25 has no bounds on Android or wasm32. Keep its
        // unmeasured default within the portable release budget even with
        // larger debug frames. Android embedders can supply a known budget.
        let unmeasured = remaining.is_none()
            && (cfg!(target_arch = "wasm32")
                || (cfg!(target_os = "android") && heap.limits.eval_stack_budget.is_none()));
        if needed > budget
            || (unmeasured && needed > 384 * 1024)
            || remaining
                .is_some_and(|n| n < DEPARSE_STACK_RESERVE + crate::eval::EVAL_STACK_THREAD_MARGIN)
        {
            self.failure.set(Some("deparse nesting too deep"));
            return None;
        }

        // Plain singleton lists add only a list(...) wrapper. Follow this
        // deterministic path iteratively. A longer run than the live heap
        // must repeat, and any cycle leaving the run must revisit its end.
        let mut wrappers = 0;
        while let Some(slot) = heap.get(value) {
            if slot.attrib != ValueId::NIL || slot.flags.s4 {
                break;
            }
            let RObject::List(items) = &slot.body else {
                break;
            };
            let [child] = items.as_slice() else { break };
            wrappers += 1;
            if *child == value || wrappers > heap.live_object_count() {
                self.failure.set(Some("cannot deparse a cyclic object"));
                return None;
            }
            value = *child;
        }
        let entry = Ancestor {
            value,
            skip_s4: self.skip_s4,
            parent: self.ancestors,
        };
        if entry.repeats() {
            self.failure.set(Some("cannot deparse a cyclic object"));
            return None;
        }
        Some((entry, wrappers))
    }

    fn symbol(self, text: &str) -> String {
        if self.control & S_COMPAT != 0 && !is_syntactic_name(text) {
            deparse_quoted_string(text)
        } else if self.backtick {
            deparse_name(text)
        } else {
            text.to_owned()
        }
    }

    fn tag(self, text: &str) -> String {
        if self.backtick || is_syntactic_name(text) {
            deparse_name(text)
        } else {
            deparse_quoted_string(text)
        }
    }

    fn without_skip_s4(mut self) -> Self {
        self.skip_s4 = false;
        self
    }

    fn enter_curly(mut self) -> Self {
        self.incurly = self.incurly.saturating_add(1);
        self
    }

    fn enter_inlist(mut self) -> Self {
        self.inlist = self.inlist.saturating_add(1);
        self
    }

    fn inside_curly(self) -> bool {
        self.incurly > 0
    }

    fn inside_inlist(self) -> bool {
        self.inlist > 0
    }
}

/// Structural layout markers embedded in the flat rendering exactly as
/// deparse.c's writeline/indent state machine arranges. They never
/// survive into the emitted text: the width-cut post-processor expands
/// them into newlines and indentation while tracking the same len/indent
/// counter GNU threads through one pass. Control bytes never appear in
/// deparsed content — string literals escape them — so the markers are
/// unambiguous in the flat stream.
const LAYOUT_INC: char = '\u{1}';
const LAYOUT_DEC: char = '\u{2}';
const LAYOUT_NL: char = '\u{3}';
// Binary-expression frames are deliberately distinct: unlike braces and
// calls they do not indent the expression's first line, but once their
// operator breaks the width the continuation gains one level until the
// frame closes, exactly as binop2buff's lazy indentation arranges.
const LAYOUT_BIN_INC: char = '\u{4}';
const LAYOUT_BIN_DEC: char = '\u{5}';
// Atomic vector constructors need vector2buff's unincremented width-break
// frame, unlike a language call to c(), which is an ordinary args2buff
// frame. The marker sits between the constructor name and its parenthesis
// in the flat stream and never reaches emitted text.
const LAYOUT_ATOMIC_C: char = '\u{6}';
// Spaced PP_BINARY operators carry their width decision structurally at
// the operator's tail. The flat text alone cannot distinguish that infix
// position from a call argument's `tag =` separator — both spell as a
// spaced equals — so the scanner must never recover operatorhood lexically.
const LAYOUT_BIN_OP: char = '\u{7}';
// Pairlist constructors (`as.pairlist(alist(...))` / `pairlist(...)`) do not
// break at their own argument commas in GNU's deparse.c, unlike language calls
// to `alist(...)` or `pairlist(...)`.
const LAYOUT_NO_BREAK: char = '\u{8}';
// vec2buff checks the width before the first list or expression element.
// A language call with the same spelling is an args2buff frame instead.
const LAYOUT_FIRST_ELEMENT: char = '\u{e}';
/// GNU writes non-syntactic list labels verbatim, even embedded quotes.
/// Protect their punctuation from the layout pass without changing its width.
const LAYOUT_LITERAL: char = '\u{f}';

// GNU deparse.c::vector2buff honors the scientific penalty for ordinary
// numbers but always uses "." for the decimal point in R source. Read it
// once per numeric vector, including nested and named vectors.
fn deparse_scipen(heap: &Heap) -> i32 {
    heap.eval
        .options
        .iter()
        .find(|(name, _)| name == "scipen")
        .and_then(|(_, value)| match heap.object(*value) {
            Some(RObject::Integer(v)) => v.first().copied(),
            Some(RObject::Real(v)) => v
                .first()
                .copied()
                .filter(|x| x.is_finite())
                .map(|x| x as i32),
            _ => None,
        })
        .filter(|&x| x != crate::object::NA_INTEGER)
        .unwrap_or(0)
}

/// The control-aware real formatter: finite values render through %a
/// for hexNumeric and %.17g for digits17 exactly as vector2buff arranges,
/// non-finite values falling to the ordinary encoding either way.
fn deparse_real_opts(v: f64, opts: u32, scipen: i32) -> String {
    if v.is_finite() {
        if opts & HEXNUMERIC != 0 {
            return format_hex_float(v);
        }
        if opts & DIGITS17 != 0 {
            return format_g17(v);
        }
    }
    format_real_scalar_with_scipen(v, 15, scipen)
}

/// C99's %a hex-float rendering exactly as glibc arranges — 0x1.8p+0 for
/// 1.5: the leading hex digit one for normal values, thirteen hex digits
/// of trailing precision with trailing zeros trimmed, the binary exponent
/// decimal after p.
fn format_hex_float(v: f64) -> String {
    if v == 0.0 {
        return if v.is_sign_negative() {
            "-0x0p+0".to_string()
        } else {
            "0x0p+0".to_string()
        };
    }
    let bits = v.to_bits();
    let sign = if bits >> 63 != 0 { "-" } else { "" };
    let exp_bits = ((bits >> 52) & 0x7ff) as i64;
    let mantissa = bits & ((1u64 << 52) - 1);
    let (lead, exponent, fraction) = if exp_bits == 0 {
        // Subnormal: leading digit zero, exponent -1022 exactly as %a arranges.
        (0u64, -1022i64, mantissa)
    } else {
        (1u64, exp_bits - 1023, mantissa)
    };
    // The thirteen hex digits of the 52-bit fraction, trailing zeros
    // trimmed exactly as the default %a precision arranges.
    let mut digits = String::new();
    for shift in (0..13).rev() {
        let nibble = (fraction >> (shift * 4)) & 0xf;
        digits.push(char::from_digit(nibble as u32, 16).unwrap());
    }
    let trimmed = digits.trim_end_matches('0');
    let frac_part = if trimmed.is_empty() {
        String::new()
    } else {
        format!(".{trimmed}")
    };
    format!("{sign}0x{lead}{frac_part}p{exponent:+}")
}

/// C's %.17g rendering — 17 significant digits, trailing zeros trimmed,
/// the exponent form engaging outside [1e-4, 1e17) exactly as printf arranges.
fn format_g17(v: f64) -> String {
    // Rust's {:e} and fixed formatting never reproduce %g directly, so
    // compose through the scientific rendering at precision 16 and reflow.
    let abs = v.abs();
    if abs != 0.0 && (abs < 1e-4 || abs >= 1e17) {
        let sci = format!("{:.*e}", 16, v);
        // Rust renders 1.0000000000000000e0 — trim trailing zeros in the
        // mantissa exactly as %g arranges, and shape the exponent as e+00.
        let (mantissa, exponent) = sci.split_once('e').unwrap();
        let mantissa = if mantissa.contains('.') {
            mantissa.trim_end_matches('0').trim_end_matches('.')
        } else {
            mantissa
        };
        let exp_value: i64 = exponent.parse().unwrap();
        format!(
            "{}e{}{:02}",
            mantissa,
            if exp_value < 0 { "-" } else { "+" },
            exp_value.abs()
        )
    } else {
        // Fixed notation at up to 17 significant digits, trailing zeros
        // trimmed. The significant-digit count prices the leading zeros
        // exactly as %g arranges.
        let digits_before = if abs >= 1.0 {
            abs.log10().floor() as i32 + 1
        } else if abs == 0.0 {
            1
        } else {
            0
        };
        let decimals = (17 - digits_before).max(0) as usize;
        let fixed = format!("{:.*}", decimals, v);
        if fixed.contains('.') {
            fixed
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string()
        } else {
            fixed
        }
    }
}

/// GNU's ISNA exactly — the low-word NA payload in either its signaling
/// or arithmetic-quieted form, NaN remaining distinct exactly as
/// R_ext/Arith.h arranges.
fn real_is_na(v: f64) -> bool {
    crate::object::is_na_real(v)
}

/// GNU's integer-element lattice exactly as vector2buff arranges: the
/// typed NA constant prints only when every element is missing, the L
/// suffix rides keepInteger unless S_compatible strips it, and the
/// S_compatible lattice wraps the construction in as.integer(). The
/// boolean answers whether the surround applies.
fn deparse_int_elements(vals: &[i32], opts: u32) -> (bool, Vec<String>) {
    let add_l = opts & KEEPINTEGER != 0 && opts & S_COMPAT == 0;
    let mut all_na = (opts & KEEPNA != 0) || add_l;
    for &v in vals {
        if v != crate::object::NA_INTEGER {
            all_na = false;
            break;
        }
    }
    let surround = opts & KEEPINTEGER != 0 && opts & S_COMPAT != 0;
    let all_na = all_na && opts & S_COMPAT == 0;
    let elements = vals
        .iter()
        .map(|&v| {
            if v == crate::object::NA_INTEGER {
                if all_na {
                    "NA_integer_".to_string()
                } else {
                    "NA".to_string()
                }
            } else if add_l {
                format!("{v}L")
            } else {
                format!("{v}")
            }
        })
        .collect();
    (surround, elements)
}

/// GNU's real-element lattice exactly as vector2buff arranges — the
/// typed NA_real_ prints only when every element is missing (NaN never
/// counting as missing), the S_compatible lattice wrapping in as.double.
fn deparse_real_elements(vals: &[f64], opts: u32, scipen: i32) -> (bool, Vec<String>) {
    let mut all_na = opts & KEEPNA != 0;
    if opts & KEEPNA != 0 {
        for &v in vals {
            if !real_is_na(v) {
                all_na = false;
                break;
            }
        }
    }
    let surround = all_na && opts & S_COMPAT != 0;
    let all_na = all_na && opts & S_COMPAT == 0;
    let elements = vals
        .iter()
        .map(|&v| {
            if real_is_na(v) {
                if all_na {
                    "NA_real_".to_string()
                } else {
                    "NA".to_string()
                }
            } else if v.is_nan() {
                "NaN".to_string()
            } else {
                deparse_real_opts(v, opts, scipen)
            }
        })
        .collect();
    (surround, elements)
}

/// GNU's string-element lattice exactly as vector2buff arranges — the
/// typed NA_character_ prints only when every element is missing, the
/// S_compatible lattice wrapping in as.character. The interned missing
/// sentinel carries NUL-prefixed bytes exactly as the string literal
/// helper reads them.
fn deparse_string_elements(
    heap: &Heap,
    interner: &SymbolInterner,
    vals: &[InternedStr],
    opts: u32,
) -> (bool, Vec<String>) {
    let all_na = opts & KEEPNA != 0 && vals.iter().all(|&id| interner.string_bytes(id) == b"\0NA");
    let surround = all_na && opts & S_COMPAT != 0;
    let all_na = all_na && opts & S_COMPAT == 0;
    let elements = vals
        .iter()
        .map(|&id| {
            if interner.string_bytes(id) == b"\0NA" {
                if all_na {
                    "NA_character_".to_string()
                } else {
                    "NA".to_string()
                }
            } else {
                character_literal(heap, interner, id)
            }
        })
        .collect();
    (surround, elements)
}

/// GNU's complex-element lattice exactly as vector2buff arranges — the
/// typed NA_complex_ prints only when every element is fully missing,
/// partially-missing and non-finite elements render through the
/// complex(real=, imaginary=) constructor, finite elements carrying
/// their sign-joined digits exactly as EncodeComplex arranges.
fn deparse_complex_elements(
    vals: &[crate::object::RComplex],
    opts: u32,
    scipen: i32,
) -> (bool, Vec<String>) {
    let na = crate::object::NA_REAL_BITS;
    let mut all_na = opts & KEEPNA != 0;
    if opts & KEEPNA != 0 {
        for z in vals {
            if !(z.r.to_bits() == na) && !(z.i.to_bits() == na) {
                all_na = false;
                break;
            }
        }
    }
    let surround = all_na && opts & S_COMPAT != 0;
    let all_na = all_na && opts & S_COMPAT == 0;
    let elements = vals
        .iter()
        .map(|z| {
            let real_na = z.r.to_bits() == na;
            let imag_na = z.i.to_bits() == na;
            if real_na && imag_na {
                if all_na {
                    "NA_complex_".to_string()
                } else {
                    "NA".to_string()
                }
            } else if z.r.is_nan() || !z.i.is_finite() {
                // GNU's EncodeNonFiniteComplexElement exactly — the
                // constructor carries each part through its own real
                // encoding, NA printing as NA and NaN as NaN.
                let re = if real_na {
                    "NA".to_string()
                } else if z.r.is_nan() {
                    "NaN".to_string()
                } else {
                    deparse_real_opts(z.r, opts, scipen)
                };
                let im = if imag_na {
                    "NA".to_string()
                } else if z.i.is_nan() {
                    "NaN".to_string()
                } else if z.i == f64::INFINITY {
                    "Inf".to_string()
                } else if z.i == f64::NEG_INFINITY {
                    "-Inf".to_string()
                } else {
                    deparse_real_opts(z.i, opts, scipen)
                };
                format!("complex(real={re}, imaginary={im})")
            } else if opts & HEXNUMERIC != 0 && z.r.is_finite() && z.i.is_finite() {
                format!("{} + {}i", format_hex_float(z.r), format_hex_float(z.i))
            } else if z.r.is_infinite() {
                let re = if z.r == f64::INFINITY { "Inf" } else { "-Inf" };
                let sign = if z.i < 0.0 { "-" } else { "+" };
                format!(
                    "{re}{sign}{}i",
                    format_real_scalar_with_scipen(z.i.abs(), 15, scipen)
                )
            } else {
                let sign = if z.i < 0.0 { "-" } else { "+" };
                format!(
                    "{}{sign}{}i",
                    deparse_real_opts(z.r, opts, scipen),
                    deparse_real_opts(z.i.abs(), opts, scipen)
                )
            }
        })
        .collect();
    (surround, elements)
}

/// GNU's c()/surround assembly exactly as vector2buff arranges — length
/// one prints bare unless the S_compatible surround or a nice-names
/// construction forces the constructor, longer vectors always wrapping.
fn assemble_atomic(parts: &[String], surround: Option<&str>, need_c: bool) -> String {
    let inner = if need_c {
        format!("c{LAYOUT_ATOMIC_C}({})", parts.join(", "))
    } else {
        parts.join(", ")
    };
    match surround {
        Some(wrapper) => format!("{wrapper}({inner})"),
        None => inner,
    }
}

/// Deparse a language object into R source text exactly as GNU's
/// print.language — infix operators render infix, calls parenthesize
/// comma-space-separated arguments, missing arguments print empty, and
/// atomic literals carry their literal form.
/// GNU's syntactic-name test exactly as make.names' inverse: letters,
/// digits, dot and underscore, never leading with a digit or a digit
/// after an initial dot, and never a reserved word.
fn is_syntactic_name(text: &str) -> bool {
    const RESERVED: &[&str] = &[
        "if",
        "else",
        "repeat",
        "while",
        "function",
        "for",
        "in",
        "next",
        "break",
        "TRUE",
        "FALSE",
        "NULL",
        "Inf",
        "NaN",
        "NA",
        "NA_integer_",
        "NA_real_",
        "NA_complex_",
        "NA_character_",
    ];
    if text.is_empty() || RESERVED.contains(&text) {
        return false;
    }
    let mut chars = text.chars();
    let first = chars.next().unwrap();
    // GNU's iswalpha first-character lattice exactly as gram.y's isValidName
    // in a multibyte locale: alphabetic covers every Unicode letter, never
    // merely the ASCII ones.
    if !(first.is_alphabetic() || first == '.') {
        return false;
    }
    // The digit veto after an initial dot reads one byte exactly as
    // isdigit(0xff & *p) — ASCII digits only, and never firing at the
    // string end, so a lone dot stays a valid name exactly as GNU.
    if first == '.' && chars.next().is_some_and(|second| second.is_ascii_digit()) {
        return false;
    }
    text.chars()
        .all(|c| c.is_alphanumeric() || c == '.' || c == '_')
}

/// GNU's operator precedence exactly as gram.y arranges — higher binds
/// tighter: assignments lowest, then ~, |, &, the comparisons, additive,
/// multiplicative, the %x% specials, the colon, the unary level, and the
/// power operator. Non-operator expressions never need parentheses.
fn percent_infix(op: &str, named: bool) -> bool {
    matches!(op, "%%" | "%/%" | "%*%")
        || (!named && op.len() >= 2 && op.starts_with('%') && op.ends_with('%'))
}

fn infix_precedence(op: &str) -> u8 {
    // GNU's gram.y ordering exactly — higher binds tighter: assignments
    // lowest, then the formula operator, the logical lattice, comparisons,
    // additive, multiplicative, the %x% specials, the colon, the unary
    // level, and the power operator highest.
    match op {
        "^" => 12,
        ":" => 10,
        "*" | "/" => 8,
        "+" | "-" => 7,
        "<" | ">" | "<=" | ">=" | "==" | "!=" => 6,
        "&" | "&&" => 4,
        "|" | "||" => 3,
        "~" => 2,
        "<-" | "=" | "<<-" | "->" | "->>" | ":=" => 1,
        _ if op.starts_with('%') => 9,
        _ => 7,
    }
}

/// Whether the operator is one of deparse.c's spaced PP_BINARY forms —
/// the only forms whose trailing operator space performs a width check.
/// Assignment operators share some of the same spelling lattice but are
/// PP_ASSIGN and never break; `%%`/`%/%` are PP_BINARY2 and carry no
/// surrounding spaces at all. User-style percent operators are PP_BINARY
/// unless they name those two compact primitives.
fn spaced_pp_binary_width_breaks(op: &str) -> bool {
    matches!(
        op,
        "+" | "-"
            | "*"
            | "<"
            | ">"
            | "<="
            | ">="
            | "=="
            | "!="
            | "|"
            | "&"
            | "||"
            | "&&"
            | "~"
            | "%*%"
    ) || (op.starts_with('%') && op.ends_with('%') && !matches!(op, "%%" | "%/%"))
}

// deparse.c parenthesizeCaller and names.c PPinfo. Literal heads and
// ordinary calls bind directly, even when they would fail at evaluation.
fn parenthesize_caller(heap: &Heap, interner: &SymbolInterner, caller: ValueId) -> bool {
    match heap.object(caller) {
        Some(RObject::Closure { .. }) => true,
        Some(RObject::Language { car, .. }) => {
            let Some(RObject::Symbol { name, .. }) = heap.object(*car) else {
                return true;
            };
            let op = interner.symbol_name(*name);
            (op.starts_with('%') && op.ends_with('%'))
                || matches!(
                    op,
                    "if" | "while"
                        | "for"
                        | "repeat"
                        | "break"
                        | "next"
                        | "return"
                        | "function"
                        | "<-"
                        | "="
                        | "<<-"
                        | "[<-"
                        | "[[<-"
                        | "$<-"
                        | "@<-"
                        | "+"
                        | "-"
                        | "*"
                        | "/"
                        | "^"
                        | "=="
                        | "!="
                        | "<"
                        | "<="
                        | ">"
                        | ">="
                        | "&"
                        | "&&"
                        | "|"
                        | "||"
                        | "!"
                        | ":"
                        | "~"
                        | ".C"
                        | ".Fortran"
                        | ".External"
                        | ".External2"
                        | ".Call"
                        | ".External.graphics"
                        | ".Call.graphics"
                )
        }
        _ => false,
    }
}

/// The outermost operator precedence of an expression — None for atoms
/// and calls, which bind tightest and never parenthesize.
fn expression_precedence(
    heap: &Heap,
    interner: &SymbolInterner,
    v: crate::id::ValueId,
) -> Option<(u8, bool)> {
    // A complex scalar prints as a sum (a+bi), so GNU deparse.c
    // gives it additive precedence even when the real part is zero.
    if matches!(heap.object(v), Some(RObject::Complex(vals)) if vals.len() == 1) {
        return Some((infix_precedence("+"), false));
    }
    if let Some(RObject::Language { car, cdr, .. }) = heap.object(v)
        && let Some(RObject::Symbol { name, .. }) = heap.object(*car)
    {
        let op = interner.symbol_name(*name).to_string();
        // count operands
        let mut n = 0usize;
        let mut named = false;
        let mut cursor = *cdr;
        while let Some(RObject::Pairlist { cdr: next, tag, .. }) = heap.object(cursor) {
            named |= *tag != ValueId::NIL;
            n += 1;
            if *next == crate::id::ValueId::NIL {
                break;
            }
            cursor = *next;
            if n > 4 {
                break;
            }
        }
        return match op.as_str() {
            "^" if n == 2 => Some((12, true)),
            "-" | "+" if n == 1 => Some((11, false)),
            ":" if n == 2 => Some((10, false)),
            _ if n == 2 && percent_infix(&op, named) => Some((9, false)),
            "*" | "/" if n == 2 => Some((8, false)),
            "+" | "-" if n == 2 => Some((7, false)),
            "<" | ">" | "<=" | ">=" | "==" | "!=" if n == 2 => Some((6, false)),
            "!" if n == 1 => Some((5, false)),
            "&" | "&&" if n == 2 => Some((4, false)),
            "|" | "||" if n == 2 => Some((3, false)),
            "~" if n == 1 || n == 2 => Some((2, false)),
            _ => None,
        };
    }
    None
}

/// Deparse an operand with GNU's precedence parenthesization: the child
/// wraps in parentheses when its outermost operator binds too weakly for
/// the position — strictly weaker everywhere, equal-or-weaker on the
/// right of left-associative operators and the left of ^, with the
/// exponent's unary minus exempt exactly as x^-0.5 arranges.
fn deparse_operand(
    ctx: DeparseCtx<'_>,
    heap: &Heap,
    interner: &SymbolInterner,
    v: crate::id::ValueId,
    parent_prec: u8,
    equal_needs_parens: bool,
    depth: u32,
) -> String {
    // An if/loop body absorbs any infix operator following it. This
    // includes the rightmost child of an ungrouped left operand.
    let control = ctx.left_operand
        && matches!(heap.object(v), Some(RObject::Language { car, .. })
            if matches!(heap.object(*car), Some(RObject::Symbol {name,..})
                if matches!(interner.symbol_name(*name), "if" | "for" | "while" | "repeat")));
    let needs = control
        || expression_precedence(heap, interner, v).is_some_and(|(prec, _)| {
            !(parent_prec == 12 && prec == 11)
                && (prec < parent_prec || (equal_needs_parens && prec == parent_prec))
        });
    let child = DeparseCtx {
        left_operand: ctx.left_operand && !needs,
        ..ctx
    };
    let inner = deparse_at_depth(child, heap, interner, v, depth + 1);
    if needs { format!("({inner})") } else { inner }
}

// Count and emit through the same writer. Native conversion visits either
// the borrowed input or a single translated unit, so admission never needs
// a second string proportional to the input (or to its escaped form).
#[derive(Default)]
struct LiteralSize(usize);

impl std::fmt::Write for LiteralSize {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.0 = self.0.saturating_add(text.len());
        Ok(())
    }
}

fn literal_length(heap: &Heap, interner: &SymbolInterner, id: InternedStr) -> usize {
    let mut size = LiteralSize::default();
    super::value::write_character_literal(&mut size, interner, id, heap.io.native_encoding);
    size.0
}

fn character_literal(heap: &Heap, interner: &SymbolInterner, id: InternedStr) -> String {
    let mut result = String::with_capacity(literal_length(heap, interner, id));
    super::value::write_character_literal(&mut result, interner, id, heap.io.native_encoding);
    result
}

// Count the escaped byte length before allocating, then write directly
// into the final buffer. Chaining replacements holds two large strings
// at once, even when every character can pass straight through.
fn escaped_length(text: &str) -> usize {
    text.len()
        .saturating_add(text.matches(['\\', '"', '\n', '\t', '\r']).count())
}

fn push_escaped(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            other => out.push(other),
        }
    }
}

fn deparse_quoted_string(text: &str) -> String {
    let mut out = String::with_capacity(escaped_length(text).saturating_add(2));
    out.push('"');
    push_escaped(&mut out, text);
    out.push('"');
    out
}

fn deparse_escape_string(text: &str) -> String {
    let mut out = String::with_capacity(escaped_length(text));
    push_escaped(&mut out, text);
    out
}

fn scalar_missing_string(control: u32) -> &'static str {
    if control & KEEPNA == 0 {
        "NA"
    } else if control & S_COMPAT != 0 {
        "as.character(NA)"
    } else {
        "NA_character_"
    }
}

pub fn deparse_name(text: &str) -> String {
    if is_syntactic_name(text) {
        text.to_string()
    } else {
        // quotify() routes invalid names through EncodeString with the
        // backtick as its quote character: backslashes always double, and
        // an embedded backtick escapes so the printed name reparses.
        format!("`{}`", deparse_escape_string(text).replace('`', "\\`"))
    }
}

fn layout_value(
    heap: &Heap,
    value: ValueId,
    flat: String,
    cutoff: usize,
) -> Result<String, EvalError> {
    // One quoted scalar cannot contain a layout boundary, even when
    // the literal alone exceeds width.cutoff. Reuse its admitted buffer.
    if flat.starts_with('"') && matches!(heap.object(value),Some(RObject::String(v)) if v.len()==1)
    {
        return Ok(flat);
    }
    deparse_wrap_cutoff(heap, flat, cutoff)
}

/// GNU's width.cutoff line breaking exactly as deparse.c arranges:
/// tokens accumulate until the line passes the cutoff — default 60
/// exactly as deparse's width.cutoff — then the next comma boundary
/// emits its space and breaks. Continuation lines carry no indent.
fn deparse_wrap_cutoff(heap: &Heap, flat: String, cutoff: usize) -> Result<String, EvalError> {
    let has_markers = flat.contains([
        LAYOUT_INC,
        LAYOUT_DEC,
        LAYOUT_NL,
        LAYOUT_BIN_INC,
        LAYOUT_BIN_DEC,
        LAYOUT_ATOMIC_C,
        LAYOUT_BIN_OP,
        LAYOUT_NO_BREAK,
        LAYOUT_FIRST_ELEMENT,
        LAYOUT_LITERAL,
    ]);
    if flat.len() <= cutoff && !has_markers {
        return Ok(flat);
    }

    let mut width = 0usize;
    let mut in_string = false;
    let mut chars = flat.chars().peekable();
    // GNU's indentation state machine exactly as deparse.c arranges —
    // printtab2buff's four-space levels through the fourth, two spaces
    // per level beyond. The structural markers drive the same indent
    // counter the width-breaking shares, so a brace nested inside a
    // broken frame indents from the frame's level exactly as GNU's
    // single-pass layout arranges.
    fn indent_width(level: usize) -> usize {
        4 * level.min(4) + 2 * level.saturating_sub(4)
    }
    let mut indent_level = 0usize;
    // GNU's frame lattice exactly: vec2buff/args2buff increment the
    // indent once per frame on the first width break — the increment
    // sticking until the frame closes — while vector2buff's c()
    // construction breaks at the current indent without incrementing
    // and structure( attribute commas never break at all. Bare parens
    // and ordinary calls share the incrementing frame shape.
    #[derive(Clone, Copy, PartialEq)]
    enum Frame {
        Inc,
        CVec,
        Structure,
    }
    let mut paren_stack: Vec<(Frame, bool)> = Vec::new();
    // Lazy binary frames exactly as binop2buff arranges: the boolean arms
    // only at the first operator width break, contributing one indent level
    // until the frame closes without altering the expression's first line.
    let mut binary_stack: Vec<bool> = Vec::new();
    // The input, both layout stacks, and the growing output coexist.
    // Count structural tokens to reserve the stacks once. Iterate the
    // original UTF-8 directly, without a second Vec<char> of the input.
    let parens = flat.matches('(').count();
    let binaries = flat.matches(LAYOUT_BIN_INC).count();
    let fixed = flat
        .capacity()
        .saturating_add(parens.saturating_mul(size_of::<(Frame, bool)>()))
        .saturating_add(binaries.saturating_mul(size_of::<bool>()));
    heap.check_allocation(fixed.saturating_add(flat.len()), 1)?;
    let too_large = |_| EvalError::TypeError("allocation is too large");
    paren_stack.try_reserve_exact(parens).map_err(too_large)?;
    binary_stack
        .try_reserve_exact(binaries)
        .map_err(too_large)?;
    let mut out = String::new();
    out.try_reserve_exact(flat.len()).map_err(too_large)?;
    let reserve = |out: &mut String, more: usize| -> Result<(), EvalError> {
        let needed = out.len().saturating_add(more);
        if needed > out.capacity() {
            let available = heap
                .limits
                .memory_cap_bytes
                .unwrap_or(isize::MAX as usize)
                .saturating_sub(heap.payload_bytes())
                .saturating_sub(fixed);
            let next = needed.max(out.capacity().saturating_mul(2).min(available));
            heap.check_allocation(fixed.saturating_add(next), 1)?;
            out.try_reserve_exact(next - out.len()).map_err(too_large)?;
        }
        Ok(())
    };
    let mut binary_extra = 0usize;
    // GNU's lazy indentation exactly as printtab2buff arranges: writeline
    // ends the line but the indentation prints only when the next text
    // does — after whatever indent adjustments intervene — so a pending
    // flag defers the padding to the first real character of the line.
    let mut pending_indent = false;
    let mut atomic_c_next = false;
    let mut no_break_next = false;
    while let Some(c) = chars.next() {
        if !in_string && c == LAYOUT_FIRST_ELEMENT {
            // If indentation alone fills the line, another newline cannot
            // fit any content. Avoid quadratic output on deep list spines.
            if width > cutoff
                && indent_width(indent_level + binary_extra) < cutoff
                && chars.peek() != Some(&')')
                && let Some((Frame::Inc, broken)) = paren_stack.last_mut()
            {
                *broken = true;
                indent_level += 1;
                reserve(&mut out, 1)?;
                out.push('\n');
                width = 0;
                pending_indent = true;
            }
            continue;
        }
        if !in_string && c == LAYOUT_ATOMIC_C {
            atomic_c_next = true;
            continue;
        }
        if !in_string && c == LAYOUT_NO_BREAK {
            no_break_next = true;
            continue;
        }
        if !in_string && c == LAYOUT_BIN_OP {
            // deparse.c's PP_BINARY case writes the operator's trailing
            // space and only then consults the cutoff. The marker sits
            // before that space, so width == cutoff here is exactly the
            // post-space width > cutoff there.
            if width >= cutoff {
                if let Some(broken) = binary_stack.last_mut()
                    && !*broken
                {
                    *broken = true;
                    binary_extra += 1;
                }
                reserve(&mut out, 1)?;
                out.push(' ');
                chars.next_if_eq(&' ');
                reserve(&mut out, 1)?;
                out.push('\n');
                width = 0;
                pending_indent = true;
            }
            continue;
        }
        if !in_string && c == LAYOUT_INC {
            indent_level += 1;
            continue;
        }
        if !in_string && c == LAYOUT_DEC {
            indent_level = indent_level.saturating_sub(1);
            continue;
        }
        if !in_string && c == LAYOUT_BIN_INC {
            binary_stack.push(false);
            continue;
        }
        if !in_string && c == LAYOUT_BIN_DEC {
            if binary_stack.pop().unwrap_or(false) {
                binary_extra = binary_extra.saturating_sub(1);
            }
            continue;
        }
        if !in_string && (c == LAYOUT_NL || c == '\n') {
            reserve(&mut out, 1)?;
            out.push('\n');
            width = 0;
            pending_indent = true;
            continue;
        }
        if pending_indent {
            let padding = indent_width(indent_level + binary_extra);
            reserve(&mut out, padding)?;
            out.extend(std::iter::repeat_n(' ', padding));
            width = padding;
            pending_indent = false;
        }
        if c == LAYOUT_LITERAL
            && let Some(literal) = chars.next()
        {
            reserve(&mut out, literal.len_utf8())?;
            out.push(literal);
            width += literal.len_utf8();
            continue;
        }
        // A quoted escape is one literal unit. In particular, an
        // escaped quote cannot turn a later comma into a line break.
        if in_string
            && c == '\\'
            && let Some(escaped) = chars.next()
        {
            let bytes = 1 + escaped.len_utf8();
            reserve(&mut out, bytes)?;
            out.push(c);
            out.push(escaped);
            width += bytes;
            continue;
        }
        if c == '"' {
            in_string = !in_string;
        }
        if !in_string && c == '(' {
            let structure = out.strip_suffix("structure").is_some_and(|prefix| {
                !prefix.ends_with(|ch: char| ch.is_alphanumeric() || ch == '.' || ch == '_')
            });
            let frame = if atomic_c_next {
                Frame::CVec
            } else if no_break_next || structure {
                Frame::Structure
            } else {
                Frame::Inc
            };
            atomic_c_next = false;
            no_break_next = false;
            paren_stack.push((frame, false));
        } else if !in_string && c == ')' {
            // GNU's vec2buff writeline exactly: the length check fires
            // after every vector ELEMENT — including the last — so a
            // c() construction over the cutoff breaks before its closing
            // paren, the construction's remainder landing on the new
            // line at the frame's indent exactly as GNU's unincremented
            // writeline arranges.
            if width > cutoff
                && paren_stack
                    .last()
                    .is_some_and(|(frame, _)| *frame == Frame::CVec)
            {
                reserve(&mut out, 1)?;
                out.push('\n');
                // The closing paren itself is the first character on
                // the new line, so emit its padding before writing it.
                width = indent_width(indent_level + binary_extra);
                reserve(&mut out, width)?;
                out.extend(std::iter::repeat_n(' ', width));
            }
            if let Some((frame, broken)) = paren_stack.pop()
                && frame == Frame::Inc
                && broken
            {
                indent_level = indent_level.saturating_sub(1);
            }
        }
        reserve(&mut out, c.len_utf8())?;
        out.push(c);
        // GNU compares the encoded byte count against width.cutoff.
        width += c.len_utf8();
        if !in_string && c == ',' && width >= cutoff {
            let innermost = paren_stack.last().copied();
            if innermost.is_some_and(|(frame, _)| frame == Frame::Structure) {
                continue;
            }
            // The comma's trailing space writes before the break exactly
            // as GNU — the golden lines end in that space.
            if chars.next_if_eq(&' ').is_some() {
                reserve(&mut out, 1)?;
                out.push(' ');
            }
            if let Some((frame, broken)) = paren_stack.last_mut() {
                // GNU's linebreak exactly: the first break in a vec2buff
                // or args2buff frame raises the indent one level, the
                // level persisting until the frame closes; c() vectors
                // break at the current indent without raising it.
                if *frame == Frame::Inc && !*broken {
                    *broken = true;
                    indent_level += 1;
                }
            }
            reserve(&mut out, 1)?;
            out.push('\n');
            width = 0;
            pending_indent = true;
        }
    }
    Ok(out)
}

/// GNU's deparse discipline for attributed objects: names alone inline
/// into the c() construction as `name = value` entries; any further
/// attribute wraps the data rendering in structure() with every
/// attribute deparsed in chain order exactly as deparse.c arranges.
pub fn deparse(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> String {
    deparse_with_control(heap, interner, value, DEFAULT_DEPARSE_OPTS)
}

/// Deparse under an explicit control bitmap. The context is constructed at
/// this boundary and copied through the walk, so one entry can never observe
/// control or layout state left behind by another.
pub fn deparse_with_control(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    control: u32,
) -> String {
    try_deparse_with_control(heap, interner, value, control).unwrap_or_else(|_| "...".into())
}

pub fn try_deparse_with_control(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    control: u32,
) -> Result<String, EvalError> {
    let failure = Cell::new(None);
    let retained = Cell::new(0);
    let mut flat = deparse_at_depth(
        DeparseCtx::new(control, &failure, &retained),
        heap,
        interner,
        value,
        0,
    );
    if let Some(reason) = failure.get() {
        return Err(EvalError::TypeError(reason));
    }
    if control & QUOTEEXPRESSIONS != 0 {
        let should_quote = match heap.object(value) {
            Some(RObject::Symbol { name, .. }) => !interner.symbol_name(*name).is_empty(),
            Some(RObject::Language { car, .. }) => !matches!(
                heap.object(*car),
                Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "~"
            ),
            _ => false,
        };
        if should_quote {
            heap.check_allocation(
                flat.capacity().saturating_add(flat.len()).saturating_add(7),
                1,
            )?;
            flat = format!("quote({flat})");
        }
    }
    layout_value(heap, value, flat, 60)
}

/// GNU's `d->sourceable` flag from deparse.c — false whenever deparsing
/// visits an un-reconstructible object (environment, external pointer,
/// weak reference, bytecode) or a language object carrying attributes
/// (such as formulas carrying `.Environment` or calls carrying `srcref`).
pub fn deparse_is_sourceable(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    control: u32,
) -> bool {
    let failure = Cell::new(None);
    let retained = Cell::new(0);
    deparse_sourceable_walk(
        DeparseCtx::new(control, &failure, &retained),
        heap,
        interner,
        value,
    ) && failure.get().is_none()
}

fn deparse_sourceable_walk(
    ctx: DeparseCtx<'_>,
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> bool {
    let Some((entry, _)) = ctx.enter(heap, value) else {
        return false;
    };
    let value = entry.value;
    let ctx = DeparseCtx {
        ancestors: Some(&entry),
        ..ctx
    };
    if value == ValueId::NIL || value == ValueId::MISSING {
        return true;
    }
    if value == ValueId::EMPTY_ENV {
        return false;
    }
    if let Some(RObject::Promise { expr, .. }) = heap.object(value) {
        return deparse_sourceable_walk(
            ctx,
            heap,
            interner,
            crate::eval::unwrap_bytecode_expr(heap, *expr),
        );
    }
    if !ctx.skip_s4
        && let Some(class) = s4_class_of(heap, interner, value)
    {
        let child_ctx = ctx.without_skip_s4();
        let attrs = s4_deparse_slots(ctx, heap, interner, value, &class);
        let has_s3_class = attrs.iter().any(|(name, _)| name == ".S3Class");
        let is_pure_s4 = matches!(heap.object(value), Some(RObject::S4Object));
        if !is_pure_s4 {
            // GNU deparse.c passes the positional payload through asS3().
            // Unlike .Data, it retains a class attribute. A language object
            // with attributes cannot be reconstructed from its call alone.
            if has_s3_class && matches!(heap.object(value), Some(RObject::Language { .. })) {
                return false;
            }
            let mut payload_ctx = child_ctx;
            payload_ctx.skip_s4 = true;
            if !deparse_sourceable_walk(payload_ctx, heap, interner, value) {
                return false;
            }
        }
        for (slot_name, slot_val) in attrs {
            if has_s3_class && slot_name == ".Environment" {
                continue;
            }
            if !deparse_sourceable_walk(child_ctx, heap, interner, slot_val) {
                return false;
            }
        }
        return true;
    }
    // The .Data payload excludes its owner's attributes. Its children
    // still use their own classes and attributes.
    let attrib = if ctx.skip_s4 {
        ValueId::NIL
    } else {
        heap.get(value).map_or(ValueId::NIL, |slot| slot.attrib)
    };
    let ctx = ctx.without_skip_s4();
    match heap.object(value) {
        Some(
            RObject::Environment { .. }
            | RObject::External(_)
            | RObject::WeakRef { .. }
            | RObject::Bytecode(_),
        ) => return false,
        Some(RObject::Language { car, cdr, .. }) => {
            if attrib != ValueId::NIL {
                return false;
            }
            let is_tilde = matches!(
                heap.object(*car),
                Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "~"
            );
            let mut lang_ctx = ctx;
            if ctx.control & QUOTEEXPRESSIONS != 0 {
                if is_tilde {
                    lang_ctx.control &= !QUOTEEXPRESSIONS;
                } else {
                    lang_ctx.control &= !(QUOTEEXPRESSIONS | SHOWATTRIBUTES | DELAYPROMISES);
                }
            }
            if !deparse_sourceable_walk(lang_ctx, heap, interner, *car) {
                return false;
            }
            let mut cursor = *cdr;
            for _ in 0..ctx.spine_len(heap, cursor) {
                match heap.object(cursor) {
                    Some(RObject::Pairlist {
                        car: item,
                        cdr: next,
                        ..
                    }) => {
                        if !deparse_sourceable_walk(lang_ctx, heap, interner, *item) {
                            return false;
                        }
                        cursor = *next;
                    }
                    _ => break,
                }
            }
            return true;
        }
        Some(RObject::Closure { formals, body, .. }) => {
            if ctx.control & USESOURCE != 0
                && crate::attrib::get_attrib_public(heap, interner, value, "srcref").is_some()
            {
                return true;
            }
            let mut clos_ctx = ctx;
            clos_ctx.control &= !(QUOTEEXPRESSIONS | SHOWATTRIBUTES | DELAYPROMISES | USESOURCE);
            if !deparse_sourceable_walk(clos_ctx, heap, interner, *formals) {
                return false;
            }
            if !deparse_sourceable_walk(clos_ctx, heap, interner, *body) {
                return false;
            }
        }
        Some(RObject::List(items)) => {
            for &item in items {
                if !deparse_sourceable_walk(ctx, heap, interner, item) {
                    return false;
                }
            }
        }
        Some(RObject::Expression(items)) => {
            let mut expr_ctx = ctx;
            expr_ctx.control &= !(QUOTEEXPRESSIONS | SHOWATTRIBUTES | DELAYPROMISES);
            for &item in items {
                if !deparse_sourceable_walk(expr_ctx, heap, interner, item) {
                    return false;
                }
            }
        }
        Some(RObject::Pairlist { .. }) => {
            let mut cursor = value;
            for _ in 0..ctx.spine_len(heap, cursor) {
                match heap.object(cursor) {
                    Some(RObject::Pairlist { car, cdr, .. }) => {
                        if !deparse_sourceable_walk(ctx, heap, interner, *car) {
                            return false;
                        }
                        cursor = *cdr;
                    }
                    _ => break,
                }
            }
        }
        _ => {}
    }
    if ctx.control & SHOWATTRIBUTES != 0 && attrib != ValueId::NIL {
        let mut cursor = attrib;
        for _ in 0..ctx.spine_len(heap, cursor) {
            match heap.object(cursor) {
                Some(RObject::Pairlist { car, cdr, tag }) => {
                    let skip_srcref = matches!(
                        heap.object(*tag),
                        Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "srcref"
                    ) && matches!(
                        heap.object(value),
                        Some(RObject::Closure { .. })
                    );
                    if !skip_srcref && !deparse_sourceable_walk(ctx, heap, interner, *car) {
                        return false;
                    }
                    cursor = *cdr;
                }
                _ => break,
            }
        }
    }
    true
}

/// The backtick choice applies throughout the expression, except to call heads.
pub fn deparse_with_backtick(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    backtick: bool,
) -> String {
    deparse_with_width(heap, interner, value, backtick, 60)
}

pub fn deparse_with_width(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    backtick: bool,
    cutoff: usize,
) -> String {
    deparse_with_width_control(
        heap,
        interner,
        value,
        backtick,
        cutoff,
        DEFAULT_DEPARSE_OPTS,
    )
}

/// Width-cutting deparse under an explicit control bitmap — the primitive
/// entries' exact shape, with the scoped state beginning empty for each walk.
pub fn deparse_with_width_control(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    backtick: bool,
    cutoff: usize,
    control: u32,
) -> String {
    try_deparse_with_width_control(heap, interner, value, backtick, cutoff, control)
        .unwrap_or_else(|_| "...".into())
}

pub fn try_deparse_with_width_control(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    backtick: bool,
    cutoff: usize,
    control: u32,
) -> Result<String, EvalError> {
    let failure = Cell::new(None);
    let retained = Cell::new(0);
    let ctx = DeparseCtx {
        backtick,
        ..DeparseCtx::new(control, &failure, &retained)
    };
    let flat = deparse_at_depth(ctx, heap, interner, value, 0);
    if let Some(reason) = failure.get() {
        return Err(EvalError::TypeError(reason));
    }
    layout_value(heap, value, flat, cutoff)
}

/// Reserve space for one segment between walk entries, including
/// attributed values, call operands and error unwinding.
#[cfg(debug_assertions)]
const DEPARSE_STACK_RESERVE: usize = 192 * 1024;
#[cfg(not(debug_assertions))]
const DEPARSE_STACK_RESERVE: usize = 24 * 1024;

fn deparse_base_ignoring_names(
    ctx: DeparseCtx<'_>,
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    depth: u32,
) -> String {
    if let Some(RObject::List(items)) = heap.object(value) {
        let item_ctx = ctx.without_skip_s4();
        let parts: Vec<String> = items
            .iter()
            .map(|item| deparse_at_depth(item_ctx, heap, interner, *item, depth + 1))
            .collect();
        return format!("list({LAYOUT_FIRST_ELEMENT}{})", parts.join(", "));
    }
    if let Some(RObject::Expression(items)) = heap.object(value) {
        if items.is_empty() {
            return "expression()".to_string();
        }
        let mut expr_ctx = ctx.without_skip_s4();
        expr_ctx.control &= !(QUOTEEXPRESSIONS | SHOWATTRIBUTES | DELAYPROMISES);
        let parts: Vec<String> = items
            .iter()
            .map(|item| deparse_at_depth(expr_ctx, heap, interner, *item, depth + 1))
            .collect();
        return format!("expression({LAYOUT_FIRST_ELEMENT}{})", parts.join(", "));
    }
    deparse_base(ctx, heap, interner, value, depth)
}

fn deparse_at_depth(
    ctx: DeparseCtx<'_>,
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    depth: u32,
) -> String {
    let Some((entry, wrappers)) = ctx.enter(heap, value) else {
        return String::new();
    };
    let value = entry.value;
    let ctx = DeparseCtx {
        ancestors: Some(&entry),
        ..ctx
    };
    let previous = ctx.retained.get();
    // Admit the element table before collecting it. Dense vectors use
    // the same formatting path as a materialized provider. Consecutive
    // integers and plain singleton lists can bypass the table entirely.
    let parts = match heap.object(value) {
        Some(RObject::List(items) | RObject::Expression(items)) => items.len(),
        Some(RObject::Integer(v)) if v.len() > 1 && !is_integer_sequence(v) => v.len(),
        Some(RObject::Logical(v)) if v.len() > 1 => v.len(),
        Some(RObject::Raw(v)) if v.len() > 1 => v.len(),
        Some(RObject::Real(v)) if v.len() > 1 => v.len(),
        Some(RObject::Complex(v)) if v.len() > 1 => v.len(),
        Some(RObject::String(v))
            if v.len() == 1
                && heap
                    .get(value)
                    .is_some_and(|slot| slot.attrib == ValueId::NIL) =>
        {
            // A plain scalar has no element table. Admit just its final
            // literal, including escapes, before writing the first byte.
            let text = interner.string_text(v[0]);
            let bytes = if text == "\0NA" {
                scalar_missing_string(ctx.control).len()
            } else {
                literal_length(heap, interner, v[0])
            };
            if !ctx.fits(heap, bytes) {
                return String::new();
            }
            0
        }
        Some(RObject::String(v)) => {
            // Repeated IDs still produce independent escaped strings.
            for &id in v {
                let bytes = if interner.string_bytes(id) == b"\0NA" {
                    scalar_missing_string(ctx.control).len()
                } else {
                    literal_length(heap, interner, id)
                };
                if !ctx.hold(heap, bytes) {
                    return String::new();
                }
            }
            v.len()
        }
        _ => 0,
    };
    if parts > 0 && !ctx.hold(heap, parts.saturating_mul(size_of::<String>())) {
        return String::new();
    }
    let mut result = deparse_inner(ctx, heap, interner, value, depth + u32::from(wrappers != 0));
    if !ctx.fits(heap, result.capacity()) {
        return String::new();
    }
    ctx.retained.set(previous);
    if wrappers != 0 {
        let unit = "list(".len() + LAYOUT_FIRST_ELEMENT.len_utf8() + 1;
        let length = wrappers.saturating_mul(unit).saturating_add(result.len());
        if !ctx.fits(heap, length.saturating_add(result.capacity())) {
            return String::new();
        }
        let mut out = String::new();
        if out.try_reserve_exact(length).is_err() {
            ctx.failure.set(Some("allocation is too large"));
            return String::new();
        }
        for _ in 0..wrappers {
            out.push_str("list(");
            out.push(LAYOUT_FIRST_ELEMENT);
        }
        out.push_str(&result);
        out.extend(std::iter::repeat_n(')', wrappers));
        result = out;
    }
    ctx.retained.set(previous.saturating_add(result.capacity()));
    result
}

fn deparse_inner(
    ctx: DeparseCtx<'_>,
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    depth: u32,
) -> String {
    let attrib = heap
        .get(value)
        .map(|slot| slot.attrib)
        .unwrap_or(crate::id::ValueId::NIL);
    // Collect the chain in insertion order — (name, value) pairs.
    let mut entries: Vec<(String, crate::id::ValueId)> = Vec::new();
    let mut cursor = attrib;
    let len = ctx.spine_len(heap, cursor);
    if !ctx.hold(heap, len.saturating_mul(size_of::<(String, ValueId)>())) {
        return String::new();
    }
    for _ in 0..len {
        match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => {
                if let Some(RObject::Symbol { name, .. }) = heap.object(*tag) {
                    entries.push((interner.symbol_name(*name).to_string(), *car));
                }
                cursor = *cdr;
            }
            _ => break,
        }
    }
    let supports_attributes = matches!(
        heap.object(value),
        Some(RObject::Real(_))
            | Some(RObject::Integer(_))
            | Some(RObject::Logical(_))
            | Some(RObject::String(_))
            | Some(RObject::Complex(_))
            | Some(RObject::Raw(_))
            | Some(RObject::List(_))
            | Some(RObject::Expression(_))
            | Some(RObject::Pairlist { .. })
            | Some(RObject::Closure { .. })
            | Some(RObject::S4Object)
    );
    // S4 objects own their rendering entirely — the new() construction
    // already accounts for class and slots, so the generic attribute
    // wrap never applies exactly as GNU's object-aware deparse arranges.
    if !supports_attributes
        || entries.is_empty()
        || (!ctx.skip_s4 && s4_class_of(heap, interner, value).is_some())
    {
        return deparse_base(ctx, heap, interner, value, depth);
    }
    // GNU's control matrix exactly as deparse.c documents it:
    //   niceNames + showAttributes — every attribute but srcref, names
    //     inlining when usable;
    //   !niceNames + showAttributes — structure() for everything, names
    //     never inlining;
    //   niceNames + !showAttributes — no attributes but names, the names
    //     inlining even when malformed;
    //   !niceNames + !showAttributes — nothing, not even names.
    let opts = ctx.control;
    let nice_names = opts & NICE_NAMES != 0;
    let show_attr = opts & SHOWATTRIBUTES != 0;
    if !nice_names && !show_attr {
        // Neither bit — nothing prints, not even names, exactly as the
        // !NN && !SA matrix entry arranges.
        return deparse_base_ignoring_names(ctx, heap, interner, value, depth);
    }
    // srcref never surfaces in the construction exactly as attr2 arranges.
    entries.retain(|(name, _)| name != "srcref");
    // Pairlist names live in tags. With showAttributes alone GNU opens
    // structure() before filtering srcref from the attribute chain.
    if entries.is_empty()
        && show_attr
        && !nice_names
        && matches!(heap.object(value), Some(RObject::Pairlist { .. }))
    {
        let base = deparse_base(ctx, heap, interner, value, depth);
        return format!("structure({base})");
    }
    if entries.is_empty() {
        return deparse_base(ctx, heap, interner, value, depth);
    }
    // Borrow labels, including repeated large names, without cloning
    // the vector or its interned text.
    let names_of = |names_id: ValueId| -> &[InternedStr] {
        match heap.object(names_id) {
            Some(RObject::String(vals)) => vals.as_slice(),
            _ => &[],
        }
    };
    let inline_named = |names: &[InternedStr]| -> Option<String> {
        if names.is_empty() || names.iter().any(|&id| interner.string_text(id) == "\0NA") {
            return None;
        }
        let elems = if let Some(RObject::List(items)) = heap.object(value) {
            items
                .iter()
                .map(|item| deparse_at_depth(ctx, heap, interner, *item, depth + 1))
                .collect()
        } else if let Some(RObject::Expression(items)) = heap.object(value) {
            let mut expr_ctx = ctx;
            expr_ctx.control &= !(QUOTEEXPRESSIONS | SHOWATTRIBUTES | DELAYPROMISES);
            items
                .iter()
                .map(|item| deparse_at_depth(expr_ctx, heap, interner, *item, depth + 1))
                .collect()
        } else {
            deparse_elements(ctx, heap, interner, value)
        };
        if elems.len() != names.len() {
            return None;
        }
        let mut parts = elems;
        for (v, &id) in parts.iter_mut().zip(names) {
            let n = interner.string_text(id);
            if n.is_empty() {
                continue;
            }
            let bare = is_syntactic_name(n);
            let protect =
                |c: char| c.is_ascii_control() || matches!(c, '"' | '\\' | '(' | ')' | ',');
            let markers = if bare {
                0
            } else {
                n.chars().filter(|&c| protect(c)).count()
            };
            let extra = n
                .len()
                .saturating_add(if bare { 3 } else { 5 })
                .saturating_add(markers);
            if !ctx.hold(heap, extra) || !ctx.fits(heap, v.len()) {
                return None;
            }
            let mut part = String::with_capacity(extra.checked_add(v.len())?);
            if bare {
                part.push_str(n);
            } else {
                let quote = if ctx.backtick { '`' } else { '"' };
                part.push(quote);
                for c in n.chars() {
                    if protect(c) {
                        part.push(LAYOUT_LITERAL);
                    }
                    part.push(c);
                }
                part.push(quote);
            }
            part.push_str(" = ");
            part.push_str(v);
            *v = part;
        }
        if matches!(heap.object(value), Some(RObject::List(_))) {
            Some(format!("list({LAYOUT_FIRST_ELEMENT}{})", parts.join(", ")))
        } else if matches!(heap.object(value), Some(RObject::Expression(_))) {
            Some(format!(
                "expression({LAYOUT_FIRST_ELEMENT}{})",
                parts.join(", ")
            ))
        } else if matches!(heap.object(value), Some(RObject::Raw(_))) {
            Some(format!("as.raw(c({}))", parts.join(", ")))
        } else {
            Some(format!("c{LAYOUT_ATOMIC_C}({})", parts.join(", ")))
        }
    };
    // names() maps a one-dimensional array's first dimnames element
    // to labels. Keep the actual dimnames in the attribute rendering.
    let inline_names_id = || {
        let attr = |key: &str| entries.iter().find(|(n, _)| n == key).map(|(_, id)| *id);
        if let Some(dim) = attr("dim")
            && matches!(heap.object(dim),Some(RObject::Integer(dims)) if dims.len()==1)
            && let Some(dn) = attr("dimnames")
            && let Some(RObject::List(axes)) = heap.object(dn)
        {
            return axes.first().copied();
        }
        attr("names")
    };
    // GNU's STR_names lattice exactly as vector2buff arranges: integer
    // sequences and empty vectors can never carry names inside their
    // construction, so the names print through structure() even when
    // niceNames is on. The sequence compaction exactly mirrors
    // deparse_base's colon lattice.
    let forced_structure_names = match heap.object(value) {
        Some(RObject::Integer(vals)) if vals.len() >= 2 => is_integer_sequence(vals),
        Some(RObject::Real(vals)) if vals.is_empty() => true,
        Some(RObject::Integer(vals)) if vals.is_empty() => true,
        Some(RObject::Logical(vals)) if vals.is_empty() => true,
        Some(RObject::String(vals)) if vals.is_empty() => true,
        Some(RObject::Complex(vals)) if vals.is_empty() => true,
        Some(RObject::Raw(vals)) if vals.is_empty() => true,
        Some(RObject::List(items)) if items.is_empty() => true,
        Some(RObject::Expression(items)) if items.is_empty() => true,
        _ => false,
    };
    // niceNames without showAttributes — names inline even when malformed
    // exactly as attr1's OK_NAMES-without-show_attr arm arranges, every
    // remaining attribute dropping out of the construction entirely.
    if !show_attr {
        if !forced_structure_names && let Some(names_id) = inline_names_id() {
            let names = names_of(names_id);
            if let Some(inline) = inline_named(names) {
                return inline;
            }
        }
        return deparse_base(ctx, heap, interner, value, depth);
    }
    // GNU's usable_nice_names exactly — no missing names, never the
    // c() keywords recursive/use.names on atomic vectors, and never an
    // entirely empty name vector.
    let usable_names = |names: &[InternedStr]| -> bool {
        if names.is_empty() || names.iter().all(|&id| interner.string_text(id).is_empty()) {
            return false;
        }
        let is_atomic = !matches!(
            heap.object(value),
            Some(RObject::List(_)) | Some(RObject::Expression(_))
        );
        names.iter().all(|&id| {
            let n = interner.string_text(id);
            n != "\0NA" && (!is_atomic || (n != "recursive" && n != "use.names"))
        })
    };
    // Names-only chains inline into their c()/list() construction exactly
    // as GNU when every name is representable there. A missing name cannot
    // label an element, so that lattice falls through to structure() with
    // the names attribute deparsed as data rather than inventing a NUL-
    // byte backtick label.
    let only_names = entries.iter().all(|(n, _)| n == "names");
    if only_names && nice_names && !forced_structure_names {
        let names = names_of(entries[0].1);
        if usable_names(names)
            && let Some(inline) = inline_named(names)
        {
            return inline;
        }
    }
    // GNU's absorption lattice exactly — representable names never print
    // among the trailing structure arguments, the base rendering carrying
    // them inline exactly as c()/list() arrange. Unrepresentable (missing)
    // names stay a trailing attribute instead. niceNames off never
    // absorbs exactly as the !NN && SA matrix entry arranges.
    let mut names_absorbed = false;
    let base = if nice_names
        && !forced_structure_names
        && let Some(names_id) = inline_names_id()
    {
        let names = names_of(names_id);
        if usable_names(names)
            && let Some(inline) = inline_named(names)
        {
            names_absorbed = true;
            inline
        } else {
            deparse_base_ignoring_names(ctx, heap, interner, value, depth)
        }
    } else {
        // The names never print twice — the structure() arguments carry
        // them as data exactly as GNU's trailing attribute lattice
        // arranges, so the base construction itself ignores them.
        deparse_base_ignoring_names(ctx, heap, interner, value, depth)
    };
    // GNU vector2buff clears NICE_NAMES while emitting the attributes
    // of named integer sequences and empty atomic vectors. For a 1D
    // array, names come from its first dimnames component.
    let mut attr_ctx = ctx;
    if forced_structure_names
        && !matches!(
            heap.object(value),
            Some(RObject::List(_) | RObject::Expression(_))
        )
        && inline_names_id().is_some_and(|id| id != ValueId::NIL)
    {
        attr_ctx.control &= !NICE_NAMES;
    }
    let mut parts: Vec<String> = vec![base];
    for (name, attr_value) in &entries {
        if name == "names" && names_absorbed {
            continue;
        }
        let rendered = deparse_at_depth(attr_ctx, heap, interner, *attr_value, depth + 1);
        // Attribute tags use string literals for non-syntactic names,
        // even when ordinary symbols are printed with backticks.
        if is_syntactic_name(name) {
            parts.push(format!("{name} = {rendered}"));
        } else {
            parts.push(format!(r#""{}" = {rendered}"#, deparse_escape_string(name)));
        }
    }
    format!("structure({})", parts.join(", "))
}

/// Element-wise deparse of an atomic vector for the named-inline
/// construction — scalar renderings exactly as GNU's c() entries.
fn deparse_elements(
    ctx: DeparseCtx<'_>,
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Vec<String> {
    let opts = ctx.control;
    match heap.object(value) {
        Some(RObject::Real(vals)) => deparse_real_elements(vals, opts, deparse_scipen(heap)).1,
        Some(RObject::Integer(vals)) => deparse_int_elements(vals, opts).1,
        Some(RObject::Logical(vals)) => vals
            .iter()
            .map(|&v| {
                if v == crate::object::NA_INTEGER {
                    "NA".to_string()
                } else if v != 0 {
                    "TRUE".to_string()
                } else {
                    "FALSE".to_string()
                }
            })
            .collect(),
        Some(RObject::String(vals)) => deparse_string_elements(heap, interner, vals, opts).1,
        Some(RObject::Complex(vals)) => {
            deparse_complex_elements(vals, opts, deparse_scipen(heap)).1
        }
        Some(RObject::Raw(vals)) => vals.iter().map(|v| format!("0x{v:02x}")).collect(),
        _ => Vec::new(),
    }
}

fn deparse_base(
    ctx: DeparseCtx<'_>,
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    depth: u32,
) -> String {
    // Promises deparse as their source expression exactly as GNU's call
    // lattice arranges — method dispatch forwarding carries the forced
    // promise in the visible call, and the original symbol answers the
    // attribution rendering `print.zz(x)` exactly as the oracle deparses.
    if let Some(RObject::Promise { expr, .. }) = heap.object(value) {
        let expr = crate::eval::unwrap_bytecode_expr(heap, *expr);
        return deparse_at_depth(ctx, heap, interner, expr, depth + 1);
    }

    // S4 objects deparse as their constructing new() call exactly as GNU —
    // class name first, slots in declaration order, plus `.Data = <payload>` (or positional payload for .S3Class
    // wrappers) when the object is not a pure S4Object.
    if !ctx.skip_s4
        && let Some(class_text) = s4_class_of(heap, interner, value)
    {
        let child_ctx = ctx.without_skip_s4();
        let attr_slots = s4_deparse_slots(ctx, heap, interner, value, &class_text);
        let is_pure_s4 = matches!(heap.object(value), Some(RObject::S4Object));
        let has_s3_class = attr_slots.iter().any(|(n, _)| n == ".S3Class");
        let mut parts: Vec<String> = Vec::new();
        if !is_pure_s4 && !has_s3_class {
            let mut payload_ctx = child_ctx;
            payload_ctx.skip_s4 = true;
            let payload_text =
                deparse_base_ignoring_names(payload_ctx, heap, interner, value, depth);
            parts.push(format!(".Data = {payload_text}"));
        }
        for (slot_name, slot_val) in &attr_slots {
            if !is_pure_s4
                && slot_name == "names"
                && matches!(heap.object(value), Some(RObject::List(_)))
            {
                continue;
            }
            if has_s3_class && slot_name == ".Environment" {
                continue;
            }
            let val_text = if matches!(
                heap.object(*slot_val),
                Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "\u{1}NULL\u{1}"
            ) {
                "NULL".to_string()
            } else {
                deparse_at_depth(child_ctx, heap, interner, *slot_val, depth + 1)
            };
            parts.push(format!("{} = {}", deparse_name(slot_name), val_text));
        }
        if !is_pure_s4 && has_s3_class {
            let mut payload_ctx = child_ctx;
            payload_ctx.skip_s4 = true;
            let payload_text =
                deparse_base_ignoring_names(payload_ctx, heap, interner, value, depth);
            parts.push(payload_text);
        }
        return format!(
            "new(\"{}\"{}{})",
            class_text,
            if parts.is_empty() { "" } else { ", " },
            parts.join(", ")
        );
    }
    if value == ValueId::MISSING {
        return String::new();
    }
    // Compact ranges have a constant-space rendering. Other providers
    // need a checked read at the point they are visited, including when
    // reached through a nested list during names coercion.
    if let Some(RObject::Altrep(provider)) = heap.object(value)
        && let Some(sequence) = provider.compact_integer_sequence()
    {
        return match sequence.length() {
            0 => "integer(0)".into(),
            1 => {
                let (surround, parts) = deparse_int_elements(&[sequence.first()], ctx.control);
                assemble_atomic(&parts, surround.then_some("as.integer"), false)
            }
            n => {
                let first = i64::from(sequence.first());
                let last = first + (n as i64 - 1) * i64::from(sequence.increment());
                format!("{first}:{last}")
            }
        };
    }
    if let Some(RObject::Altrep(provider)) = heap.object(value) {
        // Charge both the dense temporary and the formatting vector
        // before asking a provider for any elements.
        let width = match provider.logical_type() {
            crate::object::AltrepLogicalType::Integer
            | crate::object::AltrepLogicalType::Logical => size_of::<i32>(),
            crate::object::AltrepLogicalType::Real => size_of::<f64>(),
            crate::object::AltrepLogicalType::Unknown => 0,
        };
        let len = provider.len();
        let words = if len > 1 { size_of::<String>() } else { 0 };
        if !ctx.hold(heap, len.saturating_mul(width + words)) {
            return String::new();
        }
    }
    let read = match crate::prim::read_operand(heap, value) {
        Ok(read) => read,
        Err(error) => {
            ctx.failure.set(Some(match error {
                EvalError::TypeError(reason) => reason,
                _ => "invalid ALTREP representation",
            }));
            return String::new();
        }
    };
    match read.as_deref() {
        // Non-syntactic names quote through backticks exactly as GNU's
        // deparse validity discipline. The empty symbol (R_MissingArg)
        // deparses as empty text rather than `` exactly as GNU's deparse.c.
        Some(RObject::Symbol { name, .. }) => {
            let sym_name = interner.symbol_name(*name);
            if sym_name.is_empty() {
                String::new()
            } else {
                let rendered = ctx.symbol(sym_name);
                if depth > 0 && ctx.control & QUOTEEXPRESSIONS != 0 {
                    format!("quote({rendered})")
                } else {
                    rendered
                }
            }
        }
        // Expression vectors deparse inside the expression() wrapper with
        // each element comma-separated exactly as GNU's print shape.
        Some(RObject::Expression(items)) => {
            if items.is_empty() {
                return "expression()".to_string();
            }
            let mut expr_ctx = ctx;
            expr_ctx.control &= !(QUOTEEXPRESSIONS | SHOWATTRIBUTES | DELAYPROMISES);
            let parts: Vec<String> = items
                .iter()
                .map(|item| deparse_at_depth(expr_ctx, heap, interner, *item, depth + 1))
                .collect();
            format!("expression({LAYOUT_FIRST_ELEMENT}{})", parts.join(", "))
        }
        Some(RObject::Language { car, cdr, .. }) => {
            let is_tilde = matches!(
                heap.object(*car),
                Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "~"
            );
            let do_quote = depth > 0 && (ctx.control & QUOTEEXPRESSIONS != 0) && !is_tilde;
            let mut lang_ctx = ctx;
            if ctx.control & QUOTEEXPRESSIONS != 0 {
                if is_tilde {
                    lang_ctx.control &= !QUOTEEXPRESSIONS;
                } else {
                    lang_ctx.control &= !(QUOTEEXPRESSIONS | SHOWATTRIBUTES | DELAYPROMISES);
                }
            }
            let rendered = deparse_language(lang_ctx, heap, interner, *car, *cdr, depth);
            if do_quote {
                format!("quote({rendered})")
            } else {
                rendered
            }
        }
        Some(RObject::Real(vals)) if vals.len() == 1 => {
            let opts = ctx.control;
            let (surround, parts) = deparse_real_elements(vals, opts, deparse_scipen(heap));
            assemble_atomic(&parts, surround.then_some("as.double"), false)
        }
        Some(RObject::Integer(vals)) if vals.len() == 1 => {
            let opts = ctx.control;
            let (surround, parts) = deparse_int_elements(vals, opts);
            assemble_atomic(&parts, surround.then_some("as.integer"), false)
        }
        Some(RObject::Logical(vals)) if vals.len() == 1 => {
            if vals[0] == crate::object::NA_INTEGER {
                "NA".to_string()
            } else if vals[0] != 0 {
                "TRUE".to_string()
            } else {
                "FALSE".to_string()
            }
        }
        Some(RObject::String(vals)) if vals.len() == 1 => {
            let text = interner.string_text(vals[0]);
            if text == "\0NA" {
                scalar_missing_string(ctx.control).to_owned()
            } else {
                character_literal(heap, interner, vals[0])
            }
        }
        Some(RObject::Complex(vals)) if vals.len() == 1 => {
            let opts = ctx.control;
            let (surround, parts) = deparse_complex_elements(vals, opts, deparse_scipen(heap));
            assemble_atomic(&parts, surround.then_some("as.complex"), false)
        }
        // GNU's raw lattice round-trips through as.raw(0xhh) exactly as
        // deparse.c arranges, including the c() payload for vectors.
        Some(RObject::Raw(vals)) if vals.len() == 1 => {
            format!("as.raw(0x{:02x})", vals[0])
        }
        // Zero-length atomic vectors deparse through their typed
        // constructor exactly as GNU — integer(0), numeric(0) — the
        // roundtrip reconstructing the precise type.
        Some(RObject::Real(vals)) if vals.is_empty() => "numeric(0)".to_string(),
        Some(RObject::Integer(vals)) if vals.is_empty() => "integer(0)".to_string(),
        Some(RObject::Logical(vals)) if vals.is_empty() => "logical(0)".to_string(),
        Some(RObject::String(vals)) if vals.is_empty() => "character(0)".to_string(),
        Some(RObject::Complex(vals)) if vals.is_empty() => "complex(0)".to_string(),
        Some(RObject::Raw(vals)) if vals.is_empty() => "raw(0)".to_string(),
        Some(RObject::Nil) => "NULL".to_string(),
        // The empty environment has no arena slot but still deparses
        // as an unsourceable environment, including inside a list.
        None if value == ValueId::EMPTY_ENV => "<environment>".to_string(),
        // The NIL sentinel itself — parse produces it for the NULL literal
        // exactly as GNU's R_NilValue deparses.
        None => "NULL".to_string(),
        // Multi-element atomic vectors deparse to their c() construction
        // exactly as GNU — each element rendering through the scalar forms.
        Some(RObject::Real(vals)) if !vals.is_empty() => {
            let opts = ctx.control;
            let (surround, parts) = deparse_real_elements(vals, opts, deparse_scipen(heap));
            assemble_atomic(&parts, surround.then_some("as.double"), true)
        }
        Some(RObject::Integer(vals)) if !vals.is_empty() => {
            // GNU's consecutive-sequence compaction exactly: integer
            // vectors stepping by one deparse through the colon
            // construction — dim = 2:3 rather than c(2L, 3L).
            if is_integer_sequence(vals) {
                format!("{}:{}", vals[0], vals[vals.len() - 1])
            } else {
                let opts = ctx.control;
                let (surround, parts) = deparse_int_elements(vals, opts);
                assemble_atomic(&parts, surround.then_some("as.integer"), true)
            }
        }
        Some(RObject::Logical(vals)) if !vals.is_empty() => {
            let parts: Vec<String> = vals
                .iter()
                .map(|&v| {
                    if v == crate::object::NA_INTEGER {
                        "NA".to_string()
                    } else if v != 0 {
                        "TRUE".to_string()
                    } else {
                        "FALSE".to_string()
                    }
                })
                .collect();
            format!("c{LAYOUT_ATOMIC_C}({})", parts.join(", "))
        }
        Some(RObject::String(vals)) if !vals.is_empty() => {
            let opts = ctx.control;
            let (surround, parts) = deparse_string_elements(heap, interner, vals, opts);
            assemble_atomic(&parts, surround.then_some("as.character"), true)
        }
        Some(RObject::Complex(vals)) if !vals.is_empty() => {
            let opts = ctx.control;
            let (surround, parts) = deparse_complex_elements(vals, opts, deparse_scipen(heap));
            assemble_atomic(&parts, surround.then_some("as.complex"), true)
        }
        Some(RObject::Raw(vals)) if !vals.is_empty() => {
            let parts: Vec<String> = vals.iter().map(|v| format!("0x{v:02x}")).collect();
            format!("as.raw(c({}))", parts.join(", "))
        }
        // Generic vectors deparse through their list() construction
        // exactly as GNU — each element deparsed comma-separated, NULL
        // rendering bare, names attaching as `name = value` entries.
        Some(RObject::List(items)) => {
            let names = crate::attrib::get_attrib(heap, interner, value, "names")
                .and_then(|id| match heap.object(id) {
                    Some(RObject::String(names)) => Some(names.as_slice()),
                    _ => None,
                })
                .unwrap_or_default();
            let parts: Vec<String> = items
                .iter()
                .enumerate()
                .map(|(index, item)| {
                    let body = deparse_at_depth(ctx, heap, interner, *item, depth + 1);
                    match names.get(index).map(|name| interner.string_text(*name)) {
                        Some(n) if !n.is_empty() => format!("{} = {body}", deparse_name(n)),
                        _ => body,
                    }
                })
                .collect();
            format!("list({LAYOUT_FIRST_ELEMENT}{})", parts.join(", "))
        }
        Some(RObject::Pairlist { .. }) => {
            let mut nodes: Vec<(ValueId, Option<String>)> = Vec::new();
            let mut cursor = value;
            let mut has_missing = false;
            let len = ctx.spine_len(heap, cursor);
            if !ctx.hold(
                heap,
                len.saturating_mul(size_of::<(ValueId, Option<String>)>() + size_of::<String>()),
            ) {
                return String::new();
            }
            for _ in 0..len {
                match heap.object(cursor) {
                    Some(RObject::Pairlist { car, cdr, tag }) => {
                        let is_missing = *car == crate::id::ValueId::MISSING
                            || matches!(heap.object(*car), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty());
                        if is_missing {
                            has_missing = true;
                        }
                        let tag_name = match heap.object(*tag) {
                            Some(RObject::Symbol { name, .. }) => {
                                let text = interner.symbol_name(*name).to_string();
                                if text.is_empty() { None } else { Some(text) }
                            }
                            _ => None,
                        };
                        nodes.push((*car, tag_name));
                        cursor = *cdr;
                    }
                    _ => break,
                }
            }
            let mut parts: Vec<String> = Vec::with_capacity(nodes.len());
            for (car, tag_name) in nodes {
                let is_missing = car == crate::id::ValueId::MISSING
                    || matches!(heap.object(car), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty());
                let val_text = if is_missing {
                    String::new()
                } else {
                    deparse_at_depth(ctx, heap, interner, car, depth + 1)
                };
                match tag_name {
                    Some(t) => parts.push(format!("{} = {}", deparse_name(&t), val_text)),
                    None => parts.push(val_text),
                }
            }
            if has_missing {
                format!("as.pairlist(alist{LAYOUT_NO_BREAK}({}))", parts.join(", "))
            } else {
                format!("pairlist{LAYOUT_NO_BREAK}({})", parts.join(", "))
            }
        }
        Some(RObject::Primitive(id)) => {
            let id = *id;
            let mut found_name: Option<String> = None;
            if let Some(base_id) = heap.packages.base_env_id
                && let Some(RObject::Environment { frame, .. }) = heap.object(base_id)
            {
                let mut check = |sym, val| {
                    if found_name.is_none()
                        && matches!(heap.object(val), Some(RObject::Primitive(pid)) if *pid == id)
                    {
                        found_name = Some(interner.symbol_name(sym).to_string());
                    }
                };
                match frame {
                    crate::object::EnvFrame::Hash(map) => {
                        for (sym, binding) in map.entries() {
                            check(sym, binding.value);
                        }
                    }
                    other => {
                        if let Some(entries) = other.ordered_bindings() {
                            for (sym, binding) in entries {
                                check(*sym, binding.value);
                            }
                        }
                    }
                }
            }
            match found_name {
                Some(name) => format!(".Primitive(\"{name}\")"),
                None => "?".to_string(),
            }
        }
        // GNU's CLOSXP lattice exactly as deparse.c arranges: `function (`
        // then the formals with their defaults, the closing `) ` carrying
        // its trailing space, a line break, then the body — brace bodies
        // expanding one statement per indented line. The environment
        // never surfaces exactly as the deparse lattice arranges; only
        // print.c's PrintClosure appends it.
        Some(RObject::Closure { formals, body, .. }) => {
            let mut clos_ctx = ctx;
            clos_ctx.control &= !(QUOTEEXPRESSIONS | SHOWATTRIBUTES | DELAYPROMISES | USESOURCE);
            let mut formal_parts: Vec<String> = Vec::new();
            let mut cursor = *formals;
            let len = ctx.spine_len(heap, cursor);
            if !ctx.hold(heap, len.saturating_mul(size_of::<String>())) {
                return String::new();
            }
            for _ in 0..len {
                match heap.object(cursor) {
                    Some(RObject::Pairlist { car, cdr, tag }) => {
                        let name = match heap.object(*tag) {
                            Some(RObject::Symbol { name, .. }) => {
                                interner.symbol_name(*name).to_string()
                            }
                            _ => String::new(),
                        };
                        let is_missing = *car == crate::id::ValueId::MISSING
                            || matches!(heap.object(*car), Some(RObject::Nil))
                            || matches!(heap.object(*car), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty());
                        if is_missing {
                            formal_parts.push(ctx.tag(&name));
                        } else {
                            formal_parts.push(format!(
                                "{} = {}",
                                ctx.tag(&name),
                                deparse_at_depth(clos_ctx, heap, interner, *car, depth + 1)
                            ));
                        }
                        cursor = *cdr;
                    }
                    _ => break,
                }
            }
            format!(
                "function ({}) {}{}",
                formal_parts.join(", "),
                LAYOUT_NL,
                deparse_closure_body(clos_ctx, heap, interner, *body, depth)
            )
        }
        // GNU's environment rendering exactly as deparse.c arranges — the
        // placeholder never reconstructs, the sourceable flag dropping.
        Some(RObject::Environment { .. }) => "<environment>".to_string(),
        Some(RObject::S4Object) if !heap.get(value).is_some_and(|slot| slot.flags.s4) => {
            ".OBJSXP()".to_string()
        }
        Some(RObject::S4Object) => "getClass(\"S4\")@prototype".to_string(),
        _ => "?".to_string(),
    }
}

/// GNU base-environment primitive bindings exactly — the symbols whose
/// base binding is BUILTINSXP/SPECIALSXP at deparse time (cat/paste and
/// their fellow R-level wrappers deliberately absent), deciding
/// PP_FUNCALL's inlist frame against user closure calls exactly as
/// deparse.c arranges.
static GNU_PRIMITIVE_NAMES: &[&str] = &[
    "!",
    "!=",
    "$",
    "$<-",
    "%%",
    "%*%",
    "%/%",
    "&",
    "&&",
    "(",
    "*",
    "+",
    "-",
    "...elt",
    "...length",
    "...names",
    ".C",
    ".Call",
    ".Call.graphics",
    ".External",
    ".External.graphics",
    ".External2",
    ".Fortran",
    ".Internal",
    ".Primitive",
    ".cache_class",
    ".class2",
    ".isMethodsDispatchOn",
    ".primTrace",
    ".primUntrace",
    ".subset",
    ".subset2",
    "/",
    ":",
    "::",
    ":::",
    "<",
    "<-",
    "<<-",
    "<=",
    "=",
    "==",
    ">",
    ">=",
    "@",
    "@<-",
    "Arg",
    "Conj",
    "Exec",
    "Im",
    "Mod",
    "Re",
    "Tailcall",
    "UseMethod",
    "[",
    "[<-",
    "[[",
    "[[<-",
    "^",
    "abs",
    "acos",
    "acosh",
    "all",
    "any",
    "anyNA",
    "as.call",
    "as.character",
    "as.complex",
    "as.double",
    "as.environment",
    "as.integer",
    "as.logical",
    "as.numeric",
    "as.raw",
    "asin",
    "asinh",
    "atan",
    "atanh",
    "attr",
    "attr<-",
    "attributes",
    "attributes<-",
    "baseenv",
    "break",
    "browser",
    "c",
    "call",
    "ceiling",
    "class",
    "class<-",
    "cos",
    "cosh",
    "cospi",
    "crossprod",
    "cummax",
    "cummin",
    "cumprod",
    "cumsum",
    "cumvar",
    "declare",
    "digamma",
    "dim",
    "dim<-",
    "dimnames",
    "dimnames<-",
    "emptyenv",
    "enc2native",
    "enc2utf8",
    "environment<-",
    "exp",
    "expm1",
    "expression",
    "floor",
    "for",
    "forceAndCall",
    "function",
    "gamma",
    "gc.time",
    "globalenv",
    "if",
    "interactive",
    "invisible",
    "is.array",
    "is.atomic",
    "is.call",
    "is.character",
    "is.complex",
    "is.double",
    "is.environment",
    "is.expression",
    "is.finite",
    "is.function",
    "is.infinite",
    "is.integer",
    "is.language",
    "is.list",
    "is.logical",
    "is.matrix",
    "is.na",
    "is.name",
    "is.nan",
    "is.null",
    "is.numeric",
    "is.object",
    "is.pairlist",
    "is.raw",
    "is.recursive",
    "is.single",
    "is.symbol",
    "isS4",
    "lazyLoadDBfetch",
    "length",
    "length<-",
    "levels<-",
    "lgamma",
    "list",
    "log",
    "log10",
    "log1p",
    "log2",
    "max",
    "min",
    "missing",
    "names",
    "names<-",
    "nargs",
    "next",
    "nzchar",
    "oldClass",
    "oldClass<-",
    "on.exit",
    "pos.to.env",
    "proc.time",
    "prod",
    "quote",
    "range",
    "rep",
    "repeat",
    "retracemem",
    "return",
    "round",
    "seq.int",
    "seq_along",
    "seq_len",
    "sign",
    "signif",
    "sin",
    "sinh",
    "sinpi",
    "sqrt",
    "standardGeneric",
    "storage.mode<-",
    "substitute",
    "sum",
    "switch",
    "tan",
    "tanh",
    "tanpi",
    "tcrossprod",
    "tracemem",
    "trigamma",
    "trunc",
    "unCfillPOSIXlt",
    "unclass",
    "untracemem",
    "while",
    "xtfrm",
    "{",
    "|",
    "||",
    "~",
];

fn deparse_language(
    ctx: DeparseCtx<'_>,
    heap: &Heap,
    interner: &SymbolInterner,
    car: ValueId,
    cdr: ValueId,
    depth: u32,
) -> String {
    let inherited = ctx;
    let ctx = DeparseCtx {
        left_operand: false,
        ..ctx
    };
    let op_text = match heap.object(car) {
        Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
        _ => None,
    };
    // Collect the argument expressions in order.
    let mut items: Vec<ValueId> = Vec::new();
    let mut item_tags: Vec<Option<String>> = Vec::new();
    let mut cursor = cdr;
    let len = ctx.spine_len(heap, cursor);
    if !ctx.hold(
        heap,
        len.saturating_mul(size_of::<ValueId>() + size_of::<Option<String>>()),
    ) {
        return String::new();
    }
    for _ in 0..len {
        match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag, .. }) => {
                items.push(*car);
                let tag_text = match heap.object(*tag) {
                    Some(RObject::Symbol { name, .. }) => {
                        let text = interner.symbol_name(*name).to_string();
                        if text.is_empty() { None } else { Some(text) }
                    }
                    _ => None,
                };
                item_tags.push(tag_text);
                cursor = *cdr;
            }
            _ => break,
        }
    }
    // GNU's inlist lattice exactly as deparse.c arranges: only PP_FUNCALL
    // and PP_FOREIGN frames — builtin/special-headed calls — increment
    // inlist; user closure calls leave it clear, so a nested `if` inside a
    // closure call's arguments still takes the structural curly line
    // break exactly as cat()/paste() arrange against c()/list().
    let head_is_primitive = match &op_text {
        Some(name) => GNU_PRIMITIVE_NAMES.binary_search(&name.as_str()).is_ok(),
        None => false,
    };
    let render_call_items = |items: &[ValueId], item_tags: &[Option<String>]| {
        let item_ctx = if head_is_primitive {
            ctx.enter_inlist()
        } else {
            ctx
        };
        items
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let value_text = if *v == crate::id::ValueId::MISSING {
                    String::new()
                } else {
                    deparse_at_depth(item_ctx, heap, interner, *v, depth + 1)
                };
                match item_tags.get(i).cloned().flatten() {
                    Some(tag) => format!("{} = {}", ctx.tag(&tag), value_text),
                    None => value_text,
                }
            })
            .collect::<Vec<String>>()
    };
    if op_text.is_none() {
        let head = deparse_at_depth(ctx, heap, interner, car, depth + 1);
        let arguments = render_call_items(&items, &item_tags).join(", ");
        return if parenthesize_caller(heap, interner, car) {
            format!("({head})({arguments})")
        } else {
            format!("{head}({arguments})")
        };
    }
    let op_text = op_text.expect("symbol-headed language object");
    if matches!(op_text.as_str(), "break" | "next") {
        return op_text;
    }
    if op_text == "if" && (items.len() == 2 || items.len() == 3) {
        let cond = deparse_at_depth(ctx, heap, interner, items[0], depth + 1);
        let breakable = ctx.inside_curly() && !ctx.inside_inlist();
        let brace_body = |item: crate::id::ValueId| -> bool {
            match heap.object(item) {
                Some(RObject::Language { car, .. }) => match heap.object(*car) {
                    Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name) == "{",
                    _ => false,
                },
                _ => false,
            }
        };
        let lookahead = brace_body(items[1]);
        if !breakable {
            let yes = deparse_at_depth(ctx, heap, interner, items[1], depth + 1);
            if items.len() == 3 {
                let no = deparse_at_depth(ctx, heap, interner, items[2], depth + 1);
                return format!("if ({}) {} else {}", cond, yes, no);
            }
            return format!("if ({}) {}", cond, yes);
        }
        let mut out = format!("if ({cond}) ");
        if !lookahead {
            out.push(LAYOUT_NL);
            out.push(LAYOUT_INC);
        }
        out.push_str(&deparse_at_depth(ctx, heap, interner, items[1], depth + 1));
        if items.len() == 3 {
            out.push(LAYOUT_NL);
            if !lookahead {
                out.push(LAYOUT_DEC);
            }
            out.push_str("else ");
            out.push_str(&deparse_at_depth(ctx, heap, interner, items[2], depth + 1));
        } else if !lookahead {
            out.push(LAYOUT_DEC);
        }
        return out;
    }
    if op_text == "{" {
        if items.is_empty() {
            return format!("{{{LAYOUT_INC}{LAYOUT_NL}{LAYOUT_DEC}}}");
        }
        let mut out = String::from("{");
        out.push(LAYOUT_INC);
        out.push(LAYOUT_NL);
        let item_ctx = ctx.enter_curly();
        for item in &items {
            let rendered = deparse_at_depth(item_ctx, heap, interner, *item, depth + 1);
            out.push_str(&rendered);
            out.push(LAYOUT_NL);
        }
        out.push(LAYOUT_DEC);
        out.push('}');
        return out;
    }
    if op_text == "while" && items.len() == 2 {
        return format!(
            "while ({}) {}",
            deparse_at_depth(ctx, heap, interner, items[0], depth + 1),
            deparse_at_depth(ctx, heap, interner, items[1], depth + 1)
        );
    }
    if op_text == "for" && items.len() == 3 {
        return format!(
            "for ({} in {}) {}",
            deparse_at_depth(ctx, heap, interner, items[0], depth + 1),
            deparse_at_depth(ctx, heap, interner, items[1], depth + 1),
            deparse_at_depth(ctx, heap, interner, items[2], depth + 1)
        );
    }
    if op_text == "repeat" && items.len() == 1 {
        return format!(
            "repeat {}",
            deparse_at_depth(ctx, heap, interner, items[0], depth + 1)
        );
    }
    if op_text == "(" && items.len() == 1 {
        return format!(
            "({})",
            deparse_at_depth(ctx, heap, interner, items[0], depth + 1)
        );
    }
    let missing_or_empty =
        |heap: &Heap, interner: &SymbolInterner, item: crate::id::ValueId| -> String {
            if item == ValueId::NIL
                || item == ValueId::MISSING
                || matches!(heap.object(item), Some(RObject::Nil))
            {
                return String::new();
            }
            if let Some(RObject::Symbol { name, .. }) = heap.object(item) {
                let text = interner.symbol_name(*name).to_string();
                if text.is_empty() {
                    return String::new();
                }
            }
            deparse_at_depth(ctx, heap, interner, item, depth + 1)
        };
    if op_text == "[" && !items.is_empty() {
        let target = deparse_at_depth(ctx, heap, interner, items[0], depth + 1);
        let indices: Vec<String> = items[1..]
            .iter()
            .enumerate()
            .map(|(offset, item)| {
                let text = missing_or_empty(heap, interner, *item);
                match item_tags.get(offset + 1).cloned().flatten() {
                    Some(tag) => format!("{} = {}", ctx.tag(&tag), text),
                    None => text,
                }
            })
            .collect();
        return format!("{}[{}]", target, indices.join(", "));
    }
    if op_text == "[[" && !items.is_empty() {
        let target = deparse_at_depth(ctx, heap, interner, items[0], depth + 1);
        let indices: Vec<String> = items[1..]
            .iter()
            .enumerate()
            .map(|(offset, item)| {
                let text = missing_or_empty(heap, interner, *item);
                match item_tags.get(offset + 1).cloned().flatten() {
                    Some(tag) => format!("{} = {}", ctx.tag(&tag), text),
                    None => text,
                }
            })
            .collect();
        return format!("{}[[{}]]", target, indices.join(", "));
    }
    if op_text == "$" && items.len() == 2 {
        let target = deparse_at_depth(ctx, heap, interner, items[0], depth + 1);
        let member = match heap.object(items[1]) {
            Some(RObject::String(vals)) if !vals.is_empty() => {
                let text = interner.string_text(vals[0]).to_string();
                if is_syntactic_name(&text) {
                    text
                } else {
                    format!("`{}`", text)
                }
            }
            _ => deparse_at_depth(ctx, heap, interner, items[1], depth + 1),
        };
        return format!("{}${}", target, member);
    }
    if op_text == "@" && items.len() == 2 {
        let target = deparse_at_depth(ctx, heap, interner, items[0], depth + 1);
        let member = match heap.object(items[1]) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
            Some(RObject::String(vals)) if !vals.is_empty() => {
                interner.string_text(vals[0]).to_string()
            }
            _ => deparse_at_depth(ctx, heap, interner, items[1], depth + 1),
        };
        return format!("{}@{}", target, member);
    }
    if matches!(op_text.as_str(), "::" | ":::") && items.len() == 2 {
        let pkg = match heap.object(items[0]) {
            Some(RObject::Symbol { name, .. }) => ctx.symbol(interner.symbol_name(*name)),
            Some(RObject::String(vals)) if !vals.is_empty() => {
                ctx.symbol(interner.string_text(vals[0]))
            }
            _ => deparse_at_depth(ctx, heap, interner, items[0], depth + 1),
        };
        let member = match heap.object(items[1]) {
            Some(RObject::Symbol { name, .. }) => ctx.symbol(interner.symbol_name(*name)),
            Some(RObject::String(vals)) if !vals.is_empty() => {
                ctx.symbol(interner.string_text(vals[0]))
            }
            _ => deparse_at_depth(ctx, heap, interner, items[1], depth + 1),
        };
        return format!("{pkg}{op_text}{member}");
    }
    const INFIX: &[&str] = &[
        ":", "+", "-", "*", "/", "^", "<", ">", "<=", ">=", "==", "!=", "|", "&", "~", "=", "<-",
        "<<-", ":=", "|>", "||", "&&",
    ];
    if op_text == "%*%" && items.len() == 1 {
        return format!(
            "%*%{}",
            deparse_operand(ctx, heap, interner, items[0], 9, false, depth)
        );
    }
    if items.len() == 2
        && (INFIX.contains(&op_text.as_str())
            || percent_infix(&op_text, item_tags.iter().any(Option::is_some)))
    {
        let spaced = !matches!(op_text.as_str(), ":" | "/" | "^" | "%%" | "%/%");
        let prec = infix_precedence(&op_text);
        let left = deparse_operand(
            DeparseCtx {
                left_operand: true,
                ..ctx
            },
            heap,
            interner,
            items[0],
            prec,
            op_text == "^",
            depth,
        );
        let right = deparse_operand(
            inherited,
            heap,
            interner,
            items[1],
            prec,
            op_text != "^",
            depth,
        );
        if spaced {
            let width_mark = if spaced_pp_binary_width_breaks(&op_text) {
                LAYOUT_BIN_OP.to_string()
            } else {
                String::new()
            };
            return format!("{LAYOUT_BIN_INC}{left} {op_text}{width_mark} {right}{LAYOUT_BIN_DEC}");
        } else {
            return format!(
                "{LAYOUT_BIN_INC}{}{}{}{LAYOUT_BIN_DEC}",
                left, op_text, right
            );
        }
    }
    if op_text == "function" && items.len() >= 2 {
        let mut formal_parts: Vec<String> = Vec::new();
        let mut cursor = items[0];
        let len = ctx.spine_len(heap, cursor);
        if !ctx.hold(heap, len.saturating_mul(size_of::<String>())) {
            return String::new();
        }
        for _ in 0..len {
            match heap.object(cursor) {
                Some(RObject::Pairlist { car, cdr, tag }) => {
                    let name = match heap.object(*tag) {
                        Some(RObject::Symbol { name, .. }) => {
                            interner.symbol_name(*name).to_string()
                        }
                        _ => String::new(),
                    };
                    let is_missing = *car == crate::id::ValueId::MISSING
                        || matches!(heap.object(*car), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty())
                        || matches!(heap.object(*car), Some(RObject::Nil));
                    if is_missing {
                        formal_parts.push(ctx.tag(&name));
                    } else {
                        formal_parts.push(format!(
                            "{} = {}",
                            ctx.tag(&name),
                            deparse_at_depth(ctx, heap, interner, *car, depth + 1)
                        ));
                    }
                    cursor = *cdr;
                }
                _ => break,
            }
        }
        let body = deparse_at_depth(ctx, heap, interner, items[1], depth + 1);
        return format!("function({}) {}", formal_parts.join(", "), body);
    }
    const UNARY: &[&str] = &["-", "+", "!", "~"];
    if UNARY.contains(&op_text.as_str()) && items.len() == 1 {
        let unary_prec = match op_text.as_str() {
            "-" | "+" => 11,
            "!" => 5,
            "~" => 2,
            _ => unreachable!("operator membership checked above"),
        };
        let operand = deparse_operand(
            inherited, heap, interner, items[0], unary_prec, false, depth,
        );
        return format!("{}{}", op_text, operand);
    }
    if op_text == "(" {
        return format!(
            "({})",
            items
                .first()
                .map(|v| deparse_at_depth(ctx, heap, interner, *v, depth + 1))
                .unwrap_or_default()
        );
    }
    if op_text == "{" {
        let inner: Vec<String> = items
            .iter()
            .map(|v| deparse_at_depth(ctx, heap, interner, *v, depth + 1))
            .collect();
        return format!("{{{}}}", inner.join("; "));
    }
    let rendered = render_call_items(&items, &item_tags);
    format!("{}({})", deparse_name(&op_text), rendered.join(", "))
}

/// The closure-body rendering exactly as deparse.c's writeline lattice
/// arranges — the general control-form layout carries brace blocks one
/// statement per indented line, the signature's line break already
/// emitted exactly as the CLOSXP case arranges.
fn deparse_closure_body(
    ctx: DeparseCtx<'_>,
    heap: &Heap,
    interner: &SymbolInterner,
    body: ValueId,
    depth: u32,
) -> String {
    deparse_at_depth(ctx, heap, interner, body, depth + 1)
}

/// deparse.c uses names(getClassDef(class)@slots), in declaration
/// order. Extra attributes are visible to str(), but are neither new()
/// arguments nor inputs to the incomplete-deparse warning.
fn s4_deparse_slots(
    ctx: DeparseCtx<'_>,
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    class: &str,
) -> Vec<(String, ValueId)> {
    if heap.eval.s4_classes.contains_key(class) {
        return crate::attrib::s4_all_slots(heap, class)
            .into_iter()
            .filter_map(|(name, _)| {
                let slot = crate::attrib::get_attrib_public(heap, interner, value, &name)?;
                Some((name, slot))
            })
            .collect();
    }
    // Imported objects can lack a local class definition.
    let mut cursor = heap
        .get(value)
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    let mut attrs: Vec<(String, ValueId)> = Vec::new();
    for _ in 0..ctx.spine_len(heap, cursor) {
        match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => {
                if let Some(RObject::Symbol { name, .. }) = heap.object(*tag) {
                    let attr_name = interner.symbol_name(*name).to_string();
                    if attr_name != "class" && attr_name != "srcref" {
                        attrs.push((attr_name, *car));
                    }
                }
                cursor = *cdr;
            }
            _ => break,
        }
    }
    attrs
}

/// The object's class when it names an S4 object — honoring the S4 flag
/// first (matching GNU's IS_S4_OBJECT) and falling back to registered S4
/// classes.
fn s4_class_of(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Option<String> {
    let attrib = crate::attrib::get_attrib_public(heap, interner, value, "class")?;
    if let Some(RObject::String(vals)) = heap.object(attrib) {
        if heap.get(value).is_some_and(|slot| slot.flags.s4)
            && let Some(first) = vals.first()
        {
            return Some(interner.string_text(*first).to_string());
        }
        for v in vals.iter() {
            let text = interner.string_text(*v).to_string();
            if heap.eval.s4_classes.contains_key(&text) {
                return Some(text);
            }
        }
    }
    None
}

fn is_integer_sequence(values: &[i32]) -> bool {
    let [first, second, ..] = values else {
        return false;
    };
    let step = i64::from(*second) - i64::from(*first);
    step.abs() == 1
        && !values.contains(&crate::object::NA_INTEGER)
        && values
            .windows(2)
            .all(|pair| i64::from(pair[1]) - i64::from(pair[0]) == step)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heap::Heap;
    use crate::intern::SymbolInterner;

    #[test]
    fn data_constructor_width_uses_bytes_and_respects_the_exact_cutoff() {
        let heap = Heap::new();
        let deparse_wrap_cutoff =
            |text: &str, width| super::deparse_wrap_cutoff(&heap, text.to_string(), width).unwrap();
        let list = format!("list(é = list({LAYOUT_FIRST_ELEMENT}1))");
        assert_eq!(deparse_wrap_cutoff(&list, 15), "list(é = list(1))");
        assert_eq!(deparse_wrap_cutoff(&list, 14), "list(é = list(\n    1))");
        assert_eq!(
            deparse_wrap_cutoff("list(é = list(1))", 14),
            "list(é = list(1))"
        );
        let vector = format!("c{LAYOUT_ATOMIC_C}(1, 2)");
        assert_eq!(deparse_wrap_cutoff(&vector, 6), "c(1, 2)");
    }

    #[test]
    fn deparse_deep_lists_and_back_edges() {
        let mut heap = Heap::new();
        let interner = SymbolInterner::new();
        let one = heap.alloc(RObject::Integer(vec![1]));
        let first = heap.alloc(RObject::List(vec![one]));
        let mut root = first;
        for _ in 1..2048 {
            root = heap.alloc(RObject::List(vec![root]));
        }
        let render = |heap: &Heap| {
            try_deparse_with_width_control(heap, &interner, root, true, 500, DEFAULT_DEPARSE_OPTS)
        };
        assert_eq!(
            render(&heap)
                .unwrap()
                .split_whitespace()
                .collect::<String>(),
            format!("{}1L{}", "list(".repeat(2048), ")".repeat(2048))
        );
        assert!(deparse_is_sourceable(
            &heap,
            &interner,
            root,
            DEFAULT_DEPARSE_OPTS
        ));
        let Some(RObject::List(items)) = heap.object_mut(first) else {
            panic!()
        };
        items[0] = root;
        assert!(matches!(
            render(&heap),
            Err(EvalError::TypeError("cannot deparse a cyclic object"))
        ));
        assert!(!deparse_is_sourceable(
            &heap,
            &interner,
            root,
            DEFAULT_DEPARSE_OPTS
        ));
    }

    #[test]
    fn standalone_walk_ignores_stale_evaluator_stack_bounds() {
        let mut heap = Heap::new();
        let interner = SymbolInterner::new();
        let one = heap.alloc(RObject::Integer(vec![1]));
        heap.limits.eval_stack_thread_remaining = 1;
        assert_eq!(deparse(&heap, &interner, one), "1L");

        heap.limits.eval_depth = 1;
        heap.limits.eval_stack_base = crate::eval::stack_watermark();
        assert!(matches!(
            try_deparse_with_control(&heap, &interner, one, DEFAULT_DEPARSE_OPTS),
            Err(EvalError::TypeError("deparse nesting too deep"))
        ));
    }

    #[test]
    fn deparse_stack_budget_rejects_partial_results() {
        let mut heap = Heap::new();
        let interner = SymbolInterner::new();
        let one = heap.alloc(RObject::Integer(vec![1]));
        let shallow = heap.alloc(RObject::List(vec![one, one]));
        let mut root = shallow;
        for _ in 0..4096 {
            root = heap.alloc(RObject::List(vec![root, one]));
        }
        heap.limits.eval_stack_budget = Some(DEPARSE_STACK_RESERVE + 64 * 1024);
        assert!(matches!(
            try_deparse_with_control(&heap, &interner, root, DEFAULT_DEPARSE_OPTS),
            Err(EvalError::TypeError("deparse nesting too deep"))
        ));
        assert!(!deparse_is_sourceable(
            &heap,
            &interner,
            root,
            DEFAULT_DEPARSE_OPTS
        ));
        assert_eq!(deparse(&heap, &interner, root), "...");
        assert_eq!(deparse(&heap, &interner, shallow), "list(1L, 1L)");
    }

    #[test]
    fn escaped_quotes_keep_wide_literals_intact_inside_lists() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let text = format!("a\"{}, y", "x".repeat(513));
        let id = interner.intern_string(&text);
        let scalar = heap.alloc(RObject::String(vec![id]));
        let list = heap.alloc(RObject::List(vec![scalar]));
        let expected = format!(r#""a\"{}, y""#, "x".repeat(513));
        let rendered =
            try_deparse_with_width_control(&heap, &interner, list, true, 500, 0).unwrap();
        assert_eq!(rendered, format!("list({expected})"));
        heap.limits.memory_cap_bytes = Some(heap.payload_bytes() + expected.len());
        assert_eq!(
            try_deparse_with_control(&heap, &interner, scalar, 0).unwrap(),
            expected
        );
    }

    #[test]
    fn scalar_string_admits_only_the_escaped_literal() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        heap.io.native_encoding = crate::locale::NativeEncoding::Utf8;
        let id = interner.intern_string("é\n\t\r\"\\");
        let value = heap.alloc(RObject::String(vec![id]));
        let expected = r#""é\n\t\r\"\\""#;
        let before = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(before + expected.len() - 1);
        assert_eq!(
            try_deparse_with_control(&heap, &interner, value, 0),
            Err(EvalError::TypeError("memory limit exceeded"))
        );
        heap.limits.memory_cap_bytes = Some(before + expected.len());
        assert_eq!(
            try_deparse_with_control(&heap, &interner, value, 0).unwrap(),
            expected
        );
        assert_eq!(heap.payload_bytes(), before);
    }

    #[test]
    fn marked_literals_admit_the_exact_native_representation() {
        use crate::intern::EncMark;
        use crate::locale::NativeEncoding::{Ascii, Utf8};

        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        for (native, bytes, mark, expected) in [
            (Ascii, "é".as_bytes(), EncMark::Unknown, r#""\303\251""#),
            (Ascii, "é".as_bytes(), EncMark::Utf8, r#""<U+00E9>""#),
            (Ascii, "é".as_bytes(), EncMark::Latin1, r#""<c3><a9>""#),
            (Ascii, "é".as_bytes(), EncMark::Bytes, r#""\\xc3\\xa9""#),
            (Utf8, "é".as_bytes(), EncMark::Latin1, r#""Ã©""#),
            (Utf8, b"\xff\xe9", EncMark::Unknown, r#""\xff\xe9""#),
            (Utf8, b"\"\xe9", EncMark::Bytes, r#""\"\\xe9\0""#),
            (Utf8, "אבג".as_bytes(), EncMark::Utf8, r#""אבג""#),
        ] {
            heap.io.native_encoding = native;
            let id = interner.intern_bytes_marked(bytes, mark);
            let value = heap.alloc(RObject::String(vec![id]));
            let before = heap.payload_bytes();
            let render =
                |heap: &Heap| try_deparse_with_width_control(heap, &interner, value, true, 1, 0);
            heap.limits.memory_cap_bytes = Some(before + expected.len() - 1);
            assert_eq!(
                render(&heap),
                Err(EvalError::TypeError("memory limit exceeded"))
            );
            heap.limits.memory_cap_bytes = Some(before + expected.len());
            assert_eq!(render(&heap).unwrap(), expected);
            assert_eq!(heap.payload_bytes(), before);
            heap.limits.memory_cap_bytes = None;
        }
    }

    #[test]
    fn array_elements_keep_distinct_marks_on_identical_bytes() {
        use crate::intern::EncMark;
        let mut heap = Heap::new();
        heap.io.native_encoding = crate::locale::NativeEncoding::Ascii;
        let mut interner = SymbolInterner::new();
        let ids = [
            EncMark::Unknown,
            EncMark::Utf8,
            EncMark::Latin1,
            EncMark::Bytes,
        ]
        .map(|mark| interner.intern_string_marked("é", mark));
        let object = heap.alloc(RObject::String(ids.to_vec()));
        let dim = heap.alloc(RObject::Integer(vec![2, 2]));
        let tag = install_symbol(&mut heap, &mut interner, "dim");
        let node = heap.alloc(RObject::Pairlist {
            car: dim,
            cdr: ValueId::NIL,
            tag,
        });
        heap.get_mut(object).unwrap().attrib = node;
        assert_eq!(
            deparse_with_width(&heap, &interner, object, false, 500),
            r#"structure(c("\303\251", "<U+00E9>", "<c3><a9>", "\\xc3\\xa9"), dim = c(2L, 2L))"#
        );

        let repeated = heap.alloc(RObject::String(vec![ids[3]; 256]));
        let before = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(before + 256 * 11);
        assert_eq!(
            try_deparse_with_control(&heap, &interner, repeated, 0),
            Err(EvalError::TypeError("memory limit exceeded"))
        );
        assert_eq!(heap.payload_bytes(), before);
    }

    #[test]
    fn dense_element_tables_obey_the_owner_limit_but_compact_ranges_do_not_need_one() {
        let mut heap = Heap::new();
        let interner = SymbolInterner::new();
        let dense = heap.alloc(RObject::Integer(vec![1; 1024]));
        let range = heap.alloc(RObject::Integer((1..=1024).collect()));
        let before = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(before + 8192);
        let render = |id| try_deparse_with_width_control(&heap, &interner, id, true, 500, 0);
        assert_eq!(
            render(dense),
            Err(EvalError::TypeError("memory limit exceeded"))
        );
        assert_eq!(render(range).unwrap(), "1:1024");
        assert_eq!(heap.payload_bytes(), before);
    }

    #[test]
    fn layout_growth_obeys_the_owner_limit() {
        let mut heap = Heap::new();
        let flat = format!("{}x{}", "f(x, ".repeat(160), ")".repeat(160));
        let before = heap.payload_bytes();
        // Both flat and the initial output fit. Indentation does not.
        heap.limits.memory_cap_bytes = Some(before + 4096);
        assert_eq!(
            deparse_wrap_cutoff(&heap, flat.clone(), 1),
            Err(EvalError::TypeError("memory limit exceeded"))
        );
        heap.limits.memory_cap_bytes = None;
        assert!(deparse_wrap_cutoff(&heap, flat, 1).unwrap().len() > 4096);
        assert_eq!(heap.payload_bytes(), before);
    }

    #[test]
    fn deparse_shared_subtrees_stop_at_the_owner_limit() {
        let mut heap = Heap::new();
        let interner = SymbolInterner::new();
        let leaf = heap.alloc(RObject::Integer(vec![1]));
        let mut root = leaf;
        for _ in 0..20 {
            root = heap.alloc(RObject::List(vec![root, root]));
        }
        let before = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(before + 1024);
        assert_eq!(
            try_deparse_with_control(&heap, &interner, root, DEFAULT_DEPARSE_OPTS),
            Err(EvalError::TypeError("memory limit exceeded"))
        );
        assert_eq!(heap.payload_bytes(), before);
        assert_eq!(
            try_deparse_with_control(&heap, &interner, leaf, DEFAULT_DEPARSE_OPTS).unwrap(),
            "1L"
        );
    }

    #[test]
    fn reject_cycles_in_pairlists_call_arguments_and_attributes() {
        let mut heap = Heap::new();
        let interner = SymbolInterner::new();
        let value = heap.alloc(RObject::Integer(vec![1]));
        let cell = heap.alloc(RObject::Pairlist {
            car: value,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let call = heap.alloc(RObject::Language {
            car: value,
            cdr: cell,
            tag: ValueId::NIL,
        });
        let Some(RObject::Pairlist { cdr, .. }) = heap.object_mut(cell) else {
            panic!()
        };
        *cdr = cell;
        let attributed = heap.alloc(RObject::Integer(vec![2]));
        heap.get_mut(attributed).unwrap().attrib = cell;
        for root in [cell, call, attributed] {
            assert_eq!(
                try_deparse_with_control(&heap, &interner, root, DEFAULT_DEPARSE_OPTS),
                Err(EvalError::TypeError("cannot deparse a cyclic object"))
            );
            assert!(!deparse_is_sourceable(
                &heap,
                &interner,
                root,
                DEFAULT_DEPARSE_OPTS
            ));
        }
        assert_eq!(
            try_deparse_with_control(&heap, &interner, value, DEFAULT_DEPARSE_OPTS).unwrap(),
            "1L"
        );
    }

    #[test]
    fn deparse_cycle_is_local_to_the_live_path() {
        use crate::gc::{RootSet, collect};
        use crate::roots::{RootStack, RootTable};
        let mut heap = Heap::new();
        let interner = SymbolInterner::new();
        let one = heap.alloc(RObject::Integer(vec![1]));
        let child = heap.alloc(RObject::List(vec![one]));
        let root = heap.alloc(RObject::List(vec![child, child]));
        let render =
            |heap: &Heap| try_deparse_with_control(heap, &interner, root, DEFAULT_DEPARSE_OPTS);
        let expected = "list(list(1L), list(1L))";
        assert_eq!(render(&heap).unwrap(), expected);
        let Some(RObject::List(items)) = heap.object_mut(child) else {
            panic!()
        };
        items[0] = root;
        let stack = RootStack::new();
        let table = RootTable::new();
        collect(
            &mut heap,
            &RootSet {
                stack: &stack,
                table: &table,
                extra: &[root, one],
            },
        );
        assert!(matches!(
            render(&heap),
            Err(EvalError::TypeError("cannot deparse a cyclic object"))
        ));
        assert_eq!(deparse(&heap, &interner, root), "...");
        assert!(!deparse_is_sourceable(
            &heap,
            &interner,
            root,
            DEFAULT_DEPARSE_OPTS
        ));
        let Some(RObject::List(items)) = heap.object_mut(child) else {
            panic!()
        };
        items[0] = one;
        assert_eq!(render(&heap).unwrap(), expected);
        collect(
            &mut heap,
            &RootSet {
                stack: &stack,
                table: &table,
                extra: &[],
            },
        );
        assert!(heap.object(root).is_none());
        assert!(heap.object(child).is_none());
    }

    fn parse_one(source: &str, heap: &mut Heap, interner: &mut SymbolInterner) -> ValueId {
        crate::parser::parse_native_expressions(source, heap, interner)
            .expect("test source parses")
            .remove(0)
    }

    #[test]
    fn break_and_next_parse_as_zero_argument_keyword_forms() {
        for keyword in ["break", "next"] {
            let mut heap = Heap::new();
            let mut interner = SymbolInterner::new();
            let expr = parse_one(keyword, &mut heap, &mut interner);
            let Some(RObject::Language { cdr, .. }) = heap.object(expr) else {
                panic!("loop control parses as a language object");
            };
            assert_eq!(*cdr, ValueId::NIL);
            assert_eq!(crate::prim::vector_length(&heap, expr), Some(1));
            assert_eq!(deparse(&heap, &interner, expr), keyword);

            let empty_call = parse_one(&format!("{keyword}()"), &mut heap, &mut interner);
            assert_eq!(crate::prim::vector_length(&heap, empty_call), Some(1));
            assert_eq!(
                deparse(&heap, &interner, empty_call),
                format!("({keyword})()")
            );

            let null_call = parse_one(&format!("{keyword}(NULL)"), &mut heap, &mut interner);
            assert_eq!(crate::prim::vector_length(&heap, null_call), Some(2));
            assert_eq!(
                deparse(&heap, &interner, null_call),
                format!("({keyword})(NULL)")
            );
        }
    }

    #[test]
    fn subscript_and_grouped_heads_do_not_gain_parentheses() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        for source in [
            "value[[3L]](cond)",
            "x[1](y)",
            "x[[1L]][[2L]](y)",
            "(x + y)(a)",
            "(x)(a)",
            "(x[[1L]]())(y)",
        ] {
            let expr = parse_one(source, &mut heap, &mut interner);
            assert_eq!(deparse(&heap, &interner, expr), source);
        }
    }

    #[test]
    fn percent_operators_respect_arity_tags_and_precedence() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        for (input, expected) in [
            ("x %% y %/% z", "x%%y%/%z"),
            ("a %% (b * c)", "a%%(b * c)"),
            ("1i %*% x", "(0+1i) %*% x"),
            ("x + 1i", "x + (0+1i)"),
            ("1i + x", "0+1i + x"),
            ("1i < x", "0+1i < x"),
            ("x %*% y", "x %*% y"),
            ("x %custom% y", "x %custom% y"),
            ("`%in%`(x = a, b)", "`%in%`(x = a, b)"),
            ("`%/%`(x)", "`%/%`(x)"),
        ] {
            let expr = parse_one(input, &mut heap, &mut interner);
            assert_eq!(
                deparse_with_width(&heap, &interner, expr, false, 60),
                expected
            );
        }
    }

    #[test]
    fn width_cutoff_breaks_spaced_binary_operators() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let expr = parse_one(
            "aaaaaaaaaa + bbbbbbbbbb + cccccccccc + dddddddddd + eeeeeeeeee + ffffffffff",
            &mut heap,
            &mut interner,
        );
        assert_eq!(
            deparse_with_width(&heap, &interner, expr, false, 60),
            "aaaaaaaaaa + bbbbbbbbbb + cccccccccc + dddddddddd + eeeeeeeeee + \n    ffffffffff"
        );
    }

    #[test]
    fn binary_width_frames_do_not_indent_their_first_line() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let expr = parse_one(
            "function(x) { x <- aaaaaaaaaa + bbbbbbbbbb + cccccccccc + dddddddddd + eeeeeeeeee; x }",
            &mut heap,
            &mut interner,
        );
        assert_eq!(
            deparse_with_width(&heap, &interner, expr, false, 40),
            "function(x) {\n    x <- aaaaaaaaaa + bbbbbbbbbb + cccccccccc + \n        dddddddddd + eeeeeeeeee\n    x\n}"
        );
    }

    fn install_symbol(heap: &mut Heap, interner: &mut SymbolInterner, name: &str) -> ValueId {
        let sym = interner.intern_symbol(name);
        heap.alloc(RObject::Symbol {
            name: sym,
            value: ValueId::NIL,
            internal: ValueId::NIL,
        })
    }

    #[test]
    fn pairlist_keeps_tags_and_only_shows_attributes_when_requested() {
        let mut heap = Heap::new();
        let mut names = SymbolInterner::new();
        let tag = install_symbol(&mut heap, &mut names, "a");
        let car = heap.alloc(RObject::Real(vec![1.0]));
        let obj = heap.alloc(RObject::Pairlist {
            car,
            cdr: ValueId::NIL,
            tag,
        });
        let tag = install_symbol(&mut heap, &mut names, "m");
        let car = heap.alloc(RObject::Real(vec![3.0]));
        let attr = heap.alloc(RObject::Pairlist {
            car,
            cdr: ValueId::NIL,
            tag,
        });
        heap.get_mut(obj).unwrap().attrib = attr;
        for opts in [0, NICE_NAMES] {
            assert_eq!(
                deparse_with_control(&heap, &names, obj, opts),
                "pairlist(a = 1)"
            );
            assert_eq!(
                deparse_with_control(&heap, &names, obj, opts | SHOWATTRIBUTES),
                "structure(pairlist(a = 1), m = 3)"
            );
        }
        let tag = install_symbol(&mut heap, &mut names, "srcref");
        if let Some(RObject::Pairlist { tag: key, .. }) = heap.object_mut(attr) {
            *key = tag;
        }
        assert_eq!(
            deparse_with_control(&heap, &names, obj, SHOWATTRIBUTES),
            "structure(pairlist(a = 1))"
        );
        assert_eq!(deparse(&heap, &names, obj), "pairlist(a = 1)");
    }

    #[test]
    fn tagged_argument_equals_is_not_a_binary_width_break() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let lengths = heap.alloc(RObject::Integer(vec![2, 3, 1]));
        let values = heap.alloc(RObject::Real(vec![1.0, 2.0, 3.0]));
        let object = heap.alloc(RObject::List(vec![lengths, values]));
        let names_value = heap.alloc(RObject::String(vec![
            interner.intern_string("lengths"),
            interner.intern_string("values"),
        ]));
        let class_value = heap.alloc(RObject::String(vec![interner.intern_string("rle")]));
        let names_tag = install_symbol(&mut heap, &mut interner, "names");
        let class_tag = install_symbol(&mut heap, &mut interner, "class");
        let class_node = heap.alloc(RObject::Pairlist {
            car: class_value,
            cdr: ValueId::NIL,
            tag: class_tag,
        });
        let names_node = heap.alloc(RObject::Pairlist {
            car: names_value,
            cdr: class_node,
            tag: names_tag,
        });
        heap.get_mut(object).expect("list object").attrib = names_node;

        assert_eq!(
            deparse_with_width(&heap, &interner, object, false, 60),
            "structure(list(lengths = c(2L, 3L, 1L), values = c(1, 2, 3)), class = \"rle\")"
        );
    }

    #[test]
    fn dim_attribute_equals_is_not_a_binary_width_break() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let object = heap.alloc(RObject::Real(vec![
            0.0, 1.0, 0.0, 2.0, 1.0, 0.0, 2.0, 0.0, 0.0, 3.0, 0.0, 4.0, 3.0, 0.0, 4.0, 0.0,
        ]));
        let dim_value = heap.alloc(RObject::Integer(vec![4, 4]));
        let dim_tag = install_symbol(&mut heap, &mut interner, "dim");
        let dim_node = heap.alloc(RObject::Pairlist {
            car: dim_value,
            cdr: ValueId::NIL,
            tag: dim_tag,
        });
        heap.get_mut(object).expect("real object").attrib = dim_node;

        assert_eq!(
            deparse_with_width(&heap, &interner, object, false, 60),
            "structure(c(0, 1, 0, 2, 1, 0, 2, 0, 0, 3, 0, 4, 3, 0, 4, 0), dim = c(4L, \n4L))"
        );
    }

    #[test]
    fn assignment_operators_do_not_width_break() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let expr = parse_one(
            "aaaaaaaaaa <- bbbbbbbbbb <- cccccccccc <- dddddddddd <- eeeeeeeeee <- ffffffffff",
            &mut heap,
            &mut interner,
        );
        assert_eq!(
            deparse_with_width(&heap, &interner, expr, false, 60),
            "aaaaaaaaaa <- bbbbbbbbbb <- cccccccccc <- dddddddddd <- eeeeeeeeee <- ffffffffff"
        );
    }
}
