//! Session-local counterpart of GNU R_registerBC. No snapshot owns an R
//! root. The actual bytecode keeps its pool alive until the pre-sweep check.
//! Copies contain only Rust data and generational handles, so cycles are
//! finite and dropping a dead pool never recurses through its graph.
use super::{Heap, WorkspaceCharge, payload_estimate};
use crate::id::ValueId;
use crate::object::RObject;
use std::collections::HashMap;

#[derive(Debug)]
pub(super) struct Registry {
    level: i32,
    modified: bool,
    registrations: usize,
    records: Vec<Pool>,
    index: Option<WorkspaceCharge>,
}

impl Registry {
    /// Construct constant-check settings using a caller-supplied environment
    /// lookup (for example a session's `IoState::environment_value` overlay)
    /// instead of reading the host process environment directly.
    pub(super) fn from_env_lookup(lookup: impl FnOnce(&str) -> Option<String>) -> Self {
        Self {
            level: lookup("R_CHECK_CONSTANTS")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0),
            modified: false,
            registrations: 0,
            records: Vec::new(),
            index: None,
        }
    }
}

impl Default for Registry {
    fn default() -> Self {
        // Host-process startup default fallback matching docs/runtime-hardening.md
        // ("Set R_CHECK_CONSTANTS before creating a native session"). Callers
        // with a session env overlay can use `Registry::from_env_lookup`.
        Self::from_env_lookup(|name| std::env::var(name).ok())
    }
}

type Originals = HashMap<ValueId, (ValueId, RObject)>;

#[derive(Debug)]
struct Pool {
    code: ValueId,
    originals: Originals,
    _storage: WorkspaceCharge,
}

impl Pool {
    fn capture(heap: &mut Heap, code: ValueId) -> Option<Self> {
        let mut originals = Originals::new();
        let mut storage = heap.reserve_workspace(0).ok()?;
        let mut pending = vec![];
        let mut work = heap.reserve_workspace(size_of::<ValueId>()).ok()?;
        pending.try_reserve_exact(1).ok()?;
        pending.push(code);
        let mut payload = 0usize;
        let mut capacity = 0usize;
        let mut steps = 0usize;
        while let Some(id) = pending.pop() {
            if steps.is_multiple_of(1024) {
                heap.check_numerical_limits().ok()?;
            }
            steps += 1;
            if id.is_sentinel() || originals.contains_key(&id) {
                continue;
            }
            let body = heap.object(id)?;
            let edges = match body {
                // Nested code has its own registration. Reference objects
                // are checked by handle in the parent, never by contents.
                RObject::Bytecode(chunk) if id == code => chunk.constants.len(),
                RObject::List(v) | RObject::Expression(v) => v.len(),
                RObject::Pairlist { .. } | RObject::Language { .. } => 3,
                RObject::Closure { .. } => 2,
                RObject::Integer(_)
                | RObject::Logical(_)
                | RObject::Real(_)
                | RObject::Complex(_)
                | RObject::Raw(_)
                | RObject::String(_)
                | RObject::S4Object => 0,
                _ => continue,
            };
            // Bytecode chunks are immutable Rc values. Retaining this Rc
            // also detects replacement of the chunk or its pool.
            if id != code {
                payload = payload.checked_add(payload_estimate(body))?;
            }
            if originals.len() == capacity {
                let next = capacity.max(4).checked_mul(2)?;
                let bytes =
                    next.checked_mul(2 * (size_of::<(ValueId, (ValueId, RObject))>() + 1))?;
                let charge = heap.reserve_workspace(bytes.checked_add(payload)?).ok()?;
                originals.try_reserve(next - originals.len()).ok()?;
                storage = charge;
                capacity = next;
            } else {
                let bytes =
                    capacity.checked_mul(2 * (size_of::<(ValueId, (ValueId, RObject))>() + 1))?;
                storage.resize(heap, bytes.checked_add(payload)?).ok()?;
            }
            let need = pending.len().checked_add(edges)?.checked_add(1)?;
            if need > pending.capacity() {
                let target = need.max(pending.capacity().checked_mul(2)?);
                let charge = heap
                    .reserve_workspace(target.checked_mul(size_of::<ValueId>())?)
                    .ok()?;
                pending.try_reserve_exact(target - pending.len()).ok()?;
                work = charge;
            }
            let slot = heap.get(id)?;
            match &slot.body {
                RObject::Closure { body, formals, .. } => pending.extend([*body, *formals]),
                other => other.trace_edges(&mut pending),
            }
            let attrib = if id == code {
                ValueId::NIL
            } else {
                slot.attrib
            };
            pending.push(attrib);
            originals.insert(
                id,
                (
                    attrib,
                    super::duplicate::copy_payload(&slot.body, false).ok()?,
                ),
            );
        }
        drop(work);
        Some(Self {
            code,
            originals,
            _storage: storage,
        })
    }

