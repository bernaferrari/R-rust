#![forbid(unsafe_code)]
//! Typed object payloads and heap slot layout.

use crate::id::ValueId;
use crate::intern::{InternedStr, SymId};
use std::any::Any;
use std::collections::HashMap;
use std::rc::Rc;

/// Complex number payload matching R's `Rcomplex`.
/// The integer NA sentinel, matching GNU's `NA_INTEGER` exactly so both
/// representations agree bit-for-bit during the migration.
pub const NA_INTEGER: i32 = i32::MIN;

/// The real NA bit pattern, matching GNU's `NA_real` exactly. NA is a
/// NaN carrying payload 1954 in its low word, distinct from both NaN and
/// Inf. Arithmetic quiets the high NaN bits while preserving that payload,
/// exactly as GNU's FFT and arithmetic routines observe.
pub const NA_REAL_BITS: u64 = 0x7FF00000000007A2;

/// GNU's `R_IsNA` exactly: every NaN whose low payload word is 1954 is R's
/// missing real, whether it is the original signaling bit pattern or the
/// quieted payload arithmetic produces. The quiet bit and sign do not
/// participate in the test.
pub fn is_na_real(value: f64) -> bool {
    value.is_nan() && (value.to_bits() as u32) == (NA_REAL_BITS as u32)
}

/// GNU's `R_IsNaN` exactly: a NaN other than R's missing-value payload.
pub fn is_nan_real(value: f64) -> bool {
    value.is_nan() && !is_na_real(value)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RComplex {
    pub r: f64,
    pub i: f64,
}

pub use crate::primitive_ids::PrimitiveId;

/// GNU bytecode shared by closures and serialized promises. The decoder
/// stores opcode and operand words as little-endian i32 values. The imported
/// instruction decoder accepts only the subset it can lower, and the GC
/// traces the entire constant pool, including retained source expressions.
#[derive(Debug)]
pub struct BytecodeChunk {
    pub code: Vec<u8>,
    pub constants: Vec<ValueId>,
}

/// A connection keeps its identity across aliases, close and table slot reuse.
/// The concrete connection state belongs to the base library.
pub struct ConnectionIdentity {
    pub serial: u64,
    pub cell: Rc<dyn Any>,
}

/// A process-local resource with a portable symbol tag. Only the tag and
/// R attributes may cross a serialization boundary. Resource payloads must
/// not contain untraced heap references.
pub struct TaggedResource {
    pub tag: &'static str,
    pub payload: Box<dyn Any>,
}

/// Portable fields of an external pointer. Deserialization preserves the R
/// objects it references and, like GNU, never restores a process address.
#[derive(Clone, Copy, Debug)]
pub struct ExternalPointer {
    pub protected: ValueId,
    pub tag: ValueId,
}

/// One environment binding: the bound value plus the GNU binding metadata.
///
/// Binding flags live here — not on the value object — because locking and
/// active-binding status are properties of the binding cell, exactly as in
/// GNU R where they are header bits of the frame's pairlist cell.
#[derive(Debug, Clone, Copy)]
pub struct Binding {
    /// Omission belongs to this frame cell. Forcing the default frees the
    /// promise environment, while assigning a new value replaces this cell.
    pub omitted: bool,
    pub value: ValueId,
    pub locked: bool,
    pub active: bool,
}

impl Binding {
    pub fn plain(value: ValueId) -> Binding {
        Binding {
            omitted: false,
            value,
            locked: false,
            active: false,
        }
    }
}

/// The frame's insertion order is also its serialization and tracing order.
#[derive(Debug, Default, Clone)]
pub struct OrderedBindings {
    entries: Vec<(SymId, Binding)>,
    // Keep the table header out of small activation frames.
    positions: Option<Box<BindingIndex>>,
    // A missing bit rules out a linear search in a small activation.
    // Collisions and removed bindings only cause extra searches.
    present: u64,
}

#[derive(Debug, Clone)]
enum BindingIndex {
    Dense(Vec<usize>),
    Sparse(HashMap<SymId, usize>),
}

impl BindingIndex {
    const MISSING: usize = usize::MAX;

    fn new(entries: &[(SymId, Binding)]) -> Self {
        if let Some(largest) = entries.iter().map(|(symbol, _)| *symbol).max()
            && let Some(len) = Self::dense_len(largest, entries.len())
        {
            let mut positions = vec![Self::MISSING; len];
            for (position, (symbol, _)) in entries.iter().enumerate() {
                positions[symbol.0 as usize] = position;
            }
            Self::Dense(positions)
        } else {
            Self::sparse(entries)
        }
    }

    fn dense_len(symbol: SymId, frame_len: usize) -> Option<usize> {
        // Symbol IDs are sequential within a session, but a user frame can
        // bind any subset of them. Keep dense storage proportional to the frame.
        let len = (symbol.0 as usize).checked_add(1)?;
        (len <= frame_len.saturating_mul(4)).then_some(len)
    }

    fn sparse(entries: &[(SymId, Binding)]) -> Self {
        Self::Sparse(
            entries
                .iter()
                .enumerate()
                .map(|(position, (symbol, _))| (*symbol, position))
                .collect(),
        )
    }

    fn get(&self, sym: SymId) -> Option<usize> {
        match self {
            Self::Dense(positions) => positions
                .get(sym.0 as usize)
                .copied()
                .filter(|&position| position != Self::MISSING),
            Self::Sparse(positions) => positions.get(&sym).copied(),
        }
    }

    fn append(&mut self, sym: SymId, position: usize, entries: &[(SymId, Binding)]) {
        match self {
            Self::Dense(positions) => {
                if let Some(len) = Self::dense_len(sym, entries.len()) {
                    if len > positions.len() {
                        positions.resize(len, Self::MISSING);
                    }
                    positions[sym.0 as usize] = position;
                } else {
                    *self = Self::sparse(entries);
                }
            }
            Self::Sparse(positions) => {
                positions.insert(sym, position);
            }
        }
    }

    fn remove(&mut self, sym: SymId, position: usize, entries: &[(SymId, Binding)]) {
        match self {
            Self::Dense(positions) => {
                positions[sym.0 as usize] = Self::MISSING;
                for (offset, (sym, _)) in entries[position..].iter().enumerate() {
                    positions[sym.0 as usize] = position + offset;
                }
                if positions.len() > entries.len().saturating_mul(4) {
                    *self = Self::sparse(entries);
                }
            }
            Self::Sparse(positions) => {
                positions.remove(&sym);
                for (offset, (sym, _)) in entries[position..].iter().enumerate() {
                    positions.insert(*sym, position + offset);
                }
            }
        }
    }
}

impl OrderedBindings {
    const INDEX_THRESHOLD: usize = 32;

    pub fn as_slice(&self) -> &[(SymId, Binding)] {
        &self.entries
    }

    fn bit(sym: SymId) -> u64 {
        1u64.wrapping_shl(sym.0)
    }

    #[inline]
    fn position(&self, sym: SymId) -> Option<usize> {
        if self.present & Self::bit(sym) == 0 {
            return None;
        }
        match &self.positions {
            Some(positions) => positions.get(sym),
            None => self.entries.iter().position(|(key, _)| *key == sym),
        }
    }

    fn insert(&mut self, sym: SymId, binding: Binding) {
        if let Some(position) = self.position(sym) {
            self.entries[position].1 = binding;
            return;
        }

        let position = self.entries.len();
        self.present |= Self::bit(sym);
        self.entries.push((sym, binding));
        if let Some(positions) = &mut self.positions {
            positions.append(sym, position, &self.entries);
        } else if self.entries.len() == Self::INDEX_THRESHOLD {
            self.positions = Some(Box::new(BindingIndex::new(&self.entries)));
        }
    }

    fn remove(&mut self, sym: SymId) -> Option<Binding> {
        let position = self.position(sym)?;
        let (_, binding) = self.entries.remove(position);
        if let Some(positions) = &mut self.positions {
            positions.remove(sym, position, &self.entries);
        }
        Some(binding)
    }
}

/// One hash-frame mutation needed to reconstruct GNU's table enumeration
/// later. GNU's bucket order is a function of the string hash, insertion
/// order, chain prepending, deletion, and resize points; keeping the event
/// stream lets the enumeration path replay exactly that state machine with
/// the interner's strings available.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HashEvent {
    Insert(SymId),
    Remove(SymId),
}

