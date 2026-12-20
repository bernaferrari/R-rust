//! Iterative decoders for pairlist chains and GNU bytecode constant pools.

use super::decode::{read_attrib, read_item_with_flags, read_object_item};
use super::reader::{Item, Reader};
use super::wire::unpack_flags;
use super::{
    ACTIVE_BINDING_LEVS, ATTRLANGSXP, ATTRLISTSXP, BCODESXP, BCREPDEF, BCREPREF, BINDING_LOCK_LEVS,
    BytecodeIssue, CLOSXP, DOTSXP, GNU_BC_MIN_VERSION, GNU_BC_VERSION, LANGSXP, LISTSXP, PROMSXP,
    PersistentRestore, S4_OBJECT_LEVS, bytecode,
};
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::SymbolInterner;
use crate::object::{BytecodeChunk, RObject};
use crate::primitive_ids::PrimitiveId;
use std::rc::Rc;

/// The iterative chain reader exactly as GNU's ReadItem_Iterative
/// arranges: pairlist-family nodes build in a loop — attributes first,
/// then the tag slot, then the car — the chain closing on the first
/// non-pairlist tail.
pub(super) fn read_chain(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    reader: &mut Reader<'_>,
    default_env: ValueId,
    prim_lookup: &dyn Fn(&str) -> Option<PrimitiveId>,
    mut flags: u32,
) -> Option<ValueId> {
    let mut first: Option<ValueId> = None;
    let mut last: Option<ValueId> = None;
    loop {
        let (type_num, levs, _, hasattr, hastag) = unpack_flags(flags);
        // Allocate the chain node with its final type — closure and
        // promise field semantics differ from pairlist nodes exactly as
        // GNU's shared cons layout arranges.
        heap.check_decode_node()?;
        let id = match type_num {
            LISTSXP | DOTSXP => heap.alloc(RObject::Pairlist {
                car: ValueId::NIL,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            }),
            LANGSXP => heap.alloc(RObject::Language {
                car: ValueId::NIL,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            }),
            CLOSXP => heap.alloc(RObject::Closure {
                formals: ValueId::NIL,
                body: ValueId::NIL,
                env: heap.packages.base_env_id.unwrap_or(ValueId::BASE_ENV),
            }),
            PROMSXP => heap.alloc(RObject::Promise {
                expr: ValueId::NIL,
                env: heap.packages.base_env_id.unwrap_or(ValueId::BASE_ENV),
                value: ValueId::NIL,
            }),
            _ => return None,
        };
        if first.is_none() {
            first = Some(id);
        }
        // Link the previous node's tail exactly as the chain arranges —
        // the closure body and promise expression ride the same edge.
        if let Some(prev) = last {
            link_chain_tail(heap, prev, id, reader.public);
        }
        let attrib = if hasattr {
            read_attrib(heap, interner, reader, default_env, prim_lookup)?
        } else {
            ValueId::NIL
        };
        let slot = heap.get_mut(id)?;
        slot.attrib = attrib;
        slot.flags.set_s4(levs & S4_OBJECT_LEVS != 0);
        slot.flags.set_dots(type_num == DOTSXP);
        if type_num == LISTSXP {
            slot.flags.set_omitted_binding(levs & 15 != 0);
            slot.flags.set_locked_binding(levs & BINDING_LOCK_LEVS != 0);
            slot.flags
                .set_active_binding(levs & ACTIVE_BINDING_LEVS != 0);
        }
        let tag_value = if hastag {
            read_object_item(heap, interner, reader, default_env, prim_lookup)?
        } else {
            ValueId::NIL
        };
        let car_value = read_object_item(heap, interner, reader, default_env, prim_lookup)?;
        // Field assignment exactly as the type's layout arranges.
        if let Some(slot) = heap.get_mut(id) {
            match &mut slot.body {
                RObject::Pairlist { car, tag, .. } | RObject::Language { car, tag, .. } => {
                    *car = car_value;
                    *tag = tag_value;
                }
                RObject::Closure { formals, env, .. } => {
                    *formals = car_value;
                    if tag_value != ValueId::NIL {
                        *env = tag_value;
                    }
                }
                RObject::Promise { value, env, .. } => {
                    *value = car_value;
                    if tag_value != ValueId::NIL {
                        *env = tag_value;
                    }
                }
                _ => {}
            }
        }
        last = Some(id);
        // The tail flags decide whether the chain continues — the first
        // non-pairlist tail reads recursively exactly as GNU arranges.
        let next_flags = reader.in_int()? as u32;
        let next_type = next_flags & 255;
        if matches!(next_type, LISTSXP | LANGSXP | CLOSXP | PROMSXP | DOTSXP) {
            flags = next_flags;
        } else {
            let tail =
                read_item_with_flags(heap, interner, reader, default_env, prim_lookup, next_flags)?;
            let tail_value = match tail {
                Item::Object(value) => value,
                Item::Char(_) => return None,
            };
            if let Some(prev) = last {
                link_chain_tail(heap, prev, tail_value, reader.public);
            }
            return first;
        }
    }
}

