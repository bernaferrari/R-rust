//! Tests for attribute and names cycle, budget, and deferred ALTREP handling.

use super::super::*;
use super::names::{names_assign_core, names_attr_assign_core};

mod cycle_tests {
    use super::*;

    // A provider gets no &mut Heap. Shared provider state lets us exercise
    // the observable order of two deferred reads without aliasing the arena.
    #[derive(Debug)]
    struct DeferredScalar {
        later: std::rc::Rc<std::cell::Cell<Option<i32>>>,
        first: bool,
    }

    impl r_core::object::AltrepProvider for DeferredScalar {
        fn len(&self) -> usize {
            1
        }
        fn logical_type(&self) -> r_core::object::AltrepLogicalType {
            r_core::object::AltrepLogicalType::Integer
        }
        fn elt_int(&self, index: usize) -> Option<i32> {
            if index != 0 {
                return None;
            }
            if self.first {
                if self.later.get().is_some() {
                    self.later.set(Some(99));
                }
                Some(1)
            } else {
                self.later.get()
            }
        }
    }

    #[test]
    fn pairlist_names_read_nested_deferred_values_in_order() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let later = std::rc::Rc::new(std::cell::Cell::new(Some(2)));
        let scalar = |first| {
            RObject::Altrep(std::rc::Rc::new(DeferredScalar {
                first,
                later: later.clone(),
            }))
        };
        let target = heap.alloc(RObject::Integer(vec![5, 6]));
        let first = heap.alloc(scalar(true));
        let second = heap.alloc(scalar(false));
        let nested = heap.alloc(RObject::List(vec![second]));
        let tail = heap.alloc(RObject::Pairlist {
            car: nested,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let pair = heap.alloc(RObject::Pairlist {
            car: first,
            cdr: tail,
            tag: ValueId::NIL,
        });
        let roots = r_core::gc::RootSet {
            stack: &r_core::roots::RootStack::new(),
            table: &r_core::roots::RootTable::new(),
            extra: &[target, pair],
        };
        r_core::gc::collect(&mut heap, &roots);
        let before = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(before);
        assert!(matches!(
            names_attr_assign_core(&mut heap, &mut interner, target, pair),
            Err(EvalError::TypeError("memory limit exceeded"))
        ));
        // Enough for the result alone, but no space left to read the
        // first deferred scalar. Admission must precede the callback.
        heap.limits.memory_cap_bytes = Some(before + 16);
        assert!(matches!(
            names_attr_assign_core(&mut heap, &mut interner, target, pair),
            Err(EvalError::TypeError("memory limit exceeded"))
        ));
        assert_eq!(later.get(), Some(2));
        assert_eq!(heap.payload_bytes(), before);
        heap.limits.memory_cap_bytes = None;
        let result = names_attr_assign_core(&mut heap, &mut interner, target, pair).unwrap();
        let labels = get_attrib(&heap, &interner, result, "names").unwrap();
        assert_eq!(string_vec(&heap, &interner, labels), ["1", "99"]);
        assert!(matches!(heap.object(first), Some(RObject::Altrep(_))));
        assert!(matches!(heap.object(second), Some(RObject::Altrep(_))));

        r_core::gc::collect(&mut heap, &roots);
        later.set(None);
        assert!(matches!(
            names_attr_assign_core(&mut heap, &mut interner, target, pair),
            Err(EvalError::TypeError("invalid ALTREP representation"))
        ));
        assert!(get_attrib(&heap, &interner, target, "names").is_none());

        later.set(Some(7));
        let result = names_assign_core(&mut heap, &mut interner, target, pair).unwrap();
        let labels = get_attrib(&heap, &interner, result, "names").unwrap();
        assert_eq!(string_vec(&heap, &interner, labels), ["1", "list(99)"]);
    }

    #[test]
    fn pairlist_names_revisit_direct_providers_but_skip_trimmed_cells() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let later = std::rc::Rc::new(std::cell::Cell::new(Some(2)));
        let mut pair = ValueId::NIL;
        for first in [false, true] {
            let car = heap.alloc(RObject::Altrep(std::rc::Rc::new(DeferredScalar {
                first,
                later: later.clone(),
            })));
            pair = heap.alloc(RObject::Pairlist {
                car,
                cdr: pair,
                tag: ValueId::NIL,
            });
        }
        let target = heap.alloc(RObject::Integer(vec![4, 5]));
        let short = heap.alloc(RObject::Integer(vec![4]));
        let result = names_attr_assign_core(&mut heap, &mut interner, target, pair).unwrap();
        let labels = get_attrib(&heap, &interner, result, "names").unwrap();
        assert_eq!(string_vec(&heap, &interner, labels), ["1", "99"]);
        later.set(None);
        assert!(matches!(
            names_attr_assign_core(&mut heap, &mut interner, target, pair),
            Err(EvalError::TypeError("invalid ALTREP representation"))
        ));
        assert!(get_attrib(&heap, &interner, target, "names").is_none());
        let result = names_attr_assign_core(&mut heap, &mut interner, short, pair).unwrap();
        let labels = get_attrib(&heap, &interner, result, "names").unwrap();
        assert_eq!(string_vec(&heap, &interner, labels), ["1"]);
    }