/// A GNU-style hashed environment frame. Lookup uses the map, while the
/// bucket table mirrors envir.c's separate-chaining order incrementally so
/// repeated `env.profile()` and enumeration calls do not replay full history.
#[derive(Debug, Clone)]
struct GnuHashState {
    buckets: Vec<Vec<SymId>>,
    primary: usize,
    pending: Vec<HashEvent>,
}

#[derive(Debug, Clone)]
pub struct GnuHashFrame {
    map: HashMap<SymId, Binding>,
    initial_size: usize,
    state: std::cell::RefCell<GnuHashState>,
}

impl GnuHashFrame {
    const MIN_SIZE: usize = 29;

    pub fn new(size: usize) -> Self {
        Self {
            map: HashMap::new(),
            initial_size: if size == 0 {
                Self::MIN_SIZE
            } else {
                size.max(5)
            },
            state: std::cell::RefCell::new(GnuHashState {
                buckets: Vec::new(),
                primary: 0,
                pending: Vec::new(),
            }),
        }
    }

    /// The Dragon-Book PJW string hash used by GNU's R_Newhashpjw. The
    /// high nibble is always cleared by the xor fold, so the signed C int
    /// implementation and this u32 implementation agree on the positive residues.
    fn hash_name(name: &str) -> u32 {
        let mut h = 0u32;
        for byte in name.as_bytes() {
            h = h.wrapping_shl(4).wrapping_add(u32::from(*byte));
            let g = h & 0xf000_0000;
            if g != 0 {
                h ^= g >> 24;
                h ^= g;
            }
        }
        h
    }