    fn unchanged(&self, heap: &Heap) -> bool {
        self.originals.iter().all(|(&id, (attrib, original))| {
            heap.get(id).is_some_and(|slot| {
                (id == self.code || slot.attrib == *attrib) && same(original, &slot.body)
            })
        })
    }
}

// Compare the original bit patterns including signed zero and NA payloads.
// Structural edges are checked in order, independent of physical slot reuse.
fn same(a: &RObject, b: &RObject) -> bool {
    use RObject::*;
    match (a, b) {
        (Logical(x), Logical(y)) | (Integer(x), Integer(y)) => x == y,
        (String(x), String(y)) => x == y,
        (Raw(x), Raw(y)) => x == y,
        (List(x), List(y)) | (Expression(x), Expression(y)) => x == y,
        (Real(x), Real(y)) => x
            .iter()
            .map(|x| x.to_bits())
            .eq(y.iter().map(|y| y.to_bits())),
        (Complex(x), Complex(y)) => x
            .iter()
            .map(|x| (x.r.to_bits(), x.i.to_bits()))
            .eq(y.iter().map(|y| (y.r.to_bits(), y.i.to_bits()))),
        (
            Pairlist {
                car: a,
                cdr: b,
                tag: c,
            },
            Pairlist {
                car: x,
                cdr: y,
                tag: z,
            },
        )
        | (
            Language {
                car: a,
                cdr: b,
                tag: c,
            },
            Language {
                car: x,
                cdr: y,
                tag: z,
            },
        ) => (a, b, c) == (x, y, z),
        (
            Closure {
                formals: a,
                body: b,
                ..
            },
            Closure {
                formals: x,
                body: y,
                ..
            },
        ) => (a, b) == (x, y),
        (Bytecode(x), Bytecode(y)) => std::rc::Rc::ptr_eq(x, y),
        (S4Object, S4Object) => true,
        _ => false,
    }
}

impl Heap {
    pub(crate) fn load_constant(
        &mut self,
        names: &mut crate::intern::SymbolInterner,
        id: ValueId,
    ) -> crate::eval::EvalResult {
        if self.arena.constants.level < 0 {
            super::duplicate::duplicate_value(self, names, id)
        } else {
            Ok(id)
        }
    }

    pub(crate) fn checking_constants(&self) -> bool {
        self.arena.constants.level > 0
    }

    pub(crate) fn register_pool(&mut self, code: ValueId) -> Option<()> {
        if !self.checking_constants() {
            return Some(());
        }
        // GNU eval.c checks the registry every CONST_CHECK_COUNT registrations.
        self.arena.constants.registrations += 1;
        if self.arena.constants.registrations == 1000 {
            self.arena.constants.registrations = 0;
            let changed = self
                .arena
                .constants
                .records
                .iter()
                .any(|pool| !pool.unchanged(self));
            self.arena.constants.modified |= changed;
        }
        let pool = Pool::capture(self, code)?;
        let n = self.arena.constants.records.len();
        if n == self.arena.constants.records.capacity() {
            let next = n.max(2).checked_mul(2)?;
            let charge = self
                .reserve_workspace(next.checked_mul(size_of::<Pool>())?)
                .ok()?;
            let registry = &mut self.arena.constants;
            registry.records.try_reserve_exact(next - n).ok()?;
            registry.index = Some(charge);
        }
        self.arena.constants.records.push(pool);
        Some(())
    }

