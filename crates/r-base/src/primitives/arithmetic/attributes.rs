use super::super::*;

/// Tracks visited pairlist spine nodes with zero heap allocation for short
/// spines (<= 16 nodes) and a `HashSet` overflow for arbitrarily long lists.
///
/// Each reachable node is accepted exactly once; revisiting any node returns
/// `false` so cycles terminate immediately without truncating valid large lists
/// or re-evaluating side-effecting arguments.
pub(super) struct PairlistVisited {
    inline: [ValueId; 16],
    inline_len: usize,
    overflow: Option<std::collections::HashSet<ValueId>>,
}

impl PairlistVisited {
    pub(super) fn new() -> Self {
        Self {
            inline: [ValueId::NIL; 16],
            inline_len: 0,
            overflow: None,
        }
    }

    /// Record `node` as visited. Returns `true` if `node` was not yet seen.
    pub(super) fn visit(&mut self, node: ValueId) -> bool {
        if let Some(set) = self.overflow.as_mut() {
            return set.insert(node);
        }
        if self.inline[..self.inline_len].contains(&node) {
            return false;
        }
        if self.inline_len < self.inline.len() {
            self.inline[self.inline_len] = node;
            self.inline_len += 1;
            true
        } else {
            let mut set = std::collections::HashSet::with_capacity(self.inline.len() * 2);
            set.extend(self.inline);
            let inserted = set.insert(node);
            self.overflow = Some(set);
            inserted
        }
    }
}

/// Read one object's attribute chain in chain order as `(name, value)`
/// entries. GNU's attribute store is a tagged pairlist; order is observable
/// through `attributes()` and through copyMostAttrib's replacement lattice.
fn attribute_entries(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Vec<(String, ValueId)> {
    let mut entries = Vec::new();
    let mut cursor = heap
        .get(value)
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    let mut visited = PairlistVisited::new();
    while cursor != ValueId::NIL && visited.visit(cursor) {
        let (car, cdr, tag) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => (*car, *cdr, *tag),
            _ => break,
        };
        let name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
            _ => String::new(),
        };
        entries.push((name, car));
        cursor = cdr;
    }
    entries
}

/// Rebuild an attribute chain from ordered entries. The chain nodes are
/// freshly allocated, while the values retain their identities exactly as
/// GNU's shallow attribute installation arranges.
pub(in crate::primitives) fn build_attribute_chain(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    entries: &[(String, ValueId)],
) -> ValueId {
    let mut chain = ValueId::NIL;
    for (name, value) in entries.iter().rev() {
        let sym = interner.intern_symbol(name);
        let tag = heap.alloc(RObject::Symbol {
            name: sym,
            value: ValueId::UNBOUND,
            internal: ValueId::UNBOUND,
        });
        chain = heap.alloc(RObject::Pairlist {
            car: *value,
            cdr: chain,
            tag,
        });
    }
    chain
}

fn remove_attribute_in_place(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    target: ValueId,
    attr_name: &str,
) {
    let entries: Vec<(String, ValueId)> = attribute_entries(heap, interner, target)
        .into_iter()
        .filter(|(name, _)| name != attr_name)
        .collect();
    let chain = build_attribute_chain(heap, interner, &entries);
    if let Some(slot) = heap.get_mut(target) {
        slot.attrib = chain;
    }
}