/// GNU bytecode has its own grammar for constants and shared language cells.
/// A work stack handles nested bytecode and long calls without native recursion.
pub(super) fn read_bytecode(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    reader: &mut Reader<'_>,
    default_env: ValueId,
    prim_lookup: &dyn Fn(&str) -> Option<PrimitiveId>,
) -> Option<ValueId> {
    enum Task {
        Code,
        Constants {
            code: Vec<u8>,
            start: usize,
            remaining: usize,
        },
        Cell,
        FinishCell(ValueId),
    }
    // Account for unfinished code blocks, partial constants, and the work
    // stack in the same budget as enclosing wire vectors. Hooks inherit this
    // charge via Reader::pending_bytes. Growth is geometric but fallible.
    fn reserve<T>(
        heap: &Heap,
        reader: &mut Reader<'_>,
        stack: &mut Vec<T>,
        extra: usize,
    ) -> Option<()> {
        let needed = stack.len().checked_add(extra)?;
        if needed <= stack.capacity() {
            return Some(());
        }
        let target = needed.max(stack.capacity().checked_mul(2)?).max(4);
        let old = stack.capacity().checked_mul(size_of::<T>())?;
        heap.check_allocation(
            reader
                .pending_bytes
                .checked_add(target.checked_mul(size_of::<T>())?)?,
            1,
        )
        .ok()?;
        stack.try_reserve_exact(target - stack.len()).ok()?;
        reader.pending_bytes = reader
            .pending_bytes
            .checked_sub(old)?
            .checked_add(stack.capacity().checked_mul(size_of::<T>())?)?;
        Some(())
    }

    let ref_count = usize::try_from(reader.in_int()?).ok()?;
    // BCREPDEF only defines pairlist and language cells, so NIL marks a
    // slot for which no definition has been read yet.
    let mut refs = reader.vector(heap, ref_count, 4, size_of::<ValueId>())?;
    refs.resize(ref_count, ValueId::NIL);
    let mut tasks = Vec::new();
    reserve(heap, reader, &mut tasks, 1)?;
    tasks.push(Task::Code);
    let mut pools = Vec::new();
    let mut values = Vec::new();
    let mut steps = 0usize;
    while let Some(task) = tasks.pop() {
        if steps.is_multiple_of(1024) {
            heap.check_numerical_limits().ok()?;
        }
        steps += 1;
        reserve(heap, reader, &mut tasks, 3)?;
        reserve(heap, reader, &mut values, 1)?;
        match task {
            Task::Code => {
                let opcodes = read_object_item(heap, interner, reader, default_env, prim_lookup)?;
                let Some(RObject::Integer(words)) = heap.object(opcodes) else {
                    return None;
                };
                let remaining = usize::try_from(reader.in_int()?).ok()?;
                // Inspect every wire chunk, including nested code and promise
                // tails, before link_chain_tail can substitute constant zero.
                // A hook may return an unrelated pre-existing object graph.
                let report = match reader.persistent_resolver {
                    Some(
                        PersistentRestore::Package { issue, .. }
                        | PersistentRestore::LazyFetch { issue, .. },
                    ) => Some(issue),
                    _ => None,
                };
                let version = {
                    let mut boundaries = Vec::new();
                    if report.is_some() {
                        heap.check_allocation(reader.pending_bytes.checked_add(words.len())?, 1)
                            .ok()?;
                        boundaries.try_reserve_exact(words.len()).ok()?;
                        boundaries.resize(words.len(), 0);
                    }
                    match bytecode::validate(
                        words,
                        remaining,
                        report.map(|_| boundaries.as_mut_slice()),
                    ) {
                        Ok(version) => version,
                        Err(problem) => {
                            if let Some(report) = report {
                                report.set(Some(problem));
                            } else if reader.public {
                                reader.error = Some(match problem {
                                    BytecodeIssue::Unknown { .. } => {
                                        "unknown instruction code".to_owned()
                                    }
                                    _ => problem.to_string(),
                                });
                            }
                            return None;
                        }
                    }
                };
                let bytes = words.len().checked_mul(size_of::<i32>())?;
                heap.check_allocation(reader.pending_bytes.checked_add(bytes)?, 1)
                    .ok()?;
                let mut code = Vec::new();
                code.try_reserve_exact(bytes).ok()?;
                reader.pending_bytes = reader.pending_bytes.checked_add(code.capacity())?;
                code.extend_from_slice(&version.to_le_bytes());
                for word in &words[1..] {
                    code.extend_from_slice(&word.to_le_bytes());
                }
                tasks.push(Task::Constants {
                    code,
                    start: values.len(),
                    remaining,
                });
            }
            Task::Constants {
                code,
                start,
                remaining: 0,
            } => {
                let count = values.len().checked_sub(start)?;
                let bytes = count.checked_mul(size_of::<ValueId>())?;
                heap.check_allocation(reader.pending_bytes.checked_add(bytes)?, 1)
                    .ok()?;
                let mut constants = Vec::new();
                constants.try_reserve_exact(count).ok()?;
                constants.extend(values.drain(start..));
                // The allocated bytecode slot takes ownership of both vectors.
                reader.pending_bytes = reader.pending_bytes.checked_sub(code.capacity())?;
                let chunk = BytecodeChunk { code, constants };
                let object = heap.alloc_decoded(RObject::Bytecode(Rc::new(chunk)))?;
                if heap.checking_constants() {
                    reserve(heap, reader, &mut pools, 1)?;
                    pools.push(object);
                }
                values.push(object);
            }
            Task::Constants {
                code,
                start,
                remaining,
            } => {
                tasks.push(Task::Constants {
                    code,
                    start,
                    remaining: remaining - 1,
                });
                tasks.push(Task::Cell);
            }
            Task::Cell => {
                let mut kind = reader.in_int()? as u32;
                if kind == BCODESXP {
                    tasks.push(Task::Code);
                    continue;
                }
                if kind == BCREPREF {
                    let id = *refs.get(usize::try_from(reader.in_int()?).ok()?)?;
                    if id == ValueId::NIL {
                        return None;
                    }
                    values.push(id);
                    continue;
                }
                let mut index = None;
                if kind == BCREPDEF {
                    let slot = usize::try_from(reader.in_int()?).ok()?;
                    if *refs.get(slot)? != ValueId::NIL {
                        return None;
                    }
                    index = Some(slot);
                    kind = reader.in_int()? as u32;
                }
                if matches!(kind, LANGSXP | LISTSXP | ATTRLANGSXP | ATTRLISTSXP) {
                    let attrib = if matches!(kind, ATTRLANGSXP | ATTRLISTSXP) {
                        read_attrib(heap, interner, reader, default_env, prim_lookup)?
                    } else {
                        ValueId::NIL
                    };
                    let tag = read_object_item(heap, interner, reader, default_env, prim_lookup)?;
                    let node = if matches!(kind, LANGSXP | ATTRLANGSXP) {
                        RObject::Language {
                            car: ValueId::NIL,
                            cdr: ValueId::NIL,
                            tag,
                        }
                    } else {
                        RObject::Pairlist {
                            car: ValueId::NIL,
                            cdr: ValueId::NIL,
                            tag,
                        }
                    };
                    let node = heap.alloc_decoded(node)?;
                    heap.get_mut(node)?.attrib = attrib;
                    if let Some(index) = index {
                        refs[index] = node;
                    }
                    tasks.extend([Task::FinishCell(node), Task::Cell, Task::Cell]);
                } else if index.is_some() {
                    return None;
                } else {
                    values.push(read_object_item(
                        heap,
                        interner,
                        reader,
                        default_env,
                        prim_lookup,
                    )?);
                }
            }
            Task::FinishCell(node) => {
                let tail = values.pop()?;
                let head = values.pop()?;
                match &mut heap.get_mut(node)?.body {
                    RObject::Pairlist { car, cdr, .. } | RObject::Language { car, cdr, .. } => {
                        *car = head;
                        *cdr = tail;
                    }
                    _ => return None,
                }
                values.push(node);
            }
        }
    }
    // Wait until BCREPDEF shells, including shared outer cells, are filled.
    if !pools.is_empty() {
        let _parents = heap.reserve_workspace(reader.pending_bytes).ok()?;
        for object in pools {
            heap.register_pool(object)?;
        }
    }
    values.pop()
}

