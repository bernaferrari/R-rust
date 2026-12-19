//! Encoder helpers for bytecode constant pools, symbols, strings, and
//! environments.

use super::encode::{Access, RefKey, Writer};
use super::wire::{char_levs, gnu_typeof_value};
use super::{
    ACTIVE_BINDING_LEVS, ATTRLANGSXP, ATTRLISTSXP, BCODESXP, BCREPDEF, BCREPREF, BINDING_LOCK_LEVS,
    CHARSXP, ENVSXP, HAS_TAG_BIT, INTSXP, LANGSXP, LISTSXP, NAMESPACESXP, NILVALUE_SXP, PACKAGESXP,
    SYMSXP, package_label,
};
use crate::heap::Heap;
use crate::id::ValueId;
use crate::intern::{EncMark, InternedStr, SymId};
use crate::object::{Binding, BytecodeChunk, EnvFrame, RObject};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

impl<'h, 'i> Writer<'h, 'i> {
    /// Write one BCODESXP payload exactly as GNU's WriteBC: the repeat-table
    /// size first, then the decoded integer opcode vector and constants.
    /// Repeated language/pairlist cells receive BCREPDEF/BCREPREF tokens in
    /// the constants grammar instead of expanding duplicate subgraphs.
    pub(super) fn write_bc(&mut self, chunk: &Rc<BytecodeChunk>) {
        let repeated = scan_bc_repeated_cells(&self.heap, chunk);
        let mut indexes = HashMap::new();
        let mut next_index = 0i32;
        self.buffer.out_int((repeated.len() + 1) as i32);
        self.write_bc1(chunk, &repeated, &mut indexes, &mut next_index);
    }

    fn write_bc1(
        &mut self,
        chunk: &Rc<BytecodeChunk>,
        repeated: &HashSet<ValueId>,
        indexes: &mut HashMap<ValueId, i32>,
        next_index: &mut i32,
    ) {
        // The serialized instruction stream is GNU's decoded integer vector,
        // never the host's threaded-code pointers. The pure representation
        // stores those decoded i32 words in little-endian bytes.
        self.buffer.out_int(INTSXP as i32);
        let words = chunk.code.len() / 4;
        self.buffer.write_length(words);
        for word in chunk.code.as_chunks::<4>().0 {
            self.buffer.out_int(i32::from_le_bytes(*word));
        }
        self.buffer.out_int(chunk.constants.len() as i32);
        let constants = chunk.constants.clone();
        for constant in constants {
            match self.heap.object(constant) {
                Some(RObject::Bytecode(nested)) => {
                    self.buffer.out_int(BCODESXP as i32);
                    let nested = nested.clone();
                    self.write_bc1(&nested, repeated, indexes, next_index);
                }
                Some(RObject::Language { .. }) | Some(RObject::Pairlist { .. }) => {
                    self.write_bc_lang(constant, repeated, indexes, next_index);
                }
                other => {
                    self.buffer.out_int(gnu_typeof_value(other) as i32);
                    self.write_item(constant);
                }
            }
        }
    }

    fn write_bc_lang(
        &mut self,
        value: ValueId,
        repeated: &HashSet<ValueId>,
        indexes: &mut HashMap<ValueId, i32>,
        next_index: &mut i32,
    ) {
        let Some(slot) = self.heap.get(value) else {
            self.buffer.out_int(0);
            self.write_item(value);
            return;
        };
        let (is_language, car, cdr, tag) = match &slot.body {
            RObject::Language { car, cdr, tag } => (true, *car, *cdr, *tag),
            RObject::Pairlist { car, cdr, tag } => (false, *car, *cdr, *tag),
            _ => {
                self.buffer.out_int(0);
                self.write_item(value);
                return;
            }
        };
        if repeated.contains(&value) {
            if let Some(index) = indexes.get(&value) {
                self.buffer.out_int(BCREPREF as i32);
                self.buffer.out_int(*index);
                return;
            }
            let index = *next_index;
            *next_index += 1;
            indexes.insert(value, index);
            self.buffer.out_int(BCREPDEF as i32);
            self.buffer.out_int(index);
        }
        let attrib = slot.attrib;
        let hasattr = attrib != ValueId::NIL;
        let type_num = match (is_language, hasattr) {
            (true, true) => ATTRLANGSXP,
            (false, true) => ATTRLISTSXP,
            (true, false) => LANGSXP,
            (false, false) => LISTSXP,
        };
        self.buffer.out_int(type_num as i32);
        if hasattr {
            self.write_item(attrib);
        }
        self.write_item(tag);
        self.write_bc_lang(car, repeated, indexes, next_index);
        self.write_bc_lang(cdr, repeated, indexes, next_index);
    }

