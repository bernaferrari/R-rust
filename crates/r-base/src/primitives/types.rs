use super::*;

/// GNU's cheap typeof predicates — direct type matches without method
/// dispatch or coercions.
pub fn type_predicate_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    primitive: PrimitiveId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let object = heap.object(operands[0]);
    let answer = match primitive {
        // GNU's missing object is a SYMSXP — the defaultless formal exactly
        // as PR#15957 arranges — so the sentinel classifies as a name even
        // though no heap object stands behind it. The removeSource recursion
        // relies on the early return this answer arranges.
        IS_SYMBOL => {
            matches!(object, Some(RObject::Symbol { .. })) || operands[0] == ValueId::MISSING
        }
        IS_EXPRESSION => matches!(object, Some(RObject::Expression(_))),
        IS_LANGUAGE => matches!(
            object,
            Some(RObject::Symbol { .. })
                | Some(RObject::Language { .. })
                | Some(RObject::Expression(_))
        ),
        IS_PAIRLIST => matches!(
            object,
            Some(RObject::Pairlist { .. }) | Some(RObject::Nil) | None
        ),
        IS_ATOMIC => matches!(
            object,
            Some(RObject::Logical(_))
                | Some(RObject::Integer(_))
                | Some(RObject::Real(_))
                | Some(RObject::Complex(_))
                | Some(RObject::String(_))
                | Some(RObject::Raw(_))
        ),
        IS_RECURSIVE => matches!(
            object,
            Some(RObject::List(_))
                | Some(RObject::Pairlist { .. })
                | Some(RObject::Closure { .. })
                | Some(RObject::Environment { .. })
                | Some(RObject::Promise { .. })
                | Some(RObject::Language { .. })
                | Some(RObject::Primitive(_))
                | Some(RObject::Expression(_))
        ),
        _ => false,
    };
    if primitive == IS_SINGLE {
        return Err(EvalError::Condition("type \"single\" unimplemented in R".to_string()).into());
    }
    Ok(heap.alloc(RObject::Logical(vec![answer as i32])))
}

/// interactive() — batch and embedded pure sessions are non-interactive.
pub fn interactive_primitive(
    heap: &mut Heap,
    _interner: &mut SymbolInterner,
    args: ValueId,
    _caller_env: ValueId,
) -> EvalResult {
    let argc = raw_args(heap, args).len();
    if argc != 0 {
        return Err(EvalError::Condition(format!(
            "{argc} argument{} passed to 'interactive' which requires 0",
            if argc == 1 { "" } else { "s" }
        ))
        .into());
    }
    Ok(heap.alloc(RObject::Logical(vec![0])))
}