    fn insert_simulated(
        buckets: &mut [Vec<SymId>],
        primary: &mut usize,
        sym: SymId,
        interner: &crate::intern::SymbolInterner,
    ) {
        let index = (Self::hash_name(interner.symbol_name(sym)) as usize) % buckets.len();
        if buckets[index].contains(&sym) {
            return;
        }
        if buckets[index].is_empty() {
            *primary += 1;
        }
        buckets[index].insert(0, sym);
    }

    fn resize_simulated(
        buckets: &mut Vec<Vec<SymId>>,
        primary: &mut usize,
        interner: &crate::intern::SymbolInterner,
    ) {
        let new_len = 1 + (buckets.len() as f64 * 1.2) as usize;
        let old = std::mem::replace(buckets, vec![Vec::new(); new_len]);
        *primary = 0;
        for chain in old {
            for sym in chain {
                Self::insert_simulated(buckets, primary, sym, interner);
            }
        }
    }

    fn flush_pending(
        &self,
        interner: &crate::intern::SymbolInterner,
    ) -> std::cell::Ref<'_, GnuHashState> {
        {
            let mut state = self.state.borrow_mut();
            if state.buckets.is_empty() {
                state.buckets = vec![Vec::new(); self.initial_size];
            }
            if !state.pending.is_empty() {
                let GnuHashState {
                    buckets,
                    primary,
                    pending,
                } = &mut *state;
                for event in pending.drain(..) {
                    match event {
                        HashEvent::Insert(sym) => {
                            let index = (Self::hash_name(interner.symbol_name(sym)) as usize)
                                % buckets.len();
                            if !buckets[index].contains(&sym) {
                                // envir.c's R_HashSet increments HASHPRI for every
                                // distinct newly inserted symbol, including collision
                                // chain entries: its chain cursor is NULL after the
                                // unsuccessful search, so the intended "primary slot"
                                // test fires for collisions too. Resize rehashing uses
                                // the corrected empty-bucket test. This asymmetry is
                                // observable and therefore part of the oracle behavior.
                                *primary += 1;
                                buckets[index].insert(0, sym);
                            }
                            if (*primary as f64) > buckets.len() as f64 * 0.85 {
                                Self::resize_simulated(buckets, primary, interner);
                            }
                        }
                        HashEvent::Remove(sym) => {
                            let index = (Self::hash_name(interner.symbol_name(sym)) as usize)
                                % buckets.len();
                            if let Some(position) =
                                buckets[index].iter().position(|entry| *entry == sym)
                            {
                                buckets[index].remove(position);
                                if buckets[index].is_empty() {
                                    *primary = primary.saturating_sub(1);
                                }
                            }
                        }
                    }
                }
            }
        }
        self.state.borrow()
    }

    /// Flush pending mutations into GNU's hash-table bucket chains and return
    /// `(size, nchains, counts)` matching `base::env.profile()`.
    pub fn gnu_profile(&self, interner: &crate::intern::SymbolInterner) -> (i32, i32, Vec<i32>) {
        let state = self.flush_pending(interner);
        let size = state.buckets.len() as i32;
        let mut nchains = 0i32;
        let mut counts = Vec::with_capacity(state.buckets.len());
        for chain in &state.buckets {
            let len = chain.len() as i32;
            if len > 0 {
                nchains += 1;
            }
            counts.push(len);
        }
        (size, nchains, counts)
    }

    /// Flush pending mutations and enumerate surviving bindings in GNU bucket
    /// order matching HashTableNames/Values.
    pub fn gnu_entries(&self, interner: &crate::intern::SymbolInterner) -> Vec<(SymId, Binding)> {
        let state = self.flush_pending(interner);
        state
            .buckets
            .iter()
            .flat_map(|chain| chain.iter().copied())
            .filter_map(|sym| self.map.get(&sym).map(|binding| (sym, *binding)))
            .collect()
    }

    pub fn get(&self, sym: SymId) -> Option<Binding> {
        self.map.get(&sym).copied()
    }

    pub fn get_mut(&mut self, sym: SymId) -> Option<&mut Binding> {
        self.map.get_mut(&sym)
    }

    pub fn insert(&mut self, sym: SymId, binding: Binding) {
        let existed = self.map.contains_key(&sym);
        self.map.insert(sym, binding);
        if !existed {
            self.state.get_mut().pending.push(HashEvent::Insert(sym));
        }
    }

    pub fn remove(&mut self, sym: SymId) -> Option<Binding> {
        let removed = self.map.remove(&sym);
        if removed.is_some() {
            self.state.get_mut().pending.push(HashEvent::Remove(sym));
        }
        removed
    }

    fn estimated_bytes(&self) -> usize {
        let state = self.state.borrow();
        let map_bytes = self.map.capacity() * size_of::<(SymId, Binding)>();
        let pending_bytes = state.pending.capacity() * size_of::<HashEvent>();
        let bucket_bytes = state.buckets.capacity() * size_of::<Vec<SymId>>()
            + state
                .buckets
                .iter()
                .map(|chain| chain.capacity() * size_of::<SymId>())
                .sum::<usize>();
        map_bytes
            .saturating_add(pending_bytes)
            .saturating_add(bucket_bytes)
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut Binding> {
        self.map.values_mut()
    }

    pub fn values(&self) -> impl Iterator<Item = &Binding> {
        self.map.values()
    }

    /// Order-independent binding access for traversal paths that sort or
    /// merely copy bindings. Enumeration-visible ordering must use
    /// [`Self::gnu_entries`], never this map order.
    pub fn entries(&self) -> impl Iterator<Item = (SymId, Binding)> + '_ {
        self.map.iter().map(|(sym, binding)| (*sym, *binding))
    }
}