/// Link one chain node's tail edge exactly as the node type's layout
/// arranges — pairlist cdr, closure body, promise expression.
fn link_chain_tail(heap: &mut Heap, node: ValueId, tail: ValueId, public: bool) {
    // Keep GNU's source expression (constant zero) for body() and as the
    // evaluator fallback for instructions outside the supported subset.
    // The bytecode object itself stays associated with the closure exactly
    // as GNU's body slot arranges: compiler::disassemble reads the original
    // opcode stream and constant pool back, and the collector keeps it alive
    // while the closure is reachable.
    let expr = match heap.object(tail) {
        Some(RObject::Bytecode(chunk)) => chunk.constants.first().copied().unwrap_or(tail),
        _ => tail,
    };
    // Public ReadItem drops incompatible compiled bodies, retaining the
    // source in constant zero. Package loaders inspect the original version
    // separately so they can identify the bad database record.
    let bytecode_tail = match heap.object(tail) {
        Some(RObject::Bytecode(chunk)) if public => chunk
            .code
            .get(..4)
            .and_then(|b| b.try_into().ok())
            .map(i32::from_le_bytes)
            .is_some_and(|version| (GNU_BC_MIN_VERSION..=GNU_BC_VERSION).contains(&version)),
        Some(RObject::Bytecode(_)) => true,
        _ => false,
    };
    let mut compiled_closure = false;
    if let Some(slot) = heap.get_mut(node) {
        match &mut slot.body {
            RObject::Pairlist { cdr, .. } | RObject::Language { cdr, .. } => *cdr = tail,
            RObject::Closure { body, .. } => {
                *body = expr;
                compiled_closure = bytecode_tail;
            }
            RObject::Promise { expr: value, .. } => *value = expr,
            _ => {}
        }
    }
    if compiled_closure {
        heap.register_compiled_body(node, tail);
    }
}