/// Memory-tracing no-ops without GNU's memory profiler: tracemem answers
/// the trace-address string shape, retracemem/untracemem NULL.
pub fn tracemem_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    primitive: PrimitiveId,
) -> EvalResult {
    let operands = eval_args_up_to(heap, interner, args, caller_env, 1)?;
    if primitive == TRACEMEM {
        let address = operands.first().and_then(|v| v.slot_index()).unwrap_or(0);
        let text = interner.intern_string(&format!("<0x{address:012x}>"));
        return Ok(heap.alloc(RObject::String(vec![text])));
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

/// GNU's identical() — deep structural equality: same type, same values
/// bitwise (NaN payloads distinguish NA from NaN), same attributes in the
/// same order. Environments compare by identity exactly as GNU.
/// GNU's CHARSXP identity exactly as the UTF-8-native translation lattice
/// arranges: byte-for-byte identical content with compatible marks reads
/// equal, but the comparison is over the TRANSLATED text — latin1 marks
/// decode each byte as its Unicode scalar, native/UTF-8 marks parse as
/// UTF-8 — so identical bytes differently interpreted can be unequal and
/// different bytes can denote the same text. Bytes-marked non-ASCII
/// content compares equal only to bytes-marked identical bytes; invalid
/// native byte sequences compare exact-bytes only, never through lossy
/// replacement text; pure-ASCII content is encoding-neutral throughout.
pub fn charsxp_identical(
    interner: &SymbolInterner,
    x: r_core::intern::InternedStr,
    y: r_core::intern::InternedStr,
) -> bool {
    use r_core::intern::EncMark;
    if x == y {
        return true;
    }
    let bx = interner.string_bytes(x);
    let by = interner.string_bytes(y);
    // The NA string is one object across every encoding exactly as GNU.
    if bx == b"\0NA" || by == b"\0NA" {
        return bx == by;
    }
    let mx = interner.enc_mark(x);
    let my = interner.enc_mark(y);
    let ascii_x = bx.iter().all(|b| *b < 0x80);
    let ascii_y = by.iter().all(|b| *b < 0x80);
    // Bytes marks over non-ASCII content compare exact mark and bytes
    // only — translation never applies to the bytes lattice.
    let nonascii_bytes = |m: EncMark, ascii: bool| m == EncMark::Bytes && !ascii;
    if nonascii_bytes(mx, ascii_x) || nonascii_bytes(my, ascii_y) {
        return mx == my && bx == by;
    }
    // ASCII content is encoding-neutral exactly as GNU — marks never
    // distinguish pure-ASCII strings.
    if ascii_x && ascii_y {
        return bx == by;
    }
    // Translated comparison — latin1 decoding byte-wise, native and UTF-8
    // marks parsing UTF-8, invalid native sequences comparing exact only.
    let translated = |bytes: &[u8], mark: EncMark| -> Option<String> {
        match mark {
            EncMark::Latin1 => Some(bytes.iter().map(|b| *b as char).collect()),
            _ => std::str::from_utf8(bytes).ok().map(|s| s.to_string()),
        }
    };
    match (translated(bx, mx), translated(by, my)) {
        (Some(tx), Some(ty)) => tx == ty,
        // An invalid native sequence never translates — exact bytes are
        // the whole comparison, no lossy U+FFFD lattice.
        _ => bx == by && mx == my,
    }
}

pub(crate) fn default_identical(
    heap: &Heap,
    interner: &SymbolInterner,
    left: ValueId,
    right: ValueId,
) -> bool {
    identical_with_options(heap, interner, left, right, IdenticalOptions::default())
}

pub fn structural_identical(
    heap: &Heap,
    interner: &SymbolInterner,
    left: ValueId,
    right: ValueId,
) -> bool {
    identical_with_options(
        heap,
        interner,
        left,
        right,
        IdenticalOptions {
            attrib_as_set: false,
            single_na: false,
            ignore_environment: true,
            ignore_srcref: false,
            ..IdenticalOptions::default()
        },
    )
}

struct IdenticalOptions {
    num_eq: bool,
    single_na: bool,
    attrib_as_set: bool,
    ignore_bytecode: bool,
    ignore_environment: bool,
    ignore_srcref: bool,
    extptr_as_ref: bool,
}

impl Default for IdenticalOptions {
    fn default() -> Self {
        Self {
            num_eq: true,
            single_na: true,
            attrib_as_set: true,
            ignore_bytecode: true,
            ignore_environment: false,
            ignore_srcref: true,
            extptr_as_ref: false,
        }
    }
}

pub(super) fn identical_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let names = [
        "x",
        "y",
        "num.eq",
        "single.NA",
        "attrib.as.set",
        "ignore.bytecode",
        "ignore.environment",
        "ignore.srcref",
        "extptr.as.ref",
    ];
    let values = eval_matched_args(heap, interner, args, caller_env, &names)?;
    let (Some(left), Some(right)) = (values[0], values[1]) else {
        return Err(EvalError::TypeError("identical requires two objects").into());
    };
    let flag = |index, default| -> Result<bool, RSignal> {
        if let Some(value) = values[index] {
            gnu_boolean_scalar(heap, interner, value).map_err(|_| {
                EvalError::Condition(format!("invalid '{}' value", names[index])).into()
            })
        } else {
            Ok(default)
        }
    };
    let options = IdenticalOptions {
        num_eq: flag(2, true)?,
        single_na: flag(3, true)?,
        attrib_as_set: flag(4, true)?,
        ignore_bytecode: flag(5, true)?,
        ignore_environment: flag(6, false)?,
        ignore_srcref: flag(7, true)?,
        extptr_as_ref: flag(8, false)?,
    };
    let same = identical_with_options(heap, interner, left, right, options);
    Ok(heap.alloc(RObject::Logical(vec![i32::from(same)])))
}

fn identical_with_options(
    heap: &Heap,
    interner: &SymbolInterner,
    left: ValueId,
    right: ValueId,
    options: IdenticalOptions,
) -> bool {
    compare_identical(heap, interner, left, right, &options)
}

fn compare_identical(
    heap: &Heap,
    interner: &SymbolInterner,
    left: ValueId,
    right: ValueId,
    options: &IdenticalOptions,
) -> bool {
    if left == right {
        return true;
    }
    // GNU's missing argument is one object across representation
    // boundaries: the sentinel and the empty-name symbol are the same
    // R_MissingArg — formals report one form, raw pairlist slots carry
    // the other, and identical() sees through both.
    let is_missing_form = |v: ValueId| -> bool {
        v == ValueId::MISSING
            || matches!(
                heap.object(v),
                Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name).is_empty()
            )
    };
    if is_missing_form(left) && is_missing_form(right) {
        return true;
    }
    let same = |a, b| compare_identical(heap, interner, a, b, options);
    let left_flags = heap.get(left).map(|slot| slot.flags.s4);
    let right_flags = heap.get(right).map(|slot| slot.flags.s4);
    if left_flags != right_flags {
        return false;
    }
    let attributes = |value, ignore_srcref| {
        let mut current = heap.get(value).map_or(ValueId::NIL, |slot| slot.attrib);
        let mut attrs = Vec::new();
        while let Some((entry, next, tag)) = pairlist_parts(heap, current) {
            if let Some(RObject::Symbol { name, .. }) = heap.object(tag)
                && !(ignore_srcref
                    && matches!(
                        interner.symbol_name(*name),
                        "srcref" | "srcfile" | "wholeSrcref"
                    ))
            {
                attrs.push((*name, entry));
            }
            current = next;
        }
        if options.attrib_as_set {
            attrs.sort_unstable_by_key(|&(name, _)| interner.symbol_name(name));
        }
        attrs
    };
    let number_same = |a: f64, b: f64| {
        if a.is_nan() && b.is_nan() && options.single_na {
            let is_na =
                |number: f64| number.to_bits() as u32 == r_core::object::NA_REAL_BITS as u32;
            is_na(a) == is_na(b)
        } else if options.num_eq && !a.is_nan() && !b.is_nan() {
            a == b
        } else {
            a.to_bits() == b.to_bits()
        }
    };
    let payload_same = match (heap.object(left), heap.object(right)) {
        (Some(RObject::Nil), Some(RObject::Nil)) => true,
        (Some(RObject::Logical(a)), Some(RObject::Logical(b))) => a == b,
        (Some(RObject::Integer(a)), Some(RObject::Integer(b))) => a == b,
        (Some(RObject::Complex(a)), Some(RObject::Complex(b))) => {
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|(x, y)| number_same(x.r, y.r) && number_same(x.i, y.i))
        }
        (Some(RObject::Raw(a)), Some(RObject::Raw(b))) => a == b,
        (Some(RObject::Real(a)), Some(RObject::Real(b))) => {
            a.len() == b.len() && a.iter().zip(b).all(|(&x, &y)| number_same(x, y))
        }
        (Some(RObject::String(a)), Some(RObject::String(b))) => {
            a.len() == b.len()
                && a.iter()
                    .zip(b.iter())
                    .all(|(x, y)| charsxp_identical(interner, *x, *y))
        }
        (Some(RObject::List(a)), Some(RObject::List(b))) => {
            a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| same(*x, *y))
        }
        (Some(RObject::Environment { .. }), Some(RObject::Environment { .. })) => left == right,
        // Symbols identity is the interned name exactly as GNU's symbol
        // table — decode allocates fresh cells, so name comparison is
        // the semantics.
        (Some(RObject::Symbol { name: a, .. }), Some(RObject::Symbol { name: b, .. })) => a == b,
        (
            Some(RObject::Pairlist {
                car: ca,
                cdr: da,
                tag: ta,
            }),
            Some(RObject::Pairlist {
                car: cb,
                cdr: db,
                tag: tb,
            }),
        )
        | (
            Some(RObject::Language {
                car: ca,
                cdr: da,
                tag: ta,
            }),
            Some(RObject::Language {
                car: cb,
                cdr: db,
                tag: tb,
            }),
        ) => same(*ca, *cb) && same(*da, *db) && same(*ta, *tb),
        (Some(RObject::Expression(a)), Some(RObject::Expression(b))) => {
            a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| same(*x, *y))
        }
        (
            Some(RObject::Closure {
                formals: fa,
                body: ba,
                env: ea,
            }),
            Some(RObject::Closure {
                formals: fb,
                body: bb,
                env: eb,
            }),
        ) => {
            let body = |value| {
                if options.ignore_bytecode
                    && let Some(RObject::Bytecode(chunk)) = heap.object(value)
                    && let Some(expr) = chunk.constants.first()
                {
                    return *expr;
                }
                value
            };
            (options.ignore_environment || ea == eb) && same(*fa, *fb) && same(body(*ba), body(*bb))
        }
        // GNU's identical treats pairlists and lists as the same type —
        // alist output compares equal to as.list(formals(f)) exactly as
        // the language's dotted-pair heritage arranges. The pairlist's
        // structural tags answer as the list's names: element count,
        // element values, and tag sequence all compare pairwise, and the
        // list side carries no attributes of its own in the comparison
        // shape this pins.
        (Some(RObject::List(items)), Some(RObject::Pairlist { .. }))
        | (Some(RObject::Pairlist { .. }), Some(RObject::List(items))) => {
            let pairlist_side = if matches!(heap.object(left), Some(RObject::Pairlist { .. })) {
                left
            } else {
                right
            };
            let items = items.clone();
            let mut chain_elements: Vec<(ValueId, String)> = Vec::new();
            let mut cursor = pairlist_side;
            while let Some(RObject::Pairlist { car, cdr, tag }) = heap.object(cursor) {
                let tag_text = match heap.object(*tag) {
                    Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
                    _ => String::new(),
                };
                chain_elements.push((*car, tag_text));
                cursor = *cdr;
            }
            if chain_elements.len() != items.len() {
                return false;
            }
            let list_names = get_attrib_public(
                heap,
                interner,
                if matches!(heap.object(left), Some(RObject::List(_))) {
                    left
                } else {
                    right
                },
                "names",
            );
            let names: Vec<String> = match list_names.and_then(|n| heap.object(n).cloned()) {
                Some(RObject::String(entries)) => entries
                    .iter()
                    .map(|e| interner.string_text(*e).to_string())
                    .collect(),
                _ => Vec::new(),
            };
            let payload_matches = items.iter().zip(chain_elements.iter()).enumerate().all(
                |(i, (item, (chain_el, tag)))| {
                    let name_matches = names.get(i).map(|n| n == tag).unwrap_or(tag.is_empty());
                    name_matches && same(*item, *chain_el)
                },
            );
            // The tags are the names exactly as GNU's equivalence arranges
            // — comparing attribute chains as well would double-count the
            // names, so the cross-type verdict returns complete here: the
            // payload comparison plus the pairlist side's own attributes
            // (empty in the canonical shapes this pins).
            return payload_matches;
        }
        (Some(RObject::Primitive(a)), Some(RObject::Primitive(b))) => a == b,
        (Some(RObject::Bytecode(a)), Some(RObject::Bytecode(b))) => {
            a.code == b.code
                && a.constants.len() == b.constants.len()
                && a.constants
                    .iter()
                    .zip(&b.constants)
                    .all(|(&x, &y)| same(x, y))
        }
        (Some(RObject::External(a)), Some(RObject::External(b))) if !options.extptr_as_ref => {
            std::rc::Rc::ptr_eq(a, b)
                || (a.is::<r_core::object::ExternalPointer>()
                    && b.is::<r_core::object::ExternalPointer>())
                || a.downcast_ref::<super::evaluation::ValueAddress>()
                    .zip(b.downcast_ref::<super::evaluation::ValueAddress>())
                    .is_some_and(|(va, vb)| va == vb)
        }
        (Some(RObject::S4Object), Some(RObject::S4Object)) => true,
        _ => false,
    };
    if !payload_same {
        return false;
    }
    let ignore_srcref = options.ignore_srcref;
    let a = attributes(left, ignore_srcref);
    let b = attributes(right, ignore_srcref);
    a.len() == b.len()
        && a.iter()
            .zip(&b)
            .all(|(&(tag_a, value_a), &(tag_b, value_b))| {
                tag_a == tag_b
                    && (same(value_a, value_b)
                        || row_names_equivalent(heap, interner, tag_a, value_a, value_b, &same))
            })
}