/// Environment frames keep association-list order unless explicitly hashed.
#[derive(Debug, Default, Clone)]
pub enum EnvFrame {
    #[default]
    Empty,
    Single((SymId, Binding)),
    List(Box<OrderedBindings>),
    Hash(Box<GnuHashFrame>),
}

impl EnvFrame {
    /// Ordered frame entries, including the inline single-binding case.
    pub fn ordered_bindings(&self) -> Option<&[(SymId, Binding)]> {
        match self {
            EnvFrame::Empty => Some(&[]),
            EnvFrame::Single(entry) => Some(std::slice::from_ref(entry)),
            EnvFrame::List(bindings) => Some(bindings.as_slice()),
            EnvFrame::Hash(_) => None,
        }
    }

    /// Lock every binding in the frame — lockEnvironment(bindings=TRUE).
    pub fn lock_all(&mut self) {
        match self {
            EnvFrame::Empty => {}
            EnvFrame::Single((_, binding)) => binding.locked = true,
            EnvFrame::List(bindings) => {
                for (_, binding) in &mut bindings.entries {
                    binding.locked = true;
                }
            }
            EnvFrame::Hash(map) => {
                for binding in map.values_mut() {
                    binding.locked = true;
                }
            }
        }
    }

    pub fn get(&self, sym: SymId) -> Option<ValueId> {
        self.get_binding(sym).map(|binding| binding.value)
    }

    /// Full binding lookup including lock/active metadata — what GNU
    /// environment semantics actually dispatch on.
    pub fn get_binding(&self, sym: SymId) -> Option<Binding> {
        match self {
            EnvFrame::Single((name, binding)) if *name == sym => Some(*binding),
            EnvFrame::Empty | EnvFrame::Single(_) => None,
            EnvFrame::List(bindings) => {
                let position = bindings.position(sym)?;
                Some(bindings.entries[position].1)
            }
            EnvFrame::Hash(map) => map.get(sym),
        }
    }

    pub(crate) fn get_binding_mut(&mut self, sym: SymId) -> Option<&mut Binding> {
        match self {
            EnvFrame::Single((name, binding)) => (*name == sym).then_some(binding),
            EnvFrame::Empty => None,
            EnvFrame::List(bindings) => {
                let position = bindings.position(sym)?;
                Some(&mut bindings.entries[position].1)
            }
            EnvFrame::Hash(map) => map.get_mut(sym),
        }
    }

    pub fn insert(&mut self, sym: SymId, value: ValueId) {
        self.insert_binding(sym, Binding::plain(value));
    }

    pub fn insert_binding(&mut self, sym: SymId, binding: Binding) {
        match self {
            EnvFrame::Empty => *self = EnvFrame::Single((sym, binding)),
            EnvFrame::Single((name, current)) if *name == sym => *current = binding,
            EnvFrame::Single(entry) => {
                *self = EnvFrame::List(Box::new(OrderedBindings {
                    present: OrderedBindings::bit(entry.0) | OrderedBindings::bit(sym),
                    entries: vec![*entry, (sym, binding)],
                    positions: None,
                }));
            }
            EnvFrame::List(bindings) => bindings.insert(sym, binding),
            EnvFrame::Hash(map) => {
                map.insert(sym, binding);
            }
        }
    }

    pub fn remove(&mut self, sym: SymId) -> Option<ValueId> {
        self.remove_binding(sym).map(|binding| binding.value)
    }

    pub fn remove_binding(&mut self, sym: SymId) -> Option<Binding> {
        match self {
            EnvFrame::Single((name, binding)) if *name == sym => {
                let binding = *binding;
                *self = EnvFrame::Empty;
                Some(binding)
            }
            EnvFrame::Empty | EnvFrame::Single(_) => None,
            EnvFrame::List(bindings) => bindings.remove(sym),
            EnvFrame::Hash(map) => map.remove(sym),
        }
    }

