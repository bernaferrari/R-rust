use super::*;

/// Metadata queries force the expression without requesting a dense vector.
pub(super) fn metadata_operand(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let (expr, _, _) =
        pairlist_parts(heap, args).ok_or(EvalError::UnsupportedForm("wrong argument count"))?;
    if expr == ValueId::MISSING {
        return Err(EvalError::Condition("argument 1 is empty".into()).into());
    }
    // Evaluation already forces a formal argument. An extracted call element
    // can itself be a promise, whose type must remain observable.
    eval(heap, interner, expr, caller_env)
}

/// GNU's cheap typeof predicates — direct type matches without method
/// dispatch or coercions.
pub fn type_predicate_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    primitive: PrimitiveId,
) -> EvalResult {
    let operands = [metadata_operand(heap, interner, args, caller_env)?];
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
        IS_LANGUAGE => {
            matches!(
                object,
                Some(RObject::Symbol { .. })
                    | Some(RObject::Language { .. })
                    | Some(RObject::Expression(_))
            ) || operands[0] == ValueId::MISSING
        }
        IS_PAIRLIST => {
            !heap.is_dots(operands[0])
                && operands[0] != ValueId::MISSING
                && matches!(
                    object,
                    Some(RObject::Pairlist { .. }) | Some(RObject::Nil) | None
                )
        }
        IS_ATOMIC => matches!(
            object,
            Some(RObject::Altrep(_))
                | Some(RObject::Logical(_))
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
    Ok(heap.alloc(RObject::Logical(vec![i32::from(heap.io.interactive)])))
}

/// Diagnostics evaluate every argument in order, but only need the
/// first value. Do not expand compact vectors just to inspect metadata.
pub(super) fn diagnostic_arguments(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    mut args: ValueId,
    caller_env: ValueId,
) -> Result<(usize, Option<ValueId>), RSignal> {
    let roots = heap.eval.eval_roots.frame();
    let mut first = None;
    let mut count = 0;
    let limit = heap.live_count();
    while let Some((expr, tail, _)) = pairlist_parts(heap, args) {
        if count == limit {
            return Err(EvalError::TypeError("cyclic argument list").into());
        }
        count += 1;
        if expr == ValueId::MISSING {
            return Err(EvalError::Condition(format!("argument {count} is empty")).into());
        }
        let value = evaluation::force_arg(heap, interner, expr, caller_env)?;
        if count == 1 {
            first = Some(roots.protect(value));
        }
        args = tail;
    }
    Ok((count, first))
}

/// GNU asRbool checks length only for atomic vectors, before coercion.
pub(super) fn timing_flag(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> Result<bool, RSignal> {
    let invalid = || EvalError::TypeError("NA in coercion to boolean");
    let Some(body) = heap.object(value) else {
        return Err(invalid().into());
    };
    if matches!(body, RObject::List(_) | RObject::Expression(_)) {
        return Err(invalid().into());
    }
    match r_core::altrep::vector_len(body) {
        None | Some(0) => Err(invalid().into()),
        Some(1) => {
            let value = materialize_operand(heap, value)?;
            let logical = coercion::coerce_logical(heap, interner, value)?;
            logical_or_na(heap, logical).ok_or_else(|| invalid().into())
        }
        Some(len) => Err(EvalError::Condition(format!(
            "'length = {len}' in coercion to 'logical(1)'"
        ))
        .into()),
    }
}

/// Match GNU's build without R_MEMORY_PROFILING. Arena handles carry
/// neither machine addresses nor copy provenance.
pub fn tracemem_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    primitive: PrimitiveId,
) -> EvalResult {
    let (count, _) = diagnostic_arguments(heap, interner, args, caller_env)?;
    if primitive == RETRACEMEM {
        heap.eval.visible = false;
        return Ok(ValueId::NIL);
    }
    if count != 1 {
        let name = if primitive == TRACEMEM {
            "tracemem"
        } else {
            "untracemem"
        };
        return Err(EvalError::Condition(format!(
            "{count} arguments passed to '{name}' which requires 1"
        ))
        .into());
    }
    check_primitive_arg_names(heap, interner, primitive, args)?;
    Err(EvalError::TypeError("R was not compiled with support for memory profiling").into())
}

/// GNU's identical() — deep structural equality: same type, same values
/// bitwise (NaN payloads distinguish NA from NaN), same attributes in the
/// same order. Environments compare by identity exactly as GNU.
/// GNU's CHARSXP identity exactly as the UTF-8-native translation rules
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
    // only — translation never applies to the bytes encoding.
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
        // the whole comparison, no lossy U+FFFD fallback.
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
    compare_identical(heap, interner, left, right, &options, false)
}