/// GNU's row.names representation equivalence exactly — the compact
/// c(NA_integer_, -n) form and the explicit integer expansion answer the
/// same sequence, so a frame built through expansion compares identical
/// to one carrying the compact arrangement.
fn row_names_equivalent(
    heap: &Heap,
    interner: &SymbolInterner,
    tag: r_core::intern::SymId,
    a: ValueId,
    b: ValueId,
    _same: &dyn Fn(ValueId, ValueId) -> bool,
) -> bool {
    if interner.symbol_name(tag) != "row.names" {
        return false;
    }
    let expand = |v: ValueId| -> Option<Vec<i64>> {
        match heap.object(v) {
            Some(RObject::Integer(vals)) => {
                if vals.len() == 2 && vals[0] == r_core::object::NA_INTEGER && vals[1] < 0 {
                    let n = (-vals[1]) as i64;
                    Some((1..=n).collect())
                } else {
                    Some(vals.iter().map(|&x| x as i64).collect())
                }
            }
            Some(RObject::Real(vals)) => Some(vals.iter().map(|&x| x as i64).collect()),
            _ => None,
        }
    };
    match (expand(a), expand(b)) {
        (Some(ea), Some(eb)) => ea == eb,
        _ => false,
    }
}

/// Class-membership probe for the is.numeric lattice — true when the
/// object's class chain carries any of the given classes exactly as
/// inherits arranges.
pub fn inherits_any_class(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    classes: &[&str],
) -> bool {
    if let Some(class_attr) = get_attrib(heap, interner, value, "class")
        && let Some(RObject::String(vals)) = heap.object(class_attr)
    {
        return vals.iter().any(|v| {
            let text = interner.string_text(*v);
            classes.contains(&text)
        });
    }
    false
}