    /// Persistent and namespace string vectors exactly as GNU's OutStringVec:
    /// the zero names placeholder, element count, then each CHARSXP as a full
    /// stream item.
    pub(super) fn write_string_vec(&mut self, values: &[String]) {
        self.buffer.out_int(0);
        self.buffer.write_length(values.len());
        for value in values {
            self.write_charsxp(value.as_bytes(), EncMark::Utf8);
        }
    }

    /// Write a symbol through the reference table: first occurrence in
    /// full, repeats as packed indices exactly as GNU arranges.
    pub(super) fn write_sym_item(&mut self, name: SymId) {
        self.write_symbol_rc(self.interner.shared_symbol_name(name));
    }

    pub(super) fn write_symbol_name(&mut self, name: &str) {
        self.write_symbol_rc(Rc::from(name));
    }

    fn write_symbol_rc(&mut self, name: Rc<str>) {
        let key = RefKey::Sym(name.clone());
        if let Some(idx) = self.ref_lookup(&key) {
            self.out_ref_index(idx);
            return;
        }
        self.ref_register(key);
        self.buffer.out_int(SYMSXP as i32);
        // Symbol printnames are valid UTF-8 by construction — non-ASCII
        // content carries the UTF-8 bit exactly as GNU's UTF-8-native
        // printname marking arranges.
        self.write_charsxp(name.as_bytes(), EncMark::Utf8);
    }

    /// One character-content item exactly as GNU's CHARSXP branch: the
    /// encoding bits in the packed levels, length, then content. ASCII
    /// content carries the ASCII bit; beyond ASCII the interner's mark
    /// selects the encoding bits exactly as GNU's gp arrangement.
    pub(super) fn write_charsxp(&mut self, bytes: &[u8], mark: EncMark) {
        let levs = char_levs(bytes, mark);
        let flags = CHARSXP | (levs << 12);
        self.buffer.out_int(flags as i32);
        self.buffer.out_int(bytes.len() as i32);
        self.buffer.out_string(bytes);
    }

    pub(super) fn write_string_element(&mut self, item: InternedStr) {
        let bytes = self.interner.string_bytes(item).to_vec();
        if bytes == b"\0NA" {
            // The NA string sentinel — no levels, negative length exactly
            // as GNU's NA_STRING arrangement.
            self.buffer.out_int(CHARSXP as i32);
            self.buffer.out_int(-1);
        } else {
            self.write_charsxp(&bytes, self.interner.enc_mark(item));
        }
    }