    /// Exclude a binding by name, preserving aliases of its current value.
    pub(crate) fn trace_except(&self, excluded: SymId, out: &mut Vec<ValueId>) {
        let include =
            |(name, binding): (SymId, Binding)| (name != excluded).then_some(binding.value);
        match self {
            Self::Hash(map) => out.extend(map.entries().filter_map(include)),
            Self::List(bindings) => {
                out.extend(bindings.as_slice().iter().copied().filter_map(include))
            }
            Self::Single(entry) => out.extend(include(*entry)),
            Self::Empty => {}
        }
    }

    /// Estimate heap storage owned outside the `Slot` array itself.
    pub(crate) fn estimated_bytes(&self) -> usize {
        match self {
            EnvFrame::Empty | EnvFrame::Single(_) => 0,
            EnvFrame::List(bindings) => {
                let entries = bindings.entries.capacity() * size_of::<(SymId, Binding)>();
                let index = match bindings.positions.as_deref() {
                    Some(BindingIndex::Dense(v)) => v.capacity() * size_of::<usize>(),
                    Some(BindingIndex::Sparse(m)) => m.capacity() * size_of::<(SymId, usize)>(),
                    None => 0,
                };
                size_of::<OrderedBindings>()
                    .saturating_add(entries)
                    .saturating_add(index)
            }
            EnvFrame::Hash(map) => size_of::<GnuHashFrame>().saturating_add(map.estimated_bytes()),
        }
    }

    /// Collect every binding edge for GC tracing.
    pub fn trace_edges(&self, out: &mut Vec<ValueId>) {
        match self {
            EnvFrame::Empty => {}
            EnvFrame::Single((_, binding)) => out.push(binding.value),
            EnvFrame::List(bindings) => {
                out.extend(bindings.as_slice().iter().map(|(_, binding)| binding.value));
            }
            EnvFrame::Hash(map) => out.extend(map.values().map(|binding| binding.value)),
        }
    }
}

/// The vector element type an ALTREP provider logically represents.
///
/// GNU implements alternative representations for several vector types. The
/// migration slice names the three scalar shapes the core machinery can read
/// honestly today; logical and integer vectors intentionally share the i32
/// element accessor because that is exactly how both dense payloads are laid
/// out. `Unknown` is the conservative default for providers outside that
/// surface: the heap must not guess a dense representation for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AltrepLogicalType {
    Logical,
    Integer,
    Real,
    Unknown,
}

/// Provider trait for ALTREP-style lazy/alternative vector representations.
///
/// Implementations supply materialized element access without the vector ever
/// necessarily existing as contiguous plain data. All element indexes are
/// zero-based exactly as Rust slices are; returning `None` means either an
/// out-of-range index or an element type the provider cannot honestly answer.
pub trait AltrepProvider: std::fmt::Debug {
    /// Vector length in elements.
    fn len(&self) -> usize;
    /// Zero-length exactly as len reports — the lint-paired convenience.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// The vector type this provider presents to R consumers. The default is
    /// deliberately useless rather than permissive: a provider that does not
    /// declare its type cannot be materialized or read through accidentally.
    fn logical_type(&self) -> AltrepLogicalType {
        AltrepLogicalType::Unknown
    }
    /// A validated compact integer range, for consumers that can avoid
    /// a full expansion even when its length exceeds the session budget.
    fn compact_integer_sequence(&self) -> Option<&crate::altrep::CompactSeq> {
        None
    }
    /// A real-valued widening of a validated integer sequence.
    fn compact_real_sequence(&self) -> Option<&crate::altrep::CompactSeq> {
        None
    }
    /// Read one i32 element. Integer providers implement this directly;
    /// logical providers use the same accessor because LGLSXP and INTSXP share
    /// GNU's element width and NA sentinel.
    fn elt_int(&self, index: usize) -> Option<i32> {
        let _ = index;
        None
    }
    /// Read one f64 element of a real-valued provider.
    fn elt_real(&self, index: usize) -> Option<f64> {
        let _ = index;
        None
    }
    /// Produce a dense plain-vector snapshot of this representation. This is
    /// a pure read of the provider — heap expansion is the heap's separate
    /// in-place operation — so immutable consumers such as printing and
    /// serialization can use the same honest representation without mutating
    /// the object graph.
    ///
    /// The default implementation is the canonical slow path: iterate the
    /// typed element accessors. Providers with a bulk representation may
    /// override it, but the result must agree with `len` and `logical_type`;
    /// the heap validates both before accepting expansion.
    fn materialize(&self) -> Option<RObject> {
        let len = self.len();
        match self.logical_type() {
            AltrepLogicalType::Logical => (0..len)
                .map(|index| self.elt_int(index))
                .collect::<Option<Vec<i32>>>()
                .map(RObject::Logical),
            AltrepLogicalType::Integer => (0..len)
                .map(|index| self.elt_int(index))
                .collect::<Option<Vec<i32>>>()
                .map(RObject::Integer),
            AltrepLogicalType::Real => (0..len)
                .map(|index| self.elt_real(index))
                .collect::<Option<Vec<f64>>>()
                .map(RObject::Real),
            AltrepLogicalType::Unknown => None,
        }
    }
    /// Providers may hold edges to other heap objects (e.g. closure-backed
    /// lazy sequences); the GC traces them through this hook.
    fn trace_edges(&self, _out: &mut Vec<ValueId>) {}
}