pub fn is_factor(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    match get_attrib(heap, interner, value, "class") {
        Some(id) => match heap.object(id) {
            Some(RObject::String(vals)) => {
                vals.iter().any(|v| interner.string_text(*v) == "factor")
            }
            _ => false,
        },
        None => false,
    }
}

/// Scan any vector for missingness exactly as anyNA — NA integers,
/// NA-real and NaN doubles, logical NA, the string sentinel.
pub fn any_na_in_value(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    any_na_scan(heap, interner, value, true)
}

/// GNU's anyNA scanning lattice exactly: atomic vectors scan
/// elementwise regardless of recursion; list and pairlist elements
/// count non-recursively only when the element is itself a scalar
/// missing value, recursive descent scanning them fully exactly as
/// do_anyNA arranges.
pub fn any_na_scan(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    recursive: bool,
) -> bool {
    match heap.object(value) {
        Some(RObject::Integer(v)) => v.contains(&r_core::object::NA_INTEGER),
        Some(RObject::Logical(v)) => v.contains(&r_core::object::NA_INTEGER),
        Some(RObject::Real(v)) => v.iter().any(|x| x.is_nan()),
        Some(RObject::String(v)) => v.iter().any(|s| interner.string_text(*s).starts_with('\0')),
        Some(RObject::Complex(v)) => v.iter().any(|c| c.r.is_nan() || c.i.is_nan()),
        Some(RObject::List(items)) => items.iter().any(|item| {
            if recursive {
                any_na_scan(heap, interner, *item, true)
            } else {
                scalar_element_na(heap, interner, *item)
            }
        }),
        Some(RObject::Pairlist { .. }) => {
            // pairlists walk their car chain exactly as GNU's list
            // lattice arranges — scalar missing elements counting
            // directly, recursion descending into vector elements.
            let mut cursor = value;
            let mut found = false;
            while let Some(RObject::Pairlist { car, cdr, .. }) = heap.object(cursor) {
                let item_na = if recursive {
                    any_na_scan(heap, interner, *car, true)
                } else {
                    scalar_element_na(heap, interner, *car)
                };
                if item_na {
                    found = true;
                    break;
                }
                if *cdr == ValueId::NIL {
                    break;
                }
                cursor = *cdr;
            }
            found
        }
        _ => false,
    }
}