/// GNU `installAttrib` on a fresh result: replacement keeps the existing
/// chain position while a new attribute appends at the chain end. This
/// ordering is visible when two operands carry overlapping custom
/// attributes — the right operand is copied first and the left then
/// overwrites in place.
pub(in crate::primitives) fn install_attribute_in_place(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    target: ValueId,
    attr_name: &str,
    attr_value: ValueId,
) {
    if attr_value == ValueId::NIL {
        remove_attribute_in_place(heap, interner, target, attr_name);
        return;
    }
    let mut cursor = heap
        .get(target)
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    let mut last = ValueId::NIL;
    let mut found = false;
    let mut visited = PairlistVisited::new();
    while cursor != ValueId::NIL && visited.visit(cursor) {
        let (cdr, tag) = match heap.object(cursor) {
            Some(RObject::Pairlist { cdr, tag, .. }) => (*cdr, *tag),
            _ => break,
        };
        let matches_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name) == attr_name,
            _ => false,
        };
        if matches_name {
            if let Some(RObject::Pairlist { car, .. }) = heap.object_mut(cursor) {
                *car = attr_value;
            }
            found = true;
            break;
        }
        last = cursor;
        cursor = cdr;
    }
    if found {
        return;
    }
    let sym = interner.intern_symbol(attr_name);
    let tag = heap.alloc(RObject::Symbol {
        name: sym,
        value: ValueId::UNBOUND,
        internal: ValueId::UNBOUND,
    });
    let node = heap.alloc(RObject::Pairlist {
        car: attr_value,
        cdr: ValueId::NIL,
        tag,
    });
    if last != ValueId::NIL {
        if let Some(RObject::Pairlist { cdr, .. }) = heap.object_mut(last) {
            *cdr = node;
        }
    } else if let Some(slot) = heap.get_mut(target) {
        slot.attrib = node;
    }
}

/// GNU `copyMostAttrib`: every attribute except names, dim and dimnames
/// copies in source-chain order. The object-level S4 bit follows the input
/// exactly as the C implementation's explicit bit copy arranges.
pub(in crate::primitives) fn copy_most_attribs(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: ValueId,
    target: ValueId,
) {
    for (name, value) in attribute_entries(heap, interner, source) {
        if name != "names" && name != "dim" && name != "dimnames" {
            install_attribute_in_place(heap, interner, target, &name, value);
        }
    }
    let source_s4 = heap.get(source).is_some_and(|slot| slot.flags.s4);
    if let Some(slot) = heap.get_mut(target) {
        slot.flags.s4 = source_s4;
    }
}

/// Whether GNU's `isArray` sees this operand: a nonempty integer dim
/// attribute on a vector. Arithmetic operands reaching this lattice are
/// already numeric vectors or NULL.
pub(super) fn array_dim_attribute(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
) -> Option<ValueId> {
    let dim = get_attrib(heap, interner, value, "dim")?;
    match heap.object(dim) {
        Some(RObject::Integer(values)) if !values.is_empty() => Some(dim),
        _ => None,
    }
}

pub(super) fn dim_values(heap: &Heap, dim: ValueId) -> Vec<i32> {
    match heap.object(dim) {
        Some(RObject::Integer(values)) => values.clone(),
        _ => Vec::new(),
    }
}

