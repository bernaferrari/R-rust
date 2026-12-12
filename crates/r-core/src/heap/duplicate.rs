//! One bounded graph copier for GNU disassembly and R_CHECK_CONSTANTS=-1.
use super::{Heap, RObject, ValueId};
use crate::eval::{EvalError, EvalResult, RSignal};
use crate::intern::SymbolInterner;

pub fn disassemble_bytecode(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    code: ValueId,
) -> EvalResult {
    if !matches!(heap.object(code), Some(RObject::Bytecode(_))) {
        return Err(EvalError::Condition("argument is not a byte code object".into()).into());
    }
    copy_graph(heap, interner, code, Edge::Constant)
}

// Only disassembly turns bytecode into a .Code list. LDCONST duplicates
// ordinary values but shares bytecode and environments as reference objects.
pub(super) fn duplicate_value(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: ValueId,
) -> EvalResult {
    copy_graph(heap, interner, id, Edge::Value)
}

fn copy_graph(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    code: ValueId,
    edge: Edge,
) -> EvalResult {
    let mut graph = ConstantCopy::default();
    let result = graph.copy(heap, interner, code, edge)?;
    while let Some((source, target)) = graph.pending.pop() {
        heap.check_numerical_limits()?;
        graph.fill(heap, interner, source, target)?;
    }
    Ok(result)
}

#[derive(Clone, Copy)]
enum Edge {
    // Only a bytecode object directly in the pool gets a .Code list.
    Constant,
    // GNU duplicate_list turns non-head language cells into pairlist cells.
    Tail,
    Value,
}

/// A wire constant can be a shared or cyclic BCREPDEF cell. Allocate
/// each destination before following its children. No R callback or GC
/// checkpoint can run between creating a shell and completing the graph.
#[derive(Default)]
struct ConstantCopy {
    copies: std::collections::HashMap<(ValueId, bool), ValueId>,
    pending: Vec<(ValueId, ValueId)>,
    capacity: usize,
    charge: Option<super::WorkspaceCharge>,
}

const COPY_LIMIT: EvalError = EvalError::TypeError("bytecode constant copy is too large");

fn copy_slice<T: Copy>(items: &[T]) -> Result<Vec<T>, EvalError> {
    let mut out = Vec::new();
    out.try_reserve_exact(items.len()).map_err(|_| COPY_LIMIT)?;
    out.extend_from_slice(items);
    Ok(out)
}

pub(super) fn copy_payload(body: &RObject, tail: bool) -> Result<RObject, EvalError> {
    Ok(match body {
        RObject::Language { car, cdr, tag } if tail => RObject::Pairlist {
            car: *car,
            cdr: *cdr,
            tag: *tag,
        },
        RObject::Integer(items) => RObject::Integer(copy_slice(items)?),
        RObject::Real(items) => RObject::Real(copy_slice(items)?),
        RObject::String(items) => RObject::String(copy_slice(items)?),
        RObject::Raw(items) => RObject::Raw(copy_slice(items)?),
        RObject::Logical(items) => RObject::Logical(copy_slice(items)?),
        RObject::Complex(items) => RObject::Complex(copy_slice(items)?),
        RObject::List(items) => RObject::List(copy_slice(items)?),
        RObject::Expression(items) => RObject::Expression(copy_slice(items)?),
        other => other.clone(),
    })
}

impl ConstantCopy {
    fn reserve(&mut self, heap: &mut Heap) -> Result<(), EvalError> {
        if self.copies.len() < self.capacity {
            return Ok(());
        }
        // Reserve the stack and a power-of-two hash table (including its
        // occupancy bytes), retaining the old charge across growth.
        let capacity = self.capacity.max(4).checked_mul(2).ok_or(COPY_LIMIT)?;
        let entry_bytes =
            size_of::<(ValueId, ValueId)>() + 2 * (size_of::<((ValueId, bool), ValueId)>() + 1);
        let charge =
            heap.reserve_workspace(capacity.checked_mul(entry_bytes).ok_or(COPY_LIMIT)?)?;
        self.copies
            .try_reserve(capacity - self.copies.len())
            .map_err(|_| COPY_LIMIT)?;
        self.pending
            .try_reserve_exact(capacity - self.pending.len())
            .map_err(|_| COPY_LIMIT)?;
        self.capacity = capacity;
        self.charge = Some(charge);
        Ok(())
    }