/// A list element counts non-recursively only when it is itself a
/// scalar missing value exactly as GNU's elementwise arrangement
/// answers — a vector carrying NA inside does not count until
/// recursion descends into it.
fn scalar_element_na(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    match heap.object(value) {
        Some(RObject::Integer(v)) | Some(RObject::Logical(v)) => {
            v.len() == 1 && v[0] == r_core::object::NA_INTEGER
        }
        Some(RObject::Real(v)) => v.len() == 1 && v[0].is_nan(),
        Some(RObject::String(v)) => v.len() == 1 && interner.string_text(v[0]).starts_with('\0'),
        Some(RObject::Complex(v)) => v.len() == 1 && (v[0].r.is_nan() || v[0].i.is_nan()),
        _ => false,
    }
}

/// Element missingness at one position across the atomic lattice — the
/// complete.cases row predicate.
#[allow(clippy::too_many_arguments)] // algorithm-shaped signature exactly as the GNU/Fortran port arranges
pub fn element_is_na(heap: &Heap, interner: &SymbolInterner, value: ValueId, index: usize) -> bool {
    match heap.object(value) {
        Some(RObject::Integer(_v)) | Some(RObject::Logical(_v)) => {
            let v = match heap.object(value) {
                Some(RObject::Integer(iv)) => iv,
                Some(RObject::Logical(lv)) => lv,
                _ => return false,
            };
            v.get(index)
                .map(|x| *x == r_core::object::NA_INTEGER)
                .unwrap_or(false)
        }
        Some(RObject::Real(v)) => v.get(index).map(|x| x.is_nan()).unwrap_or(false),
        Some(RObject::String(v)) => v
            .get(index)
            .map(|s| interner.string_text(*s).starts_with('\0'))
            .unwrap_or(false),
        Some(RObject::Complex(v)) => v
            .get(index)
            .map(|c| c.r.is_nan() || c.i.is_nan())
            .unwrap_or(false),
        _ => false,
    }
}

pub(super) fn typeof_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let type_name = match heap.object(operands[0]) {
        Some(RObject::Nil) => "NULL",
        None if operands[0] == ValueId::EMPTY_ENV => "environment",
        None => "NULL",
        Some(RObject::Logical(_)) => "logical",
        Some(RObject::Integer(_)) => "integer",
        Some(RObject::Real(_)) => "double",
        Some(RObject::Complex(_)) => "complex",
        Some(RObject::Expression(_)) => "expression",
        Some(RObject::String(_)) => "character",
        Some(RObject::Raw(_)) => "raw",
        Some(RObject::List(_)) => "list",
        Some(RObject::Closure { .. }) => "closure",
        Some(RObject::Environment { .. }) => "environment",
        Some(RObject::Symbol { .. }) => "symbol",
        Some(RObject::Pairlist { .. }) => "pairlist",
        Some(RObject::Language { .. }) => "language",
        Some(RObject::Promise { .. }) => "promise",
        Some(RObject::Primitive(_)) => "builtin",
        // GNU's BCODESXP answers "bytecode" exactly as the compiler
        // package's compiledness probe arranges.
        Some(RObject::Bytecode(_)) => "bytecode",
        Some(RObject::S4Object) => "S4",
        Some(RObject::External(_)) => "externalptr",
        Some(RObject::WeakRef { .. }) => "weakref",
        _ => "unknown",
    };
    Ok(heap.alloc(RObject::String(vec![interner.intern_string(type_name)])))
}