fn compare_identical(
    heap: &Heap,
    interner: &SymbolInterner,
    left: ValueId,
    right: ValueId,
    options: &IdenticalOptions,
    strip_body_source: bool,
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
    let same = |a, b| compare_identical(heap, interner, a, b, options, false);
    let left_flags = heap.get(left).map(|slot| slot.flags.s4());
    let right_flags = heap.get(right).map(|slot| slot.flags.s4());
    if left_flags != right_flags || heap.is_dots(left) != heap.is_dots(right) {
        return false;
    }
    let attributes = |value, ignore_srcref| {
        let mut current = heap.get(value).map_or(ValueId::NIL, |slot| slot.attrib);
        let mut attrs = Vec::new();
        while let Some((entry, next, tag)) = pairlist_parts(heap, current) {
            if let Some(RObject::Symbol { name, .. }) = heap.object(tag)
                && !(ignore_srcref && interner.symbol_name(*name) == "srcref")
                && !(strip_body_source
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
        // Captured dots can expose promise cells to identical(). Compare
        // expressions without evaluating arguments or comparing caches.
        (Some(RObject::Promise { expr: a, .. }), Some(RObject::Promise { expr: b, .. })) => {
            same(*a, *b)
        }
        (Some(RObject::Nil), Some(RObject::Nil)) => true,
        (Some(RObject::Logical(a)), Some(RObject::Logical(b))) => a == b,
        (Some(RObject::Integer(a)), Some(RObject::Integer(b))) => a == b,
        (Some(RObject::Altrep(a)), Some(RObject::Integer(b)))
        | (Some(RObject::Integer(b)), Some(RObject::Altrep(a))) => {
            a.logical_type() == r_core::object::AltrepLogicalType::Integer
                && a.len() == b.len()
                && b.iter().enumerate().all(|(i, &v)| a.elt_int(i) == Some(v))
        }
        (Some(RObject::Altrep(a)), Some(RObject::Real(b)))
        | (Some(RObject::Real(b)), Some(RObject::Altrep(a))) => {
            a.logical_type() == r_core::object::AltrepLogicalType::Real
                && a.len() == b.len()
                && b.iter()
                    .enumerate()
                    .all(|(i, &v)| a.elt_real(i).is_some_and(|x| number_same(x, v)))
        }
        (Some(RObject::Altrep(a)), Some(RObject::Altrep(b))) => {
            std::rc::Rc::ptr_eq(a, b)
                || matches!((a.compact_real_sequence(),b.compact_real_sequence()),(Some(left),Some(right)) if left==right)
                || matches!((a.compact_integer_sequence(), b.compact_integer_sequence()), (Some(left), Some(right)) if left == right)
        }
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
            // GNU R_body_no_src removes only the outer body attributes.
            // Nested expressions and direct body() comparisons retain them.
            let ignore_body_source = options.ignore_bytecode && options.ignore_srcref;
            (options.ignore_environment || ea == eb)
                && same(*fa, *fb)
                && compare_identical(
                    heap,
                    interner,
                    body(*ba),
                    body(*bb),
                    options,
                    ignore_body_source,
                )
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
    let ignore_srcref =
        options.ignore_srcref && matches!(heap.object(left), Some(RObject::Closure { .. }));
    let a = attributes(left, ignore_srcref);
    let b = attributes(right, ignore_srcref);
    a.len() == b.len()
        && a.iter()
            .zip(&b)
            .all(|(&(tag_a, value_a), &(tag_b, value_b))| {
                tag_a == tag_b
                    && (same(value_a, value_b)
                        || row_names_equivalent(heap, interner, tag_a, value_a, value_b))
            })
}

/// GNU compares row.names as their public sequence. Both signs of
/// c(NA_integer_, n) encode 1:abs(n). Never allocate that sequence:
/// a zero-column data frame can represent billions of rows in two words.
fn row_names_equivalent(
    heap: &Heap,
    interner: &SymbolInterner,
    tag: r_core::intern::SymId,
    a: ValueId,
    b: ValueId,
) -> bool {
    if interner.symbol_name(tag) != "row.names" {
        return false;
    }
    let sequence_len = |value| {
        let Some(RObject::Integer(rows)) = heap.object(value) else {
            return None;
        };
        match rows.as_slice() {
            [r_core::object::NA_INTEGER, n] => n.checked_abs().map(|n| n as usize),
            _ if rows.iter().copied().eq(1..=rows.len() as i32) => Some(rows.len()),
            _ => None,
        }
    };
    sequence_len(a).is_some_and(|len| sequence_len(b) == Some(len))
}

/// Class-membership probe for the is.numeric check — true when the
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

/// GNU's anyNA scanning rules exactly: atomic vectors scan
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
            // path arranges — scalar missing elements counting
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

/// Element missingness at one position across the atomic types — the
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
    let operands = [metadata_operand(heap, interner, args, caller_env)?];
    let type_name = type_name(heap, operands[0]);
    Ok(heap.alloc(RObject::String(vec![interner.intern_string(type_name)])))
}

pub(super) use r_core::prim::type_name;

pub(super) fn is_vector_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = [metadata_operand(heap, interner, args, caller_env)?];
    let roots = heap.eval.eval_roots.frame();
    roots.protect(operands[0]);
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
    let kind = type_name(heap, operands[0]);
    let mut yes = match mode {
        "any" => matches!(
            object,
            Some(
                RObject::Altrep(_)
                    | RObject::Real(_)
                    | RObject::Integer(_)
                    | RObject::Logical(_)
                    | RObject::String(_)
                    | RObject::Raw(_)
                    | RObject::Complex(_)
                    | RObject::List(_)
                    | RObject::Expression(_)
            )
        ),
        "numeric" => matches!(kind, "integer" | "double"),
        _ => mode == kind,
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
    let roots = heap.eval.eval_roots.frame();
    let operands = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 2, &roots)?;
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
    let coerced = match target_type.as_str() {
        "double" | "numeric" => {
            coercion::coerce_double(heap, interner, operands[0], Some(caller_env))?
        }
        "integer" => coerce_integer(heap, interner, operands[0], caller_env)?,
        "logical" => coerce_logical(heap, interner, operands[0])?,
        "character" => {
            let strings = strings_of_value(heap, interner, operands[0]).map_err(RSignal::from)?;
            heap.alloc(RObject::String(strings))
        }
        "complex" => coercion::coerce_complex(heap, interner, operands[0], caller_env)?,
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
    let value = operands[0];
    let text = match type_name(heap, value) {
        "closure" | "builtin" | "special" => "function",
        storage if id == STORAGE_MODE => storage,
        "integer" | "double" => "numeric",
        "symbol" => "name",
        "language" => {
            if let Some(RObject::Language { car, .. }) = heap.object(value)
                && matches!(heap.object(*car), Some(RObject::Symbol { name, .. }) if interner.symbol_name(*name) == "(")
            {
                "("
            } else {
                "call"
            }
        }
        other => other,
    };
    Ok(heap.alloc(RObject::String(vec![interner.intern_string(text)])))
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
    let value = metadata_operand(heap, interner, args, caller_env)?;
    let kind = type_name(heap, value);
    let yes = match id {
        IS_NUMERIC_FN => matches!(kind, "integer" | "double") && !is_factor(heap, interner, value),
        IS_INTEGER_FN => kind == "integer" && !is_factor(heap, interner, value),
        IS_DOUBLE_FN => kind == "double",
        IS_LOGICAL_FN => kind == "logical",
        _ => kind == "character",
    };
    Ok(heap.alloc(RObject::Logical(vec![yes as i32])))
}

pub(super) fn inherits_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let slots = r_core::prim::eval_matched_args_rooted(
        heap,
        interner,
        args,
        caller_env,
        &["x", "what", "which"],
        &roots,
    )?;
    let x = slots[0].ok_or(EvalError::TypeError(
        r#"argument "x" is missing, with no default"#,
    ))?;
    let requested = slots[1].ok_or(EvalError::TypeError(
        r#"argument "what" is missing, with no default"#,
    ))?;
    // GNU do_inherits' nameOfClass protocol exactly: a classed
    // non-character `what` goes through base::nameOfClass(X) with X
    // bound to the already-evaluated value inside a scratch
    // environment — the value itself never re-evaluating.
    let what = if !matches!(heap.object(requested), Some(RObject::String(_)))
        && get_attrib(heap, interner, requested, "class").is_some()
    {
        let scratch = r_core::env::new_environment(heap, caller_env);
        let xsym = interner.intern_symbol("X");
        let _ = r_core::env::define(heap, scratch, xsym, requested);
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
            Ok(_) => requested,
            Err(e) => return Err(e),
        }
    } else {
        requested
    };
    roots.protect(what);
    if !matches!(heap.object(what), Some(RObject::String(_))) {
        return Err(EvalError::TypeError(
            "'what' must be a character vector or an object with a nameOfClass() method",
        )
        .into());
    }
    let which = if let Some(flag) = slots[2] {
        match heap.object(flag) {
            Some(RObject::Logical(v)) if v.len() == 1 => logical_or_na(heap, flag)
                .ok_or(EvalError::TypeError("NA in coercion to boolean"))?,
            _ => {
                return Err(
                    EvalError::TypeError("'which' must be a length 1 logical vector").into(),
                );
            }
        }
    } else {
        false
    };
    // inherits uses class(x), except S4 objects expand through
    // methods:::.extendsForS3 (matching GNU R_data_class2 / Rf_inherits2).
    let classes = if heap.get(x).is_some_and(|slot| slot.flags.s4())
        && get_attrib(heap, interner, x, "class").is_some()
    {
        super::dispatch::dispatch_classes(heap, interner, x)?
    } else {
        let class = super::attributes::data_class(heap, interner, x);
        string_vec(heap, interner, class)
    };
    let wanted = string_vec(heap, interner, what);
    if which {
        let positions = wanted
            .iter()
            .map(|name| {
                classes
                    .iter()
                    .position(|c| c == name)
                    .map_or(0, |index| (index + 1) as i32)
            })
            .collect();
        return Ok(heap.alloc(RObject::Integer(positions)));
    }
    let found = wanted.iter().any(|name| classes.contains(name));
    Ok(heap.alloc(RObject::Logical(vec![i32::from(found)])))
}