/// Typed object payload — the pure-Rust replacement for the union inside
/// `SEXPREC`. Every variant is plain safe Rust data.
#[derive(Debug, Clone)]
pub enum RObject {
    Nil,
    Symbol {
        name: SymId,
        value: ValueId,
        internal: ValueId,
    },
    Pairlist {
        car: ValueId,
        cdr: ValueId,
        tag: ValueId,
    },
    Language {
        car: ValueId,
        cdr: ValueId,
        tag: ValueId,
    },
    Closure {
        formals: ValueId,
        body: ValueId,
        env: ValueId,
    },
    Environment {
        frame: EnvFrame,
        enclos: ValueId,
    },
    Promise {
        expr: ValueId,
        env: ValueId,
        value: ValueId,
    },
    Primitive(PrimitiveId),
    Logical(Vec<i32>),
    Integer(Vec<i32>),
    Real(Vec<f64>),
    Complex(Vec<RComplex>),
    String(Vec<InternedStr>),
    Raw(Vec<u8>),
    List(Vec<ValueId>),
    Expression(Vec<ValueId>),
    Bytecode(Rc<BytecodeChunk>),
    Altrep(Rc<dyn AltrepProvider>),
    External(Rc<dyn Any>),
    WeakRef {
        key: ValueId,
        value: ValueId,
        finalizer: ValueId,
        on_exit: bool,
    },
    S4Object,
}

impl RObject {
    /// Append every direct heap edge of this object to `out` — the single
    /// exhaustive traversal the garbage collector relies on.
    pub fn trace_edges(&self, out: &mut Vec<ValueId>) {
        match self {
            RObject::Nil | RObject::Primitive(_) | RObject::S4Object => {}
            RObject::Symbol {
                value, internal, ..
            } => {
                if !value.is_sentinel() {
                    out.push(*value);
                }
                if !internal.is_sentinel() {
                    out.push(*internal);
                }
            }
            RObject::Pairlist { car, cdr, tag } | RObject::Language { car, cdr, tag } => {
                out.extend_from_slice(&[*car, *cdr, *tag]);
            }
            RObject::Closure { formals, body, env } => {
                out.extend_from_slice(&[*formals, *body, *env]);
            }
            RObject::Environment { frame, enclos } => {
                frame.trace_edges(out);
                out.push(*enclos);
            }
            RObject::Promise { expr, env, value } => {
                out.extend_from_slice(&[*expr, *env, *value]);
            }
            RObject::Logical(_)
            | RObject::Integer(_)
            | RObject::Real(_)
            | RObject::Complex(_)
            | RObject::String(_)
            | RObject::Raw(_) => {}
            RObject::List(items) | RObject::Expression(items) => {
                out.extend(items.iter().copied());
            }
            RObject::Bytecode(chunk) => {
                out.extend(chunk.constants.iter().copied());
            }
            RObject::Altrep(provider) => provider.trace_edges(out),
            RObject::External(payload) => {
                if let Some(pointer) = payload.downcast_ref::<ExternalPointer>() {
                    out.extend([pointer.protected, pointer.tag]);
                }
            }
            RObject::WeakRef {
                key,
                value,
                finalizer,
                ..
            } => {
                // Weak references trace their finalizer strongly but key/value
                // weakly: the collector handles them in a dedicated pass.
                out.push(*finalizer);
                let _ = key;
                let _ = value;
            }
        }
    }
}

/// Per-object flag bits packed into two bytes alongside `named` so every heap
/// slot keeps a compact header.
#[derive(Clone, Copy, Debug, Default)]
pub struct ObjectFlags {
    pub named: u8,
    bits: u8,
}

impl ObjectFlags {
    const DOTS: u8 = 1 << 0;
    const S4: u8 = 1 << 1;
    // Decode-staging flags only between `gnuser/decode_compound.rs` and
    // `gnuser/decode.rs`; live binding flags live on `Binding`.
    const ACTIVE_BINDING: u8 = 1 << 2;
    const LOCKED_BINDING: u8 = 1 << 3;
    const OMITTED_BINDING: u8 = 1 << 4;
    const PROMISE_INTERRUPTED: u8 = 1 << 5;
    const ENV_LOCKED: u8 = 1 << 6;
    const COMPACT_INT_SEQ: u8 = 1 << 7;

    #[inline]
    fn get_bit(self, mask: u8) -> bool {
        self.bits & mask != 0
    }

