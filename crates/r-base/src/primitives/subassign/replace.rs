use super::super::subset::language_from_subset_list;
use super::super::*;
use super::array::{NA_ASSIGNMENT, check_negative_subscripts};
use super::helpers::{assignment_type, incompatible_assignment, promoted_container};
use super::replace_typed::{ReplaceTarget, apply_replacement, value_rank};

/// Perform linear replacement and preserve attributes on ordinary vector writes.
pub fn subset_replace(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    index: ValueId,
    value: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU do_subassign returns before resolving a growth index when
    // both vectors are empty and no atomic promotion can be required.
    // Keep this outside the shared [[<- core, which must select a slot.
    if object == ValueId::NIL && value == ValueId::NIL {
        return Ok(object);
    }
    if vector_length(heap, value) == Some(0)
        && (object == ValueId::NIL || vector_length(heap, object) == Some(0))
        && let (Some(lhs), Some(rhs)) = (heap.object(object), heap.object(value))
        && (object == ValueId::NIL
            || std::mem::discriminant(lhs) == std::mem::discriminant(rhs)
            || matches!(rhs, RObject::List(_) | RObject::Expression(_)))
    {
        return Ok(object);
    }
    let roots = heap.eval.eval_roots.frame();
    roots.protect(object);
    roots.protect(index);
    roots.protect(value);
    let mut out = subset_replace_core(heap, interner, object, index, value, caller_env)?;
    if promoted_container(heap, object, out) {
        return Ok(out);
    }
    // Extending a vector through a linear subscript invalidates both
    // array attributes. Copy dimensions only for shape-preserving writes.
    let same_length = vector_length(heap, out) == vector_length(heap, object);
    for aname in ["dim", "dimnames", "levels", "class", "names"] {
        if !same_length && matches!(aname, "dim" | "dimnames") {
            continue;
        }
        if get_attrib(heap, interner, out, aname).is_none()
            && let Some(avalue) = get_attrib(heap, interner, object, aname)
        {
            out = copy_with_attrib(heap, interner, out, aname, avalue).unwrap_or(out);
        }
    }
    // VectorAssign mutates a duplicate of the object, so custom attributes
    // survive replacement untouched. copyMostAttrib excludes only the
    // shape/name triplet handled above; user attributes such as note are
    // not part of the factor/class fast list and must ride across too.
    let source_chain = heap
        .get(object)
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    let mut cursor = source_chain;
    let mut seen = std::collections::HashSet::new();
    while cursor != ValueId::NIL && seen.insert(cursor) {
        let step = match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => Some((*car, *cdr, *tag)),
            _ => None,
        };
        let Some((car, next, tag)) = step else {
            break;
        };
        if let Some(RObject::Symbol { name, .. }) = heap.object(tag) {
            let attr_name = interner.symbol_name(*name).to_string();
            if !matches!(attr_name.as_str(), "names" | "dim" | "dimnames")
                && get_attrib(heap, interner, out, &attr_name).is_none()
            {
                out = copy_with_attrib(heap, interner, out, &attr_name, car).unwrap_or(out);
            }
        }
        cursor = next;
    }
    Ok(out)
}

/// Convert a call to the generic-vector form replacement uses, exposing
/// LANGSXP node tags as the names attribute exactly as GNU's pairlist
/// coercion arranges.
fn language_to_tagged_list(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
) -> Result<ValueId, EvalError> {
    let elements = language_elements(heap, object);
    let list_form = heap.alloc(RObject::List(elements));
    let mut tag_texts: Vec<String> = Vec::new();
    if let Some(RObject::Language { cdr, tag, .. }) = heap.object(object).cloned() {
        tag_texts.push(match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
            _ => String::new(),
        });
        let mut cursor = cdr;
        let mut seen = std::collections::HashSet::new();
        while cursor != ValueId::NIL && seen.insert(cursor) {
            match heap.object(cursor) {
                Some(RObject::Pairlist { tag, cdr: next, .. }) => {
                    tag_texts.push(match heap.object(*tag) {
                        Some(RObject::Symbol { name, .. }) => {
                            interner.symbol_name(*name).to_string()
                        }
                        _ => String::new(),
                    });
                    cursor = *next;
                }
                _ => break,
            }
        }
    }
    if tag_texts.iter().any(|name| !name.is_empty()) {
        let interned: Vec<_> = tag_texts
            .iter()
            .map(|name| interner.intern_string(name))
            .collect();
        let names_obj = heap.alloc(RObject::String(interned));
        return copy_with_attrib(heap, interner, list_form, "names", names_obj);
    }
    Ok(list_form)
}