    #[test]
    fn pairlist_names_nested_cycle_is_bounded() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let target = heap.alloc(RObject::Integer(vec![1]));
        let cycle = heap.alloc(RObject::List(vec![ValueId::NIL]));
        let Some(RObject::List(items)) = heap.object_mut(cycle) else {
            panic!()
        };
        items[0] = cycle;
        let names = heap.alloc(RObject::Pairlist {
            car: cycle,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        assert!(matches!(
            names_attr_assign_core(&mut heap, &mut interner, target, names),
            Err(EvalError::TypeError("cannot deparse a cyclic object"))
        ));
        assert!(get_attrib(&heap, &interner, target, "names").is_none());
    }
}

mod names_spine_tests {
    use super::*;

    #[test]
    fn names_replacement_checks_pairlist_spine_before_coercion() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let target = heap.alloc(RObject::Integer(vec![1]));
        let pair = heap.alloc(RObject::Pairlist {
            car: target,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let before = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(before);
        assert!(matches!(
            names_assign_core(&mut heap, &mut interner, target, pair),
            Err(EvalError::TypeError("memory limit exceeded"))
        ));
        assert_eq!(heap.payload_bytes(), before);
        heap.limits.memory_cap_bytes = None;
        let Some(RObject::Pairlist { cdr, .. }) = heap.object_mut(pair) else {
            panic!()
        };
        *cdr = pair;
        assert!(matches!(
            names_assign_core(&mut heap, &mut interner, target, pair),
            Err(EvalError::TypeError("cannot coerce a cyclic pairlist"))
        ));
        assert_eq!(heap.payload_bytes(), before);
        assert!(get_attrib(&heap, &interner, target, "names").is_none());
    }

    #[test]
    fn names_budget_denial_precedes_altrep_materialization_and_publication() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let target = heap.alloc(RObject::Integer(vec![0, 1]));
        let scalar = heap.alloc(RObject::Altrep(std::rc::Rc::new(
            r_core::altrep::CompactSeq::int_range(7, 7).unwrap(),
        )));
        let pair = heap.alloc(RObject::Pairlist {
            car: scalar,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let short = heap.alloc(RObject::String(vec![interner.intern_string("a")]));
        let full = heap.alloc(RObject::String(vec![interner.intern_string("a"); 2]));
        let before = heap.payload_bytes();
        heap.limits.memory_cap_bytes = Some(before);
        for rhs in [scalar, pair, short, full] {
            assert!(matches!(
                names_attr_assign_core(&mut heap, &mut interner, target, rhs),
                Err(EvalError::TypeError("memory limit exceeded"))
            ));
            assert!(get_attrib(&heap, &interner, target, "names").is_none());
            assert_eq!(heap.payload_bytes(), before);
            assert!(matches!(heap.object(scalar), Some(RObject::Altrep(_))));
        }
        heap.limits.memory_cap_bytes = None;
        let named = names_attr_assign_core(&mut heap, &mut interner, target, pair).unwrap();
        let names = get_attrib(&heap, &interner, named, "names").unwrap();
        assert_eq!(string_vec(&heap, &interner, names), ["7", ""]);
        assert!(get_attrib(&heap, &interner, target, "names").is_none());
    }

    #[test]
    fn cannot_truncate_away_a_cycle_or_mutate_the_target() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let target = heap.alloc(RObject::Integer(vec![1]));
        let cycle = heap.alloc(RObject::Pairlist {
            car: target,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let Some(RObject::Pairlist { cdr, .. }) = heap.object_mut(cycle) else {
            panic!()
        };
        *cdr = cycle;
        assert!(names_attr_assign_core(&mut heap, &mut interner, target, cycle).is_err());
        assert!(names_assign_core(&mut heap, &mut interner, cycle, target).is_err());
        assert!(get_attrib(&heap, &interner, target, "names").is_none());
    }
}