    #[inline]
    fn set_bit(&mut self, mask: u8, value: bool) {
        if value {
            self.bits |= mask;
        } else {
            self.bits &= !mask;
        }
    }

    /// The head of a captured `...` chain has GNU type DOTSXP. Its tail and
    /// the argument lists built when forwarding remain ordinary cons cells.
    #[inline]
    pub fn dots(self) -> bool {
        self.get_bit(Self::DOTS)
    }
    #[inline]
    pub fn set_dots(&mut self, value: bool) {
        self.set_bit(Self::DOTS, value);
    }

    #[inline]
    pub fn s4(self) -> bool {
        self.get_bit(Self::S4)
    }
    #[inline]
    pub fn set_s4(&mut self, value: bool) {
        self.set_bit(Self::S4, value);
    }

    #[inline]
    pub fn active_binding(self) -> bool {
        self.get_bit(Self::ACTIVE_BINDING)
    }
    #[inline]
    pub fn set_active_binding(&mut self, value: bool) {
        self.set_bit(Self::ACTIVE_BINDING, value);
    }

    #[inline]
    pub fn locked_binding(self) -> bool {
        self.get_bit(Self::LOCKED_BINDING)
    }
    #[inline]
    pub fn set_locked_binding(&mut self, value: bool) {
        self.set_bit(Self::LOCKED_BINDING, value);
    }

    /// GNU gp field for a decoded frame cell before binding installation.
    #[inline]
    pub fn omitted_binding(self) -> bool {
        self.get_bit(Self::OMITTED_BINDING)
    }
    #[inline]
    pub fn set_omitted_binding(&mut self, value: bool) {
        self.set_bit(Self::OMITTED_BINDING, value);
    }

    /// PRSEEN == 2 for promises that unwound before obtaining a value.
    #[inline]
    pub fn promise_interrupted(self) -> bool {
        self.get_bit(Self::PROMISE_INTERRUPTED)
    }
    #[inline]
    pub fn set_promise_interrupted(&mut self, value: bool) {
        self.set_bit(Self::PROMISE_INTERRUPTED, value);
    }

    /// Environment lock — GNU's `LOCKED_ENVIRONMENT` header bit. Meaningful
    /// only on `RObject::Environment`; namespace integrity depends on it.
    #[inline]
    pub fn env_locked(self) -> bool {
        self.get_bit(Self::ENV_LOCKED)
    }
    #[inline]
    pub fn set_env_locked(&mut self, value: bool) {
        self.set_bit(Self::ENV_LOCKED, value);
    }

    /// Set only for untouched GNU compact integer ranges or their exact
    /// widening. An ordinary vector with the same elements serializes differently.
    #[inline]
    pub(crate) fn compact_integer_sequence(self) -> bool {
        self.get_bit(Self::COMPACT_INT_SEQ)
    }
    #[inline]
    pub(crate) fn set_compact_integer_sequence(&mut self, value: bool) {
        self.set_bit(Self::COMPACT_INT_SEQ, value);
    }
}

/// One heap slot: generation, object flags, attribute edge, and payload.
#[derive(Debug)]
pub struct Slot {
    pub generation: u32,
    pub flags: ObjectFlags,
    pub attrib: ValueId,
    pub body: RObject,
}

impl Slot {
    pub fn new(generation: u32, body: RObject) -> Slot {
        Slot {
            generation,
            flags: ObjectFlags::default(),
            attrib: ValueId::NIL,
            body,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heap::Heap;
    use crate::intern::SymbolInterner;
    use crate::prim::copy_with_attrib;

    #[test]
    fn ordered_index_handles_a_sparse_symbol_without_reordering() {
        let mut bindings = OrderedBindings::default();
        for index in 0..64 {
            bindings.insert(SymId(index), Binding::plain(ValueId::new(index, 1)));
        }
        assert!(matches!(
            bindings.positions.as_deref(),
            Some(BindingIndex::Dense(_))
        ));
        assert_eq!(bindings.position(SymId(32)), Some(32));
        bindings.remove(SymId(32)).unwrap();
        assert_eq!(bindings.position(SymId(33)), Some(32));

        let sparse = SymId(u32::MAX);
        bindings.insert(sparse, Binding::plain(ValueId::NIL));
        assert!(matches!(
            bindings.positions.as_deref(),
            Some(BindingIndex::Sparse(_))
        ));
        assert_eq!(bindings.position(sparse), Some(63));

        bindings.insert(SymId(32), Binding::plain(ValueId::NIL));
        assert_eq!(bindings.position(SymId(32)), Some(64));
        let symbols: Vec<_> = bindings
            .as_slice()
            .iter()
            .map(|(symbol, _)| *symbol)
            .collect();
        let expected: Vec<_> = (0..64)
            .filter(|&index| index != 32)
            .map(SymId)
            .chain([sparse, SymId(32)])
            .collect();
        assert_eq!(symbols, expected);
    }

    fn copy_with_test_attr(
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        target: ValueId,
    ) -> ValueId {
        let attr_value = heap.alloc(RObject::Integer(vec![1]));
        copy_with_attrib(heap, interner, target, "test", attr_value)
            .expect("copying the object with an attribute must not panic or fail")
    }

    #[test]
    fn copy_with_attrib_clones_s4_objects() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let target = heap.alloc(RObject::S4Object);

        let copy = copy_with_test_attr(&mut heap, &mut interner, target);

        assert_ne!(copy, target);
        assert!(matches!(heap.object(copy), Some(RObject::S4Object)));
        assert_ne!(heap.get(copy).expect("copy slot").attrib, ValueId::NIL);
    }

    #[test]
    fn copy_with_attrib_clones_weakref_fields() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let key = heap.alloc(RObject::Integer(vec![1]));
        let value = heap.alloc(RObject::Integer(vec![2]));
        let finalizer = heap.alloc(RObject::Integer(vec![3]));
        let target = heap.alloc(RObject::WeakRef {
            key,
            value,
            finalizer,
            on_exit: true,
        });

        let copy = copy_with_test_attr(&mut heap, &mut interner, target);

        match heap.object(copy) {
            Some(RObject::WeakRef {
                key: copied_key,
                value: copied_value,
                finalizer: copied_finalizer,
                on_exit,
            }) => {
                assert_eq!(*copied_key, key);
                assert_eq!(*copied_value, value);
                assert_eq!(*copied_finalizer, finalizer);
                assert!(*on_exit);
            }
            other => panic!("expected weakref copy, got {other:?}"),
        }
    }