    pub(crate) fn sweep_constants(&mut self, live: impl Fn(ValueId) -> bool) {
        if !self.checking_constants() {
            return;
        }
        let registry = &self.arena.constants;
        let changed = registry
            .records
            .iter()
            .any(|pool| (registry.level >= 2 || !live(pool.code)) && !pool.unchanged(self));
        let registry = &mut self.arena.constants;
        registry.modified |= changed;
        registry.records.retain(|pool| live(pool.code));
        if registry.records.is_empty() {
            registry.records = Vec::new();
            registry.index = None;
        }
    }

    pub(crate) fn check_after_dot_call(&mut self) -> Result<(), crate::eval::EvalError> {
        let level = self.arena.constants.level;
        if level >= 4 && self.modified_constants(true) {
            let message = if level >= 5 {
                "compiler constants were modified! (detected after .Call, checking disabled for this session)"
            } else {
                "compiler constants were modified! (detected after .Call)"
            };
            return Err(crate::eval::EvalError::TypeError(message));
        }
        Ok(())
    }

    /// A failed check disables further checking for this session, as in
    /// GNU. Report a recoverable error instead of terminating the host.
    pub fn modified_constants(&mut self, check_all: bool) -> bool {
        let registry = &self.arena.constants;
        if !(registry.modified
            || check_all && registry.records.iter().any(|pool| !pool.unchanged(self)))
        {
            return false;
        }
        self.arena.constants = Registry {
            level: 0,
            modified: false,
            registrations: 0,
            records: Vec::new(),
            index: None,
        };
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gc::{RootSet, collect};
    use crate::object::BytecodeChunk;
    use crate::roots::{RootStack, RootTable};

    fn gc(heap: &mut Heap, roots: &[ValueId]) {
        collect(
            heap,
            &RootSet {
                stack: &RootStack::new(),
                table: &RootTable::new(),
                extra: roots,
            },
        );
    }

    fn code(heap: &mut Heap, item: ValueId) -> ValueId {
        heap.alloc(RObject::Bytecode(std::rc::Rc::new(BytecodeChunk {
            code: vec![],
            constants: vec![item, item],
        })))
    }

    #[test]
    fn env_lookup_controls_check_level() {
        assert_eq!(Registry::from_env_lookup(|_| None).level, 0);
        let level_four = |name: &str| (name == "R_CHECK_CONSTANTS").then(|| "4".to_owned());
        assert_eq!(Registry::from_env_lookup(level_four).level, 4);
        assert_eq!(
            Registry::from_env_lookup(|_| Some("not-a-number".to_owned())).level,
            0
        );
    }

    #[test]
    fn wire_reader_registers_each_nested_pool_with_independent_lifetime() {
        use crate::gnuser::{WireFormat, decode_rds, encode_rds};
        let mut heap = Heap::new();
        heap.arena.constants.level = 2;
        let mut names = crate::intern::SymbolInterner::new();
        let bytecode = |heap: &mut Heap, value| {
            heap.alloc(RObject::Bytecode(std::rc::Rc::new(BytecodeChunk {
                code: [12_i32, 16, 0, 1]
                    .into_iter()
                    .flat_map(i32::to_le_bytes)
                    .collect(),
                constants: vec![value],
            })))
        };
        let item = heap.alloc(RObject::Integer(vec![9]));
        let nested = bytecode(&mut heap, item);
        let outer = bytecode(&mut heap, nested);
        let wire = encode_rds(&heap, &names, outer, WireFormat::Xdr, 3, &|_| None);
        let (decoded, used) =
            decode_rds(&mut heap, &mut names, &wire, ValueId::NIL, &|_| None).unwrap();
        assert_eq!(used, wire.len());
        assert_eq!(heap.arena.constants.records.len(), 2);
        let first = |heap: &Heap, id| {
            let Some(RObject::Bytecode(chunk)) = heap.object(id) else {
                panic!()
            };
            chunk.constants[0]
        };
        let inner = first(&heap, decoded);
        let value = first(&heap, inner);
        gc(&mut heap, &[inner]);
        assert!(heap.object(decoded).is_none());
        assert_eq!(heap.arena.constants.records.len(), 1);
        assert!(!heap.modified_constants(true));
        *heap.object_mut(value).unwrap() = RObject::Integer(vec![10]);
        assert!(heap.modified_constants(true));
    }

    #[test]
    fn constants_detect_nested_changes_without_rooting_dead_code() {
        let mut heap = Heap::new();
        heap.arena.constants.level = 2;
        let leaf = heap.alloc(RObject::Real(vec![
            f64::from_bits(crate::object::NA_REAL_BITS),
            -0.0,
        ]));
        let cell = heap.alloc(RObject::Pairlist {
            car: leaf,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        if let Some(RObject::Pairlist { cdr, .. }) = heap.object_mut(cell) {
            *cdr = cell;
        }
        let object = code(&mut heap, cell);
        let before = heap.payload_bytes();
        heap.register_pool(object).unwrap();
        assert!(heap.payload_bytes() > before);
        assert_eq!(heap.arena.constants.records[0].originals.len(), 3);
        gc(&mut heap, &[object]);
        assert!(!heap.modified_constants(true));
        let Some(RObject::Real(values)) = heap.object_mut(leaf) else {
            panic!()
        };
        values[1] = 0.0;
        gc(&mut heap, &[object]);
        assert!(heap.modified_constants(false));
        assert!(!heap.modified_constants(true));
        assert_eq!(heap.payload_bytes(), before);
        gc(&mut heap, &[]);
        assert!(heap.object(cell).is_none());
    }

    #[test]
    fn weak_pool_checks_before_reclamation_and_releases_budget() {
        let mut heap = Heap::new();
        heap.arena.constants.level = 1;
        let original = heap.payload_bytes();
        let leaf = heap.alloc(RObject::Integer(vec![1]));
        let attr = heap.alloc(RObject::Raw(vec![42]));
        heap.get_mut(leaf).unwrap().attrib = attr;
        let object = code(&mut heap, leaf);
        heap.register_pool(object).unwrap();
        *heap.object_mut(attr).unwrap() = RObject::Raw(vec![43]);
        gc(&mut heap, &[object]);
        assert!(!heap.modified_constants(false));
        gc(&mut heap, &[]);
        assert!(heap.modified_constants(false));
        assert_eq!(heap.payload_bytes(), original);
        assert!(heap.object(object).is_none());
    }

    #[test]
    fn negative_level_duplicates_values_without_registering_or_forcing() {
        let mut heap = Heap::new();
        let mut names = crate::intern::SymbolInterner::new();
        let item = heap.alloc(RObject::Integer(vec![42, 7]));
        let lazy = heap.alloc(RObject::Promise {
            expr: item,
            env: ValueId::EMPTY_ENV,
            value: ValueId::UNBOUND,
        });
        let list = heap.alloc(RObject::List(vec![item, item, lazy]));
        let object = code(&mut heap, list);
        heap.arena.constants.level = 0;
        assert_eq!(heap.load_constant(&mut names, list).unwrap(), list);
        heap.arena.constants.level = -1;
        heap.register_pool(object).unwrap();
        assert!(heap.arena.constants.records.is_empty());
        let duplicate = heap.load_constant(&mut names, list).unwrap();
        assert_ne!(duplicate, list);
        let Some(RObject::List(items)) = heap.object(duplicate) else {
            panic!()
        };
        assert_ne!(items[0], item);
        assert_eq!(items[0], items[1]);
        assert_eq!(items[2], lazy);
        assert!(matches!(
            heap.object(lazy),
            Some(RObject::Promise {
                value: ValueId::UNBOUND,
                ..
            })
        ));
        let copy = items[0];
        *heap.object_mut(copy).unwrap() = RObject::Integer(vec![0, 7]);
        assert!(matches!(heap.object(item),Some(RObject::Integer(v)) if v==&[42,7]));
        heap.limits.memory_cap_bytes = Some(heap.payload_bytes());
        assert!(heap.load_constant(&mut names, list).is_err());
    }

    #[test]
    fn periodic_check_and_recovery_at_outer_evaluation() {
        let mut heap = Heap::new();
        let mut names = crate::intern::SymbolInterner::new();
        heap.arena.constants.level = 1;
        let value = heap.alloc(RObject::Integer(vec![1]));
        let object = code(&mut heap, value);
        heap.register_pool(object).unwrap();
        *heap.object_mut(value).unwrap() = RObject::Integer(vec![2]);
        heap.arena.constants.registrations = 998;
        let another = code(&mut heap, ValueId::NIL);
        heap.register_pool(another).unwrap();
        assert!(!heap.modified_constants(false));
        let last = code(&mut heap, ValueId::NIL);
        heap.register_pool(last).unwrap();
        let mut run = || crate::eval::eval(&mut heap, &mut names, value, ValueId::EMPTY_ENV);
        assert_eq!(
            run(),
            Err(crate::eval::EvalError::TypeError("compiler constants were modified!").into())
        );
        assert_eq!(run(), Ok(value));
        assert!(!heap.checking_constants());
    }

    #[test]
    fn dot_call_checks_from_level_four_and_releases_the_registry() {
        for level in 3..=5 {
            let mut heap = Heap::new();
            let mut names = crate::intern::SymbolInterner::new();
            heap.arena.constants.level = level;
            let value = heap.alloc(RObject::Integer(vec![1]));
            let object = code(&mut heap, value);
            heap.register_pool(object).unwrap();
            let fun = heap.alloc(RObject::Primitive(crate::primitive_ids::DOT_CALL));
            let args = heap.alloc(RObject::Pairlist {
                car: value,
                cdr: ValueId::NIL,
                tag: ValueId::NIL,
            });
            heap.eval.primitive_dispatcher = Some(|heap, _, _, args, _| {
                let Some(RObject::Pairlist { car, .. }) = heap.object(args) else {
                    panic!()
                };
                *heap.object_mut(*car).unwrap() = RObject::Integer(vec![2]);
                Ok(ValueId::NIL)
            });
            let result = crate::eval::call(
                &mut heap,
                &mut names,
                fun,
                args,
                ValueId::EMPTY_ENV,
                ValueId::NIL,
            );
            if level == 3 {
                assert_eq!(result, Ok(ValueId::NIL));
                gc(&mut heap, &[object]);
                assert!(heap.modified_constants(false));
            } else {
                let Err(crate::eval::RSignal::Error(err)) = result else {
                    panic!()
                };
                let crate::eval::EvalError::TypeError(message) = err.as_ref() else {
                    panic!()
                };
                assert!(message.contains(".Call"));
                assert_eq!(message.contains("session"), level == 5);
                assert!(!heap.checking_constants());
                assert!(!heap.modified_constants(true));
            }
        }
    }

    #[test]
    fn copy_budget_and_reference_identity() {
        let mut heap = Heap::new();
        let promise = heap.alloc(RObject::Promise {
            expr: ValueId::NIL,
            env: ValueId::EMPTY_ENV,
            value: ValueId::UNBOUND,
        });
        let object = code(&mut heap, promise);
        let baseline = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(baseline + 32);
        heap.arena.constants.level = 0;
        heap.register_pool(object).unwrap();
        heap.arena.constants.level = 1;
        assert!(heap.register_pool(object).is_none());
        assert_eq!(heap.payload_bytes(), baseline);
        assert!(heap.arena.constants.records.is_empty());
        heap.limits.memory_cap_bytes = None;
        heap.register_pool(object).unwrap();
        if let Some(RObject::Promise { value, .. }) = heap.object_mut(promise) {
            *value = ValueId::NIL;
        }
        assert!(!heap.modified_constants(true));
    }
}