fn strip_array_dimension(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> Result<ValueId, RSignal> {
    // GNU removes dim through removeAttrib, whose dim case strips dimnames
    // at the same time. Names and every non-shape attribute survive.
    let without_dim = remove_attrib(heap, interner, value, "dim").map_err(RSignal::from)?;
    remove_attrib(heap, interner, without_dim, "dimnames").map_err(RSignal::from)
}

pub(super) fn arithmetic_warning(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    operands: &[ValueId],
    text: &str,
    caller_env: ValueId,
) -> Result<(), RSignal> {
    let frame = heap.eval.eval_roots.frame();
    for operand in operands {
        frame.protect(*operand);
    }
    let call = heap.eval.primitive_call;
    crate::primitives::conditions::signal_warning_with_call(heap, interner, text, caller_env, call)
}

/// GNU R_binary's shape prelude. Length-one arrays in array/vector
/// arithmetic shed their dimensions after the deprecation warning;
/// two arrays must have identical extents; recycling warnings precede the
/// elementwise fold exactly as arithmetic.c arranges.
pub(super) fn prepare_binary_operands(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    mut operands: Vec<ValueId>,
    caller_env: ValueId,
) -> Result<Vec<ValueId>, RSignal> {
    if operands.len() != 2 {
        return Ok(operands);
    }
    let mut left = operands[0];
    let mut right = operands[1];
    let left_len = vector_length(heap, left).unwrap_or(0);
    let right_len = vector_length(heap, right).unwrap_or(0);
    let mut left_array = array_dim_attribute(heap, interner, left).is_some();
    let mut right_array = array_dim_attribute(heap, interner, right).is_some();
    if left_array != right_array {
        if left_array && left_len == 1 && right_len != 1 {
            if right_len != 0 {
                arithmetic_warning(
                    heap,
                    interner,
                    &[left, right],
                    "Recycling array of length 1 in array-vector arithmetic is deprecated.\n  Use c() or as.vector() instead.",
                    caller_env,
                )?;
            }
            left = strip_array_dimension(heap, interner, left)?;
        }
        if right_array && right_len == 1 && left_len != 1 {
            if left_len != 0 {
                arithmetic_warning(
                    heap,
                    interner,
                    &[left, right],
                    "Recycling array of length 1 in vector-array arithmetic is deprecated.\n  Use c() or as.vector() instead.",
                    caller_env,
                )?;
            }
            right = strip_array_dimension(heap, interner, right)?;
        }
    }
    operands[0] = left;
    operands[1] = right;
    left_array = array_dim_attribute(heap, interner, left).is_some();
    right_array = array_dim_attribute(heap, interner, right).is_some();
    if left_array && right_array {
        let left_dims = dim_values(heap, array_dim_attribute(heap, interner, left).unwrap());
        let right_dims = dim_values(heap, array_dim_attribute(heap, interner, right).unwrap());
        if left_dims != right_dims {
            return Err(EvalError::Condition("non-conformable arrays".to_string()).into());
        }
    }
    // Time-series operands carry tsp independently of class. The ts side
    // must be at least as long as the vector side exactly as GNU's
    // ERROR_TSVEC_MISMATCH lattice arranges.
    let left_ts = get_attrib(heap, interner, left, "tsp").is_some();
    let right_ts = get_attrib(heap, interner, right, "tsp").is_some();
    if left_ts && !right_ts && left_len < right_len || right_ts && !left_ts && right_len < left_len
    {
        return Err(EvalError::Condition("time-series/vector length mismatch".to_string()).into());
    }
    if left_len > 0
        && right_len > 0
        && if left_len > right_len {
            !left_len.is_multiple_of(right_len)
        } else {
            !right_len.is_multiple_of(left_len)
        }
    {
        arithmetic_warning(
            heap,
            interner,
            &[left, right],
            "longer object length is not a multiple of shorter object length",
            caller_env,
        )?;
    }
    Ok(operands)
}

/// GNU attribute discipline for elementwise arithmetic: copyMostAttrib
/// copies class and user attributes from every operand whose length is the
/// result length (right first, left overwriting conflicts), while names,
/// dim and dimnames are excluded there and rebuilt by R_binary's shape
/// lattice. Names tie in the left operand's favor only when their length
/// spans the result; array dimnames prefer the left non-NULL margin.
pub fn propagate_arithmetic_attributes(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    left: ValueId,
    right: ValueId,
    result: ValueId,
) -> ValueId {
    let left_len = vector_length(heap, left).unwrap_or(0);
    let right_len = vector_length(heap, right).unwrap_or(0);
    let result_len = vector_length(heap, result).unwrap_or(0);
    if result_len != 0 {
        let right_attrib = heap
            .get(right)
            .map(|slot| slot.attrib)
            .unwrap_or(ValueId::NIL)
            != ValueId::NIL;
        let left_attrib = heap
            .get(left)
            .map(|slot| slot.attrib)
            .unwrap_or(ValueId::NIL)
            != ValueId::NIL;
        if result_len == right_len && right_attrib {
            copy_most_attribs(heap, interner, right, result);
        }
        if result_len == left_len && left_attrib {
            copy_most_attribs(heap, interner, left, result);
        }
    }

    let left_dim = array_dim_attribute(heap, interner, left);
    let right_dim = array_dim_attribute(heap, interner, right);
    let left_array = left_dim.is_some();
    let right_array = right_dim.is_some();
    let dims = if left_array && (right_array || right_len != 0 || left_len == 0) {
        left_dim
    } else if right_array && (left_len != 0 || right_len == 0) {
        right_dim
    } else {
        None
    };
    if let Some(dim) = dims {
        install_attribute_in_place(heap, interner, result, "dim", dim);
        let xnames = get_attrib(heap, interner, left, "dimnames");
        let ynames = get_attrib(heap, interner, right, "dimnames");
        if let Some(dimnames) = xnames.or(ynames) {
            install_attribute_in_place(heap, interner, result, "dimnames", dimnames);
        }
    } else {
        let arrays_involved = left_array || right_array;
        let xnames = if arrays_involved {
            get_attrib(heap, interner, left, "dimnames")
        } else {
            get_attrib(heap, interner, left, "names")
        };
        let ynames = if arrays_involved {
            get_attrib(heap, interner, right, "dimnames")
        } else {
            get_attrib(heap, interner, right, "names")
        };
        // arithmetic.c tests `XLENGTH(val) == xlength(xnames)` before
        // considering the right operand. A missing left names attribute is
        // length zero, so a zero-length result takes the first branch even
        // when the right operand carries empty names.
        let xnames_len = xnames
            .map(|names| vector_length(heap, names).unwrap_or(0))
            .unwrap_or(0);
        let ynames_len = ynames
            .map(|names| vector_length(heap, names).unwrap_or(0))
            .unwrap_or(0);
        if xnames_len == result_len {
            if let Some(names) = xnames {
                install_attribute_in_place(heap, interner, result, "names", names);
            }
        } else if ynames_len == result_len
            && let Some(names) = ynames
        {
            install_attribute_in_place(heap, interner, result, "names", names);
        }
    }

    let left_ts = get_attrib(heap, interner, left, "tsp").is_some();
    let right_ts = get_attrib(heap, interner, right, "tsp").is_some();
    if left_ts || right_ts {
        let source = if left_ts { left } else { right };
        if let Some(tsp) = get_attrib(heap, interner, source, "tsp") {
            install_attribute_in_place(heap, interner, result, "tsp", tsp);
        }
        let class = get_attrib(heap, interner, source, "class").unwrap_or(ValueId::NIL);
        install_attribute_in_place(heap, interner, result, "class", class);
    }
    result
}

/// GNU attribute discipline for elementwise arithmetic: the result carries
/// the attribute chain of the longer operand (ties favor the left), so
/// names survive vector arithmetic and dim/dimnames survive matrix
/// arithmetic exactly.
/// GNU's binary array/logic/relop conformability check and attribute
/// propagation (matching `r-source/src/main/relop.c` and `logic.c`):
/// - Two dimensioned operands with differing `dim` error with "non-conformable arrays".
/// - When `result_len == 0`: a 0-extent array operand retains its `dim` and
///   `dimnames`, whereas a non-empty array combined with a 0-length vector or
///   NULL yields a bare 0-length vector.
/// - When `result_len > 0`: any dimensioned operand whose `prod(dim) != result_len`
///   errors with "dims [product ...] do not match the length of object [...]".
pub(super) fn finalize_array_binary_result(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    left: ValueId,
    right: ValueId,
    result: ValueId,
) -> EvalResult {
    let dim_vec = |heap: &Heap, v: ValueId| -> Option<Vec<i32>> {
        let d = get_attrib(heap, interner, v, "dim")?;
        match heap.object(d) {
            Some(RObject::Integer(vals)) => Some(vals.clone()),
            Some(RObject::Real(vals)) => Some(vals.iter().map(|&x| x as i32).collect()),
            _ => None,
        }
    };
    let left_dim = dim_vec(heap, left);
    let right_dim = dim_vec(heap, right);
    if let (Some(ld), Some(rd)) = (&left_dim, &right_dim)
        && ld != rd
    {
        return Err(EvalError::Condition("non-conformable arrays".to_string()).into());
    }
    let result_len = vector_length(heap, result).unwrap_or(0);
    // A zero-length vector drops the dimensions of a non-empty array.
    // Zero-extent arrays still carry their shape and dimension labels.
    if let Some(dim) = left_dim.as_ref().or(right_dim.as_ref()) {
        if result_len == 0 && !dim.contains(&0) {
            return Ok(result);
        }
        let prod: usize = dim.iter().map(|&x| x.max(0) as usize).product();
        if prod != result_len {
            return Err(EvalError::Condition(format!(
                "dims [product {prod}] do not match the length of object [{result_len}]"
            ))
            .into());
        }
        let mut out = result;
        for name in ["dim", "dimnames"] {
            if let Some(value) = get_attrib(heap, interner, left, name)
                .or_else(|| get_attrib(heap, interner, right, name))
            {
                out = copy_with_attrib(heap, interner, out, name, value).map_err(RSignal::from)?;
            }
        }
        return Ok(out);
    }

    // GNU logic.c and relop.c use the first names vector that fits the
    // result, including explicit character(0) on an empty operand.
    let mut out = result;
    for operand in [left, right] {
        if let Some(names) = get_attrib(heap, interner, operand, "names")
            && vector_length(heap, names) == Some(result_len)
        {
            out = copy_with_attrib(heap, interner, out, "names", names).map_err(RSignal::from)?;
            break;
        }
    }
    Ok(out)
}

pub fn propagate_attributes(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    left: ValueId,
    right: ValueId,
    result: ValueId,
) -> ValueId {
    let left_len = vector_length(heap, left).unwrap_or(0);
    let right_len = vector_length(heap, right).unwrap_or(0);
    let source = if left_len >= right_len { left } else { right };
    let chain = heap
        .get(source)
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    if chain != ValueId::NIL
        && let Some(slot) = heap.get_mut(result)
    {
        slot.attrib = chain;
    }
    // GNU's copyNames discipline exactly — element names truncate to the
    // result length exactly as the attribute copying arranges, oversized
    // chains never inflating the result.
    let result_len = vector_length(heap, result).unwrap_or(0);
    if let Some(names) = get_attrib(heap, interner, result, "names")
        && let Some(RObject::String(vals)) = heap.object(names)
        && vals.len() > result_len
    {
        let truncated: Vec<_> = vals.iter().take(result_len).copied().collect();
        let t = heap.alloc(RObject::String(truncated));
        if let Ok(v) = copy_with_attrib(heap, interner, result, "names", t) {
            return v;
        }
    }
    result
}

/// GNU's SHALLOW_DUPLICATE_ATTRIB arrangement exactly — the result carries
/// the input's entire attribute chain: names, dim, dimnames, class, tsp,
/// and every custom attribute ride through the mathematical transformation
/// exactly as the oracle's math1/math2/do_abs epilogues arrange. rport's
/// attribute chains are persistent — writes rebuild the chain node-by-node
/// exactly as copy_with_attrib arranges — so sharing the chain reads
/// exactly as GNU's shallow duplication, neither side's later attribute
/// writes disturbing the other.
pub(crate) fn shallow_duplicate_attrib(
    heap: &mut Heap,
    result: ValueId,
    source: ValueId,
) -> ValueId {
    let chain = heap
        .get(source)
        .map(|slot| slot.attrib)
        .unwrap_or(ValueId::NIL);
    if chain != ValueId::NIL
        && let Some(slot) = heap.get_mut(result)
    {
        slot.attrib = chain;
    }
    result
}

/// GNU's math2 attribute arrangement exactly — the result carries the
/// entire attribute chain of whichever operand matches the recycled output
/// length, ties favoring the first operand exactly as FINISH_Math2's
/// `n == na` precedence arranges.
pub(crate) fn math2_attrib(
    heap: &mut Heap,
    result: ValueId,
    sa: ValueId,
    sb: ValueId,
    n: usize,
    na: usize,
    nb: usize,
) -> ValueId {
    if n == na {
        shallow_duplicate_attrib(heap, result, sa)
    } else if n == nb {
        shallow_duplicate_attrib(heap, result, sb)
    } else {
        result
    }
}