    #[test]
    fn copy_with_attrib_shares_bytecode_and_traces_constants() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let value = heap.alloc(RObject::Integer(vec![42]));
        let chunk = Rc::new(BytecodeChunk {
            code: [12_i32, 16, 1, 1]
                .into_iter()
                .flat_map(i32::to_le_bytes)
                .collect(),
            constants: vec![ValueId::NIL, value],
        });
        let original = heap.alloc(RObject::Bytecode(chunk.clone()));
        let copy = copy_with_test_attr(&mut heap, &mut interner, original);
        assert_ne!(copy, original);
        let Some(RObject::Bytecode(copied)) = heap.object(copy) else {
            panic!("expected a bytecode copy");
        };
        assert!(Rc::ptr_eq(copied, &chunk));
        let mut edges = Vec::new();
        heap.object(copy).unwrap().trace_edges(&mut edges);
        assert!(edges.contains(&value));
    }

    #[test]
    fn copy_with_attrib_shares_altrep_provider() {
        #[derive(Debug)]
        struct EmptyProvider;
        impl AltrepProvider for EmptyProvider {
            fn len(&self) -> usize {
                0
            }
        }

        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let provider: Rc<dyn AltrepProvider> = Rc::new(EmptyProvider);
        let target = heap.alloc(RObject::Altrep(provider.clone()));

        let copy = copy_with_test_attr(&mut heap, &mut interner, target);

        match heap.object(copy) {
            Some(RObject::Altrep(copied)) => {
                assert!(Rc::ptr_eq(copied, &provider));
            }
            other => panic!("expected altrep copy, got {other:?}"),
        }
    }

    #[test]
    fn core_value_and_slot_sizes_stay_compact() {
        eprintln!(
            "ValueId={} Binding={} EnvFrame={} RObject={} ObjectFlags={} Slot={} EvalError={} RSignal={} EvalResult={}",
            std::mem::size_of::<ValueId>(),
            std::mem::size_of::<Binding>(),
            std::mem::size_of::<EnvFrame>(),
            std::mem::size_of::<RObject>(),
            std::mem::size_of::<ObjectFlags>(),
            std::mem::size_of::<Slot>(),
            std::mem::size_of::<crate::eval::EvalError>(),
            std::mem::size_of::<crate::eval::RSignal>(),
            std::mem::size_of::<crate::eval::EvalResult>(),
        );
        assert_eq!(std::mem::size_of::<ValueId>(), 8);
        assert_eq!(std::mem::size_of::<ObjectFlags>(), 2);
        assert!(
            std::mem::size_of::<EnvFrame>() <= 16,
            "EnvFrame={}",
            std::mem::size_of::<EnvFrame>()
        );
        assert!(
            std::mem::size_of::<RObject>() <= 32,
            "RObject={}",
            std::mem::size_of::<RObject>()
        );
        assert!(
            std::mem::size_of::<Slot>() <= 48,
            "Slot={}",
            std::mem::size_of::<Slot>()
        );
        assert!(
            std::mem::size_of::<crate::eval::RSignal>() <= 24,
            "RSignal={}",
            std::mem::size_of::<crate::eval::RSignal>()
        );
        assert!(
            std::mem::size_of::<crate::eval::EvalResult>() <= 24,
            "EvalResult={}",
            std::mem::size_of::<crate::eval::EvalResult>()
        );
    }
}