    pub(super) fn write_environment(&mut self, value: ValueId) {
        if let Some(label) = package_label(&self.heap, &self.interner, value).map(str::to_owned) {
            if let (Access::Session(heap), Access::Session(interner)) =
                (&mut self.heap, &mut self.interner)
            {
                let env = heap.packages.global_env_id.unwrap_or(ValueId::GLOBAL_ENV);
                let call = heap.eval.primitive_call;
                if let Err(signal) = heap.evaluator_warning(
                    interner,
                    &format!("'{label}' may not be available when loading"),
                    env,
                    call,
                ) {
                    self.failure = Some(signal);
                    return;
                }
            }
            self.buffer.out_int(PACKAGESXP as i32);
            self.write_string_vec(&[label]);
            return;
        }
        // Namespace environments cross by name exactly as GNU's
        // NAMESPACESXP arrangement — the decoded closure lands in the
        // very namespace the session already knows.
        if let Some(package) = self
            .heap
            .packages
            .package_registry
            .iter()
            .find_map(|(name, env)| (*env == value).then(|| name.clone()))
        {
            self.buffer.out_int(NAMESPACESXP as i32);
            // The first spec element is the namespace name the reader
            // resolves. Version metadata is a namespace-loader refinement;
            // GNU's one-element form is valid for the registry lookup here.
            self.write_string_vec(&[package]);
            return;
        }
        let Some(RObject::Environment { frame, enclos }) = self.heap.object(value) else {
            self.buffer.out_int(NILVALUE_SXP as i32);
            return;
        };
        self.buffer.out_int(ENVSXP as i32);
        self.buffer
            .out_int(i32::from(crate::env::is_locked(&self.heap, value)));
        let enclos = *enclos;
        // The frame crosses as a tagged pairlist chain exactly as GNU's
        // small-environment representation — hash tables are an
        // implementation detail the format never requires. Written inline
        // in frame order the chain is exactly what a heap pairlist of the
        // same bindings produces: flags, tag, value, then the tail cell.
        let entries: Vec<(SymId, Binding)> = match frame {
            EnvFrame::Hash(map) => map.entries().collect(),
            ordered => ordered.ordered_bindings().unwrap_or_default().to_vec(),
        };
        self.write_item(enclos);
        for (sym, binding) in entries {
            let levels = (u32::from(binding.locked) * BINDING_LOCK_LEVS)
                | (u32::from(binding.active) * ACTIVE_BINDING_LEVS)
                | if binding.omitted {
                    if binding.value == ValueId::MISSING {
                        1
                    } else {
                        2
                    }
                } else {
                    0
                };
            self.buffer
                .out_int((LISTSXP | HAS_TAG_BIT | (levels << 12)) as i32);
            self.write_sym_item(sym);
            self.write_item(binding.value);
        }
        self.buffer.out_int(NILVALUE_SXP as i32);
        self.buffer.out_int(NILVALUE_SXP as i32); // HASHTAB
        let attrib = self
            .heap
            .get(value)
            .map(|s| s.attrib)
            .unwrap_or(ValueId::NIL);
        self.write_item(attrib);
    }
}

/// Count language/pairlist cell occurrences inside one bytecode constant
/// graph exactly as GNU's ScanForCircles arranges. A cell's children are
/// scanned only on its first encounter; repetition itself is what the wire
/// grammar must preserve, and that rule also makes cyclic graphs finite.
fn scan_bc_repeated_cells(heap: &Heap, chunk: &Rc<BytecodeChunk>) -> HashSet<ValueId> {
    fn visit(
        heap: &Heap,
        value: ValueId,
        counts: &mut HashMap<ValueId, usize>,
        worklist: &mut Vec<ValueId>,
    ) {
        match heap.object(value) {
            Some(RObject::Language { .. }) | Some(RObject::Pairlist { .. }) => {
                let count = counts.entry(value).or_insert(0);
                *count += 1;
                if *count == 1 {
                    worklist.push(value);
                }
            }
            Some(RObject::Bytecode(nested)) => {
                for constant in nested.constants.iter().copied() {
                    visit(heap, constant, counts, worklist);
                }
            }
            _ => {}
        }
    }

    let mut counts = HashMap::new();
    let mut worklist = Vec::new();
    for constant in chunk.constants.iter().copied() {
        visit(heap, constant, &mut counts, &mut worklist);
    }
    while let Some(value) = worklist.pop() {
        match heap.object(value) {
            Some(RObject::Language { car, cdr, .. }) | Some(RObject::Pairlist { car, cdr, .. }) => {
                visit(heap, *car, &mut counts, &mut worklist);
                visit(heap, *cdr, &mut counts, &mut worklist);
            }
            Some(RObject::Bytecode(nested)) => {
                for constant in nested.constants.iter().copied() {
                    visit(heap, constant, &mut counts, &mut worklist);
                }
            }
            _ => {}
        }
    }
    counts
        .into_iter()
        .filter_map(|(value, count)| (count > 1).then_some(value))
        .collect()
}