fn subset_replace_core(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    object: ValueId,
    index: ValueId,
    value: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU treats a call as its tagged generic-vector decomposition for
    // replacement. Character indices therefore append genuinely named
    // arguments rather than positional trailing cells.
    if matches!(heap.object(object), Some(RObject::Language { .. })) {
        let tagged = language_to_tagged_list(heap, interner, object)?;
        let replaced = subset_replace_core(heap, interner, tagged, index, value, caller_env)?;
        // Empty extraction can return NULL. Replacement must preserve
        // a head for the resulting call, even when every slot was deleted.
        if matches!(heap.object(replaced), Some(RObject::List(items)) if items.is_empty()) {
            return Err(EvalError::TypeError(
                "result is zero-length and so cannot be a language object",
            )
            .into());
        }
        return language_from_subset_list(heap, interner, replaced).map_err(RSignal::from);
    }
    // Pairlist replacement uses the same generic-vector decomposition as
    // pairlist subsetting exactly as GNU: tags become names, replacement
    // answers a list rather than reconstructing a dotted-pair spine.
    let object = if matches!(heap.object(object), Some(RObject::Pairlist { .. })) {
        let mut elements = Vec::new();
        let mut tag_texts = Vec::new();
        let mut cursor = object;
        let mut seen = std::collections::HashSet::new();
        while cursor != ValueId::NIL && seen.insert(cursor) {
            let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) else {
                break;
            };
            elements.push(car);
            tag_texts.push(match heap.object(tag) {
                Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
                _ => String::new(),
            });
            cursor = cdr;
        }
        let list_form = heap.alloc(RObject::List(elements));
        if tag_texts.iter().any(|name| !name.is_empty()) {
            let interned: Vec<_> = tag_texts
                .iter()
                .map(|name| interner.intern_string(name))
                .collect();
            let names_obj = heap.alloc(RObject::String(interned));
            copy_with_attrib(heap, interner, list_form, "names", names_obj)
                .map_err(|_e| EvalError::TypeError("names attach"))?
        } else {
            list_form
        }
    } else {
        object
    };
    // Coordinate-matrix replacement resolves through the shared matrix
    // index discipline exactly as GNU — the positions then flowing
    // through the ordinary typed machinery.
    if let Some(coords) = coordinate_positions(heap, interner, object, index)? {
        let rewritten: Vec<i32> = coords
            .iter()
            .map(|p| {
                if *p == usize::MAX {
                    r_core::object::NA_INTEGER
                } else {
                    *p as i32 + 1
                }
            })
            .collect();
        let rewritten_id = heap.alloc(RObject::Integer(rewritten));
        return subset_replace_core(heap, interner, object, rewritten_id, value, caller_env);
    }
    // GNU's character replacement exactly: indices resolve against the
    // names attribute progressively — each unmatched name extends the
    // vector once, duplicates within the same call resolving into the
    // slot the first occurrence created. The rewritten integer index
    // then flows through the ordinary machinery, the grown names
    // attaching to the result.
    if let Some(RObject::String(values)) = heap.object(index) {
        let index_ids = values.clone();
        let empty_id = interner.intern_string("");
        let native = heap.io.native_encoding;
        let mut names: Vec<r_core::intern::InternedStr> =
            match get_attrib(heap, interner, object, "names") {
                Some(id) => match heap.object(id) {
                    Some(RObject::String(entries)) => entries.clone(),
                    _ => Vec::new(),
                },
                None => {
                    // For a 1D array without `names`, GNU R resolves character
                    // subscripts against `dimnames[[1]]` (PR#18936).
                    let is_1d = get_attrib(heap, interner, object, "dim").is_some_and(|dim_id| {
                        matches!(
                            heap.object(dim_id),
                            Some(RObject::Integer(d)) if d.len() == 1
                        )
                    });
                    if is_1d {
                        get_attrib(heap, interner, object, "dimnames")
                            .and_then(|dn_id| match heap.object(dn_id) {
                                Some(RObject::List(parts)) => parts.first().copied(),
                                _ => None,
                            })
                            .and_then(|first| match heap.object(first) {
                                Some(RObject::String(entries)) => Some(entries.clone()),
                                _ => None,
                            })
                            .unwrap_or_default()
                    } else {
                        Vec::new()
                    }
                }
            };
        let base_length = vector_length(heap, object).unwrap_or(0);
        if names.len() < base_length {
            names.resize(base_length, empty_id);
        }
        let mut positions: Vec<i32> = Vec::new();
        let mut cur_len = base_length;
        let mut grew = false;
        for id in &index_ids {
            // Replacement names are not extraction subscripts: NA and the
            // empty string are both valid new-name payloads in GNU. Empty
            // existing names still never match (so empty appends another
            // empty name), while NA names do match existing NA names.
            let wanted_key = matching::string_match_key(interner, *id, native);
            match names.iter().position(|n| {
                !interner.string_bytes(*n).is_empty()
                    && matching::string_match_key(interner, *n, native) == wanted_key
            }) {
                Some(pos) => positions.push(pos as i32 + 1),
                None => {
                    positions.push(cur_len as i32 + 1);
                    if names.len() <= cur_len {
                        names.resize(cur_len + 1, empty_id);
                    }
                    names[cur_len] = *id;
                    cur_len += 1;
                    grew = true;
                }
            }
        }
        let rewritten = heap.alloc(RObject::Integer(positions));
        let result = subset_replace(heap, interner, object, rewritten, value, caller_env)?;
        if grew {
            let names_vec = heap.alloc(RObject::String(names));
            return copy_with_attrib(heap, interner, result, "names", names_vec)
                .map_err(RSignal::from);
        }
        return Ok(result);
    }
    // Resolve positions exactly as subsetting does, but out-of-range
    // positive indices extend rather than pad-NA-read.
    // GNU's NULL lattice exactly — assignment into NULL creating a fresh
    // vector of the replacement's type exactly as subscript.c arranges.
    let object =
        if matches!(heap.object(object), Some(RObject::Nil) | None) || object == ValueId::NIL {
            if vector_length(heap, value) == Some(0) {
                return Ok(ValueId::NIL);
            }
            match heap.object(value) {
                Some(RObject::String(_)) => heap.alloc(RObject::String(Vec::new())),
                Some(RObject::Integer(_)) => heap.alloc(RObject::Integer(Vec::new())),
                Some(RObject::Logical(_)) => heap.alloc(RObject::Logical(Vec::new())),
                Some(RObject::Real(_)) => heap.alloc(RObject::Real(Vec::new())),
                Some(RObject::Complex(_)) => heap.alloc(RObject::Complex(Vec::new())),
                Some(RObject::Raw(_)) => heap.alloc(RObject::Raw(Vec::new())),
                Some(RObject::List(_)) => heap.alloc(RObject::List(Vec::new())),
                _ => object,
            }
        } else {
            object
        };
    let length =
        vector_length(heap, object).ok_or(EvalError::TypeError("replacement requires a vector"))?;
    enum Positions {
        Replace(Vec<usize>, usize),
    }
    let positions = match heap.object(index) {
        Some(RObject::Integer(values)) | Some(RObject::Logical(values)) => {
            let values = values.clone();
            let is_logical = matches!(heap.object(index), Some(RObject::Logical(_)));
            if !is_logical
                && values
                    .iter()
                    .any(|&v| v < 0 && v != r_core::object::NA_INTEGER)
            {
                check_negative_subscripts(&values)?;
            }
            if values.contains(&r_core::object::NA_INTEGER)
                && vector_length(heap, value).is_some_and(|n| n > 1)
            {
                return Err(EvalError::TypeError(NA_ASSIGNMENT).into());
            }
            if is_logical {
                let mut out = Vec::new();
                let extent = if values.is_empty() {
                    0
                } else {
                    length.max(values.len())
                };
                for i in 0..extent {
                    let flag = values[i % values.len()];
                    if flag != 0 && flag != r_core::object::NA_INTEGER {
                        out.push(i);
                    }
                }
                Positions::Replace(out, values.len())
            } else if values
                .iter()
                .any(|v| *v < 0 && *v != r_core::object::NA_INTEGER)
            {
                let excluded: Vec<usize> = values
                    .iter()
                    .filter(|v| **v < 0 && **v != r_core::object::NA_INTEGER)
                    .map(|v| (-*v - 1) as usize)
                    .collect();
                Positions::Replace((0..length).filter(|i| !excluded.contains(i)).collect(), 0)
            } else {
                Positions::Replace(
                    values
                        .iter()
                        .filter(|v| **v > 0)
                        .map(|v| (*v - 1) as usize)
                        .collect(),
                    0,
                )
            }
        }
        Some(RObject::Real(values)) => {
            // An index beyond the integer range would grow the target past
            // what can be allocated; GNU reports the allocation failure
            // rather than saturating the subscript.
            if let Some(huge) = values.iter().find(|v| **v >= i32::MAX as f64 + 1.0) {
                return Err(EvalError::Condition(format!(
                    "cannot allocate vector of length {}",
                    *huge as i64
                ))
                .into());
            }
            let truncs: Vec<i32> = values
                .iter()
                .map(|v| {
                    if v.is_nan() {
                        r_core::object::NA_INTEGER
                    } else {
                        *v as i32
                    }
                })
                .collect();
            let truncated = heap.alloc(RObject::Integer(truncs));
            return subset_replace(heap, interner, object, truncated, value, caller_env);
        }
        // GNU's NULL index exactly — subscript.c's null subscript selects
        // nothing, the replacement a no-op returning the target unchanged.
        Some(RObject::Nil) | None => Positions::Replace(Vec::new(), 0),
        _ => return Err(EvalError::TypeError("unsupported replacement index").into()),
    };
    let Positions::Replace(positions, minimum_length) = positions;
    if positions.is_empty() && !promoted_container(heap, object, value) {
        // Empty selections skip recycling but still reach SubassignTypeFix.
        // A list coerces the RHS to a list, even when it needs no cells.
        let empty_rank = |id| match heap.object(id) {
            Some(RObject::Altrep(provider)) => match provider.logical_type() {
                r_core::object::AltrepLogicalType::Logical => Some(0),
                r_core::object::AltrepLogicalType::Integer => Some(1),
                r_core::object::AltrepLogicalType::Real => Some(2),
                r_core::object::AltrepLogicalType::Unknown => None,
            },
            _ => value_rank(heap, id),
        };
        match (heap.object(object), heap.object(value)) {
            (Some(RObject::List(_) | RObject::Expression(_)), Some(RObject::Symbol { .. })) => {
                return Err(EvalError::TypeError(
                    "'symbol' object cannot be coerced to type 'list'",
                )
                .into());
            }
            (
                Some(RObject::List(_)),
                Some(
                    RObject::Closure { .. }
                    | RObject::Primitive(_)
                    | RObject::WeakRef { .. }
                    | RObject::External(_),
                ),
            ) => {
                let source = assignment_type(heap, value);
                return Err(EvalError::Condition(format!(
                    "cannot coerce type '{source}' to vector of type 'list'"
                ))
                .into());
            }
            (Some(RObject::List(_)), _) if types::type_name(heap, value) == "environment" => {
                return Err(
                    EvalError::TypeError("environments cannot be coerced to other types").into(),
                );
            }
            (Some(RObject::List(_)), _)
            | (_, Some(RObject::List(_) | RObject::Expression(_) | RObject::Nil))
            | (Some(RObject::Raw(_)), Some(RObject::Raw(_)))
            | (
                Some(RObject::Expression(_)),
                Some(RObject::Language { .. } | RObject::Pairlist { .. } | RObject::S4Object),
            ) => return Ok(object),
            (Some(RObject::Expression(_)), _) if empty_rank(value).is_some() => return Ok(object),
            _ if value == ValueId::NIL => return Ok(object),
            _ => {}
        }
        let (Some(a), Some(b)) = (empty_rank(object), empty_rank(value)) else {
            return incompatible_assignment(heap, object, value);
        };
        if b > a {
            let coerced = match b {
                1 => coerce_integer(heap, interner, object, caller_env),
                2 => coerce_real(heap, interner, object),
                3 => {
                    let reals = reals_of_value(heap, object).unwrap_or_default();
                    let na_real = f64::from_bits(r_core::object::NA_REAL_BITS);
                    let out: Vec<r_core::object::RComplex> = reals
                        .iter()
                        .map(|x| {
                            if x.is_nan() {
                                r_core::object::RComplex {
                                    r: na_real,
                                    i: na_real,
                                }
                            } else {
                                r_core::object::RComplex { r: *x, i: 0.0 }
                            }
                        })
                        .collect();
                    Ok(heap.alloc(RObject::Complex(out)))
                }
                4 => coerce_character(heap, interner, object),
                _ => Ok(object),
            }
            .unwrap_or(object);
            let mut result = coerced;
            for attr_name in ["dim", "dimnames", "names"] {
                if let Some(av) = get_attrib(heap, interner, object, attr_name) {
                    result =
                        copy_with_attrib(heap, interner, result, attr_name, av).unwrap_or(result);
                }
            }
            return Ok(result);
        }
        return Ok(object);
    }

    // With actual slots to replace, an empty vector cannot be recycled.
    // NULL has separate deletion semantics for lists and expressions.
    if !positions.is_empty() && value != ValueId::NIL && vector_length(heap, value) == Some(0) {
        return Err(EvalError::TypeError("replacement has length zero").into());
    }

    let target = ReplaceTarget {
        object,
        positions,
        minimum_length,
    };
    apply_replacement(heap, interner, target, value, caller_env)
}