    fn copy(
        &mut self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        id: ValueId,
        edge: Edge,
    ) -> EvalResult {
        let tail = match heap.object(id) {
            Some(RObject::Language { .. }) => matches!(edge, Edge::Tail),
            Some(RObject::Bytecode(_)) if matches!(edge, Edge::Constant) => false,
            Some(
                RObject::Logical(_)
                | RObject::Integer(_)
                | RObject::Real(_)
                | RObject::Complex(_)
                | RObject::String(_)
                | RObject::Raw(_)
                | RObject::List(_)
                | RObject::Expression(_)
                | RObject::Closure { .. }
                | RObject::Pairlist { .. },
            ) => false,
            // Symbols, environments and other reference types retain identity.
            _ => return Ok(id),
        };
        if let Some(&copy) = self.copies.get(&(id, tail)) {
            return Ok(copy);
        }
        self.reserve(heap)?;
        let body = heap.object(id).ok_or(COPY_LIMIT)?;
        let nodes = if matches!(body, RObject::Bytecode(_)) {
            4
        } else {
            1
        };
        if heap
            .limits
            .node_cap
            .is_some_and(|cap| cap.saturating_sub(heap.live_count()) < nodes)
        {
            return Err(EvalError::TypeError("arena node limit exceeded").into());
        }
        let (copy, target) = if let RObject::Bytecode(chunk) = body {
            let (words, remainder) = chunk.code.as_chunks::<4>();
            if !remainder.is_empty() {
                return Err(EvalError::TypeError("malformed bytecode instruction stream").into());
            }
            let n = chunk.constants.len();
            let bytes = n
                .checked_add(3)
                .and_then(|len| len.checked_mul(size_of::<ValueId>()))
                .and_then(|pool| pool.checked_add(chunk.code.len()))
                .ok_or(COPY_LIMIT)?;
            heap.check_allocation(bytes, 1)?;
            let mut code = Vec::new();
            code.try_reserve_exact(words.len())
                .map_err(|_| COPY_LIMIT)?;
            code.extend(words.iter().copied().map(i32::from_le_bytes));
            let mut pool = Vec::new();
            pool.try_reserve_exact(n).map_err(|_| COPY_LIMIT)?;
            pool.resize(n, ValueId::NIL);
            let code = heap.alloc(RObject::Integer(code));
            let pool = heap.alloc(RObject::List(pool));
            let marker = heap.alloc(RObject::Symbol {
                name: names.intern_symbol(".Code"),
                value: ValueId::UNBOUND,
                internal: ValueId::NIL,
            });
            (heap.alloc(RObject::List(vec![marker, code, pool])), pool)
        } else {
            heap.check_allocation(super::payload_estimate(body), 1)?;
            let node = copy_payload(body, tail)?;
            let copy = heap.alloc(node);
            if let Some(compiled) = heap.compiled_body(id) {
                heap.register_compiled_body(copy, compiled);
            }
            (copy, copy)
        };
        self.copies.insert((id, tail), copy);
        self.pending.push((id, target));
        Ok(copy)
    }

    fn fill(
        &mut self,
        heap: &mut Heap,
        names: &mut SymbolInterner,
        source: ValueId,
        target: ValueId,
    ) -> Result<(), RSignal> {
        if !matches!(heap.object(source), Some(RObject::Bytecode(_))) {
            let attrib = heap.get(source).ok_or(COPY_LIMIT)?.attrib;
            if attrib != ValueId::NIL {
                let copy = self.copy(heap, names, attrib, Edge::Value)?;
                heap.get_mut(target).ok_or(COPY_LIMIT)?.attrib = copy;
            }
        }
        let (n, edge) = match heap.object(source) {
            Some(RObject::Bytecode(chunk)) => (chunk.constants.len(), Edge::Constant),
            Some(RObject::Expression(v) | RObject::List(v)) => (v.len(), Edge::Value),
            Some(RObject::Language { car, cdr, .. } | RObject::Pairlist { car, cdr, .. }) => {
                let (car, cdr) = (*car, *cdr);
                let head = self.copy(heap, names, car, Edge::Value)?;
                let tail = self.copy(heap, names, cdr, Edge::Tail)?;
                match heap.object_mut(target) {
                    Some(
                        RObject::Language { car, cdr, .. } | RObject::Pairlist { car, cdr, .. },
                    ) => {
                        *car = head;
                        *cdr = tail;
                    }
                    _ => return Err(COPY_LIMIT.into()),
                }
                return Ok(());
            }
            _ => return Ok(()),
        };
        for i in 0..n {
            if i % 1024 == 0 {
                heap.check_numerical_limits()?;
            }
            let value = match heap.object(source) {
                Some(RObject::Bytecode(chunk)) => chunk.constants[i],
                Some(RObject::Expression(v) | RObject::List(v)) => v[i],
                _ => return Err(COPY_LIMIT.into()),
            };
            let copy = self.copy(heap, names, value, edge)?;
            match heap.object_mut(target) {
                Some(RObject::Expression(v) | RObject::List(v)) => v[i] = copy,
                _ => return Err(COPY_LIMIT.into()),
            }
        }
        Ok(())
    }
}