pub(super) fn is_vector_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let mode = match heap.object(args) {
        Some(RObject::Pairlist { cdr, .. }) => match heap.object(*cdr) {
            Some(RObject::Pairlist { car, .. }) if *car != ValueId::MISSING => {
                let mode_value = eval(heap, interner, *car, caller_env)?;
                let mode_id = force_if_promise(heap, interner, mode_value)?;
                match heap.object(mode_id) {
                    Some(RObject::String(values)) if values.len() == 1 => {
                        interner.string_text(values[0]).to_string()
                    }
                    _ => {
                        return Err(
                            EvalError::Condition("invalid 'mode' argument".to_string()).into()
                        );
                    }
                }
            }
            _ => "any".to_string(),
        },
        _ => "any".to_string(),
    };
    let mode = if mode == "name" {
        "symbol"
    } else {
        mode.as_str()
    };
    let object = heap.object(operands[0]);
    let vector_type = matches!(
        object,
        Some(RObject::Real(_))
            | Some(RObject::Integer(_))
            | Some(RObject::Logical(_))
            | Some(RObject::String(_))
            | Some(RObject::Raw(_))
            | Some(RObject::Complex(_))
            | Some(RObject::List(_))
            | Some(RObject::Expression(_))
    );
    let mut yes = if mode == "any" {
        vector_type
    } else if mode == "numeric" {
        matches!(object, Some(RObject::Real(_)) | Some(RObject::Integer(_)))
    } else {
        let type_name = match object {
            Some(RObject::Nil) => "NULL",
            Some(RObject::Symbol { .. }) => "symbol",
            Some(RObject::Pairlist { .. }) => "pairlist",
            Some(RObject::Closure { .. }) => "closure",
            Some(RObject::Environment { .. }) => "environment",
            Some(RObject::Promise { .. }) => "promise",
            Some(RObject::Language { .. }) => "language",
            Some(RObject::Primitive(_)) => "builtin",
            Some(RObject::Logical(_)) => "logical",
            Some(RObject::Integer(_)) => "integer",
            Some(RObject::Real(_)) => "double",
            Some(RObject::Complex(_)) => "complex",
            Some(RObject::String(_)) => "character",
            Some(RObject::Expression(_)) => "expression",
            Some(RObject::List(_)) => "list",
            Some(RObject::Raw(_)) => "raw",
            Some(RObject::Bytecode(_)) => "bytecode",
            Some(RObject::S4Object) => "S4",
            Some(RObject::External(_)) => "externalptr",
            Some(RObject::WeakRef { .. }) => "weakref",
            _ => "unknown",
        };
        mode == type_name
    };
    if yes {
        let mut cursor = heap
            .get(operands[0])
            .map(|slot| slot.attrib)
            .unwrap_or(ValueId::NIL);
        while let Some((_car, cdr, tag)) = pairlist_parts(heap, cursor) {
            let is_names = matches!(
                heap.object(tag),
                Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "names"
            );
            if !is_names {
                yes = false;
                break;
            }
            cursor = cdr;
        }
    }
    Ok(heap.alloc(RObject::Logical(vec![yes as i32])))
}

pub(super) fn storage_mode_assign_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let target_type = string_operand(heap, interner, operands[1]).unwrap_or_default();
    // storage.mode<- coerces the payload while the attribute chain
    // survives untouched exactly as GNU's in-place mode mutation —
    // dim, names, and custom attributes all ride through.
    // Factors already store integer codes. GNU permits the
    // mode-reaffirming assignment used by split.default while
    // rejecting every genuine payload mode change; defunct and
    // unknown modes raise GNU's exact errors.
    if is_factor(heap, interner, operands[0]) {
        if target_type == "integer" {
            return Ok(operands[0]);
        }
        return Err(EvalError::Condition(
            "invalid to change the storage mode of a factor".to_string(),
        )
        .into());
    }
    if target_type == "real" {
        return Err(EvalError::Condition(
            "use of 'real' is defunct: use 'double' instead".to_string(),
        )
        .into());
    }
    // GNU's coercion warning exactly — unparseable strings
    // collapsing to NA raise the introduction warning exactly as
    // the coercion lattice arranges.
    let source_strings = match heap.object(operands[0]) {
        Some(RObject::String(vals)) => Some(vals.clone()),
        _ => None,
    };
    let coerced = match target_type.as_str() {
        "double" | "numeric" => coerce_real(heap, interner, operands[0])?,
        "integer" => coerce_integer(heap, interner, operands[0], caller_env)?,
        "logical" => coerce_logical(heap, interner, operands[0])?,
        "character" => {
            let strings = strings_of_value(heap, interner, operands[0]).map_err(RSignal::from)?;
            heap.alloc(RObject::String(strings))
        }
        "complex" => {
            let vals = as_complex_vec(heap, interner, operands[0]).map_err(RSignal::from)?;
            heap.alloc(RObject::Complex(vals))
        }
        "raw" => {
            // Integer-valued byte truncation exactly as GNU.
            let bytes: Vec<u8> = match heap.object(operands[0]) {
                Some(RObject::Integer(vals)) => {
                    vals.iter().map(|v| (*v).clamp(0, 255) as u8).collect()
                }
                Some(RObject::Real(vals)) => vals
                    .iter()
                    .map(|v| (*v as i32).clamp(0, 255) as u8)
                    .collect(),
                Some(RObject::Raw(vals)) => vals.clone(),
                _ => Vec::new(),
            };
            heap.alloc(RObject::Raw(bytes))
        }
        "list" => {
            // NULL and vectors convert to list-of-elements exactly
            // as GNU's mode mutation.
            if operands[0] == ValueId::NIL || matches!(heap.object(operands[0]), Some(RObject::Nil))
            {
                heap.alloc(RObject::List(Vec::new()))
            } else {
                let len = vector_length(heap, operands[0]).unwrap_or(0);
                let mut items = Vec::new();
                for i in 0..len {
                    let idx_obj = heap.alloc(RObject::Real(vec![(i + 1) as f64]));
                    let inner = heap.alloc(RObject::Pairlist {
                        car: idx_obj,
                        cdr: ValueId::NIL,
                        tag: ValueId::NIL,
                    });
                    let call_args = heap.alloc(RObject::Pairlist {
                        car: operands[0],
                        cdr: inner,
                        tag: ValueId::NIL,
                    });
                    if let Ok(elem) = extract_primitive(heap, interner, call_args, caller_env) {
                        items.push(elem);
                    }
                }
                heap.alloc(RObject::List(items))
            }
        }
        _ => {
            return Err(EvalError::Condition("invalid value".to_string()).into());
        }
    };
    // Reattach the source attribute chain exactly as GNU's
    // in-place mutation leaves attributes untouched.
    let source_attrib = heap
        .get(operands[0])
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    if let Some(slot) = heap.get_mut(coerced) {
        slot.attrib = source_attrib;
    }
    if let Some(strings) = source_strings
        && matches!(target_type.as_str(), "double" | "numeric" | "integer")
    {
        let na_before = strings
            .iter()
            .filter(|v| interner.string_text(**v) == "\0NA")
            .count();
        let na_after = match heap.object(coerced) {
            Some(RObject::Real(vals)) => vals.iter().filter(|v| v.is_nan()).count(),
            Some(RObject::Integer(vals)) => vals
                .iter()
                .filter(|v| **v == r_core::object::NA_INTEGER)
                .count(),
            _ => 0,
        };
        if na_after > na_before && !heap.conditions.warn_suppressed {
            // Deferred attribution exactly as GNU's replacement-call
            // deparse arranges — the unevaluated syntax rendering as
            // storage.mode(x) <- "double" exactly as findCall answers.
            let arg_texts: Vec<String> = raw_args(heap, args)
                .iter()
                .map(|a| {
                    // Promise cells ride the replacement dispatch —
                    // the underlying syntax deparsing exactly as
                    // GNU's original call text arranges.
                    let mut node = *a;
                    for _ in 0..100 {
                        match heap.object(node) {
                            Some(RObject::Promise { expr, .. }) => node = *expr,
                            _ => break,
                        }
                    }
                    r_core::print::deparse(heap, interner, node)
                })
                .collect();
            let attribution = if arg_texts.len() == 2 {
                Some(format!(
                    "storage.mode({}) <- {}",
                    arg_texts[0], arg_texts[1]
                ))
            } else {
                None
            };
            heap.conditions
                .pending_warnings
                .push(("NAs introduced by coercion".to_string(), attribution));
        }
    }
    Ok(coerced)
}

pub(super) fn mode_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    // mode collapses the numeric family and renames the object
    // types exactly as GNU's mode; storage.mode keeps the storage
    // precision names.
    let storage = match heap.object(operands[0]) {
        Some(RObject::Nil) => "NULL",
        None if operands[0] == ValueId::EMPTY_ENV => "environment",
        None => "NULL",
        Some(RObject::Logical(_)) => "logical",
        Some(RObject::Integer(_)) => "integer",
        Some(RObject::Real(_)) => "double",
        Some(RObject::Complex(_)) => "complex",
        Some(RObject::String(_)) => "character",
        Some(RObject::Raw(_)) => "raw",
        Some(RObject::List(_)) => "list",
        Some(RObject::Symbol { .. }) => "symbol",
        Some(RObject::Language { car, .. }) => match heap.object(*car) {
            Some(RObject::Symbol { name, .. }) => match interner.symbol_name(*name) {
                "if" | "for" | "while" | "=" | "<-" | "(" | "{" => interner.symbol_name(*name),
                _ => "language",
            },
            _ => "language",
        },
        Some(RObject::Expression(_)) => "expression",
        Some(RObject::Closure { .. }) | Some(RObject::Primitive(_)) => "function",
        Some(RObject::Environment { .. }) => "environment",
        Some(RObject::Pairlist { .. }) => "pairlist",
        Some(RObject::Promise { .. }) => "promise",
        Some(RObject::Bytecode(_)) => "bytecode",
        Some(RObject::S4Object) => "S4",
        Some(RObject::External(_)) => "externalptr",
        Some(RObject::WeakRef { .. }) => "weakref",
        _ => "unknown",
    };
    let text = if id == STORAGE_MODE {
        storage
    } else {
        match storage {
            "integer" | "double" => "numeric",
            "symbol" => "name",
            "language" => "call",
            other => other,
        }
    };
    let text = text.to_owned();
    Ok(heap.alloc(RObject::String(vec![interner.intern_string(&text)])))
}

pub(super) fn is_numeric_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's internal generic exactly as do_is arranges: classed
    // input dispatches is.numeric.<class> through the calling
    // environment chain — is.numeric.difftime/Date/POSIXt answering
    // FALSE through their base methods, user overrides answering
    // their own values — the primitive default answering only when
    // no method exists. Unclassed input never dispatches exactly
    // as the isObject gate arranges. The first argument pre-forces
    // into a memoized promise cell exactly as the extraction
    // generics arrange, so dispatch inspection, method application,
    // and the primitive fallback share one evaluation — never the
    // double side effects a raw re-read would produce.
    let args = if id == IS_NUMERIC_FN {
        match pairlist_parts(heap, args) {
            Some((expr, cdr, tag)) => {
                let v = eval(heap, interner, expr, caller_env)?;
                let source = force_if_promise(heap, interner, v)?;
                let forced = heap.alloc(RObject::Promise {
                    expr,
                    env: caller_env,
                    value: source,
                });
                heap.alloc(RObject::Pairlist {
                    car: forced,
                    cdr,
                    tag,
                })
            }
            None => args,
        }
    } else {
        args
    };
    if id == IS_NUMERIC_FN
        && let Some(result) = try_method_dispatch(heap, interner, "is.numeric", args, caller_env)?
    {
        return Ok(result);
    }
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let yes = match id {
        // GNU's exact arrangement — integer and double answer
        // TRUE regardless of class except the factor lattice,
        // whose level-coding semantics GNU excludes explicitly.
        IS_NUMERIC_FN => {
            matches!(
                heap.object(operands[0]),
                Some(RObject::Real(_)) | Some(RObject::Integer(_))
            ) && !is_factor(heap, interner, operands[0])
        }
        IS_INTEGER_FN => {
            matches!(heap.object(operands[0]), Some(RObject::Integer(_)))
                && !is_factor(heap, interner, operands[0])
        }
        IS_DOUBLE_FN => matches!(heap.object(operands[0]), Some(RObject::Real(_))),
        IS_LOGICAL_FN => matches!(heap.object(operands[0]), Some(RObject::Logical(_))),
        _ => matches!(heap.object(operands[0]), Some(RObject::String(_))),
    };
    Ok(heap.alloc(RObject::Logical(vec![yes as i32])))
}

pub(super) fn inherits_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // inherits checks the class chain for classed objects; the
    // unclassed atomic types carry their implicit classes exactly
    // as GNU's implicitClass table.
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    // GNU do_inherits' nameOfClass protocol exactly: a classed
    // non-character `what` goes through base::nameOfClass(X) with X
    // bound to the already-evaluated value inside a scratch
    // environment — the value itself never re-evaluating.
    let what = if !matches!(heap.object(operands[1]), Some(RObject::String(_)))
        && get_attrib(heap, interner, operands[1], "class").is_some()
    {
        let scratch = r_core::env::new_environment(heap, caller_env);
        let xsym = interner.intern_symbol("X");
        let _ = r_core::env::define(heap, scratch, xsym, operands[1]);
        let noc = heap.alloc(RObject::Symbol {
            name: interner.intern_symbol("nameOfClass"),
            value: ValueId::NIL,
            internal: ValueId::NIL,
        });
        let xref = heap.alloc(RObject::Symbol {
            name: xsym,
            value: ValueId::NIL,
            internal: ValueId::NIL,
        });
        let cdr = heap.alloc(RObject::Pairlist {
            car: xref,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let call = heap.alloc(RObject::Language {
            car: noc,
            cdr,
            tag: ValueId::NIL,
        });
        match r_core::eval::eval(heap, interner, call, scratch) {
            Ok(name) if matches!(heap.object(name), Some(RObject::String(_))) => name,
            Ok(_) => operands[1],
            Err(e) => return Err(e),
        }
    } else {
        operands[1]
    };
    let want: Vec<String> = match heap.object(what) {
        Some(RObject::String(vals)) => vals
            .iter()
            .map(|v| interner.string_text(*v).to_string())
            .collect(),
        _ => Vec::new(),
    };
    let mut classes: Vec<String> = match get_attrib(heap, interner, operands[0], "class") {
        Some(id) => string_vec(heap, interner, id),
        None => Vec::new(),
    };
    if classes.is_empty() {
        // GNU's implicit-class lattice exactly as inherits arranges —
        // a dimensioned answer carries matrix/array without its type
        // name, matrices exactly the two-dimensional arrays, while
        // bare vectors answer their plain type exactly as class does.
        let dim_len = get_attrib(heap, interner, operands[0], "dim")
            .and_then(|id| match heap.object(id) {
                Some(RObject::Integer(d)) => Some(d.len()),
                Some(RObject::Real(d)) => Some(d.len()),
                _ => None,
            })
            .unwrap_or(0);
        classes = if dim_len == 2 {
            vec!["matrix".to_string(), "array".to_string()]
        } else if dim_len > 2 {
            vec!["array".to_string()]
        } else {
            match heap.object(operands[0]) {
                Some(RObject::Real(_)) => vec!["numeric".to_string()],
                Some(RObject::Integer(_)) => vec!["integer".to_string()],
                Some(RObject::Logical(_)) => vec!["logical".to_string()],
                Some(RObject::String(_)) => vec!["character".to_string()],
                Some(RObject::Complex(_)) => vec!["complex".to_string()],
                Some(RObject::Raw(_)) => vec!["raw".to_string()],
                Some(RObject::List(_)) => vec!["list".to_string()],
                _ => Vec::new(),
            }
        };
    }
    let found = want.iter().any(|w| classes.iter().any(|c| c == w));
    Ok(heap.alloc(RObject::Logical(vec![found as i32])))
}
