use r_core::env;
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::{RObject, TaggedResource};

use super::NativeRoutineRegistration;
use super::lookup;

pub(super) fn small_string(heap: &mut Heap, interner: &mut SymbolInterner, text: &str) -> ValueId {
    heap.alloc(RObject::String(vec![interner.intern_string(text)]))
}

pub(super) fn tagged_resource(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tag: &'static str,
    class: &str,
    payload: impl std::any::Any,
) -> ValueId {
    let object = heap.alloc(RObject::External(std::rc::Rc::new(TaggedResource {
        tag,
        payload: Box::new(payload),
    })));
    let class = small_string(heap, interner, class);
    r_core::prim::copy_with_attrib(heap, interner, object, "class", class)
        .expect("external resources accept a class")
}

fn native_dll_info(heap: &mut Heap, interner: &mut SymbolInterner, package: &str) -> ValueId {
    let name = small_string(heap, interner, package);
    let path = small_string(heap, interner, &format!("baked:{package}"));
    let dynamic = heap.alloc(RObject::Logical(vec![0]));
    let force = heap.alloc(RObject::Logical(vec![1]));
    let handle = tagged_resource(heap, interner, "DLLHandle", "DLLHandle", ());
    let info = tagged_resource(
        heap,
        interner,
        "DLLInfo",
        "DLLInfoReference",
        lookup::DllInfoReference(package.to_owned()),
    );
    let dll = heap.alloc(RObject::List(vec![
        name, path, dynamic, handle, info, force,
    ]));
    let names = heap.alloc(RObject::String(vec![
        interner.intern_string("name"),
        interner.intern_string("path"),
        interner.intern_string("dynamicLookup"),
        interner.intern_string("handle"),
        interner.intern_string("info"),
        interner.intern_string("forceSymbols"),
    ]));
    let dll = r_core::prim::copy_with_attrib(heap, interner, dll, "names", names).unwrap_or(dll);
    let class = heap.alloc(RObject::String(vec![interner.intern_string("DLLInfo")]));
    r_core::prim::copy_with_attrib(heap, interner, dll, "class", class).unwrap_or(dll)
}

// A private payload, not the editable class or list metadata, identifies
// a built-in routine. An unserialized external pointer has no authority.
#[derive(Clone, Debug)]
pub(super) struct RegisteredAddress {
    pub(super) declaration: NativeRoutineRegistration,
    pub(super) binding: r_core::intern::SymId,
    pub(super) identity: std::rc::Rc<()>,
}

#[cfg(test)]
pub(crate) fn make_native_symbol_object(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    registration: &NativeRoutineRegistration,
) -> ValueId {
    let dll = native_dll_info(heap, interner, registration.package);
    make_symbol_for_dll(heap, interner, registration, dll)
}

/// Source packages use the same provider lifetime as the baked inventory.
/// Every address has a distinct declaration, but all routines registered
/// together must return the same DLL handle and DLLInfoReference.
pub(crate) fn install_source_native_symbols(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    namespace: ValueId,
    registrations: &[NativeRoutineRegistration],
) -> Result<(), r_core::eval::EvalError> {
    let Some(first) = registrations.first() else {
        return Ok(());
    };
    let roots = heap.eval.eval_roots.frame();
    let dll = roots.protect(native_dll_info(heap, interner, first.package));
    for registration in registrations {
        let symbol = make_symbol_for_dll(heap, interner, registration, dll);
        env::define(
            heap,
            namespace,
            interner.intern_symbol(registration.binding),
            symbol,
        )
        .map_err(|_| r_core::eval::EvalError::TypeError("cannot define package native routine"))?;
    }
    Ok(())
}

fn make_symbol_for_dll(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    registration: &NativeRoutineRegistration,
    dll: ValueId,
) -> ValueId {
    let name = small_string(heap, interner, registration.symbol);
    let registered = RegisteredAddress {
        declaration: registration.clone(),
        binding: interner.intern_symbol(registration.binding),
        identity: std::rc::Rc::new(()),
    };
    let address = tagged_resource(
        heap,
        interner,
        "registered native symbol",
        "RegisteredNativeSymbol",
        registered,
    );
    native_symbol_list(heap, interner, registration, name, address, dll)
}

pub(super) fn native_symbol_list(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    registration: &NativeRoutineRegistration,
    name: ValueId,
    address: ValueId,
    dll: ValueId,
) -> ValueId {
    let arity = heap.alloc(RObject::Integer(vec![registration.arity]));
    let object = heap.alloc(RObject::List(vec![name, address, dll, arity]));
    let names = heap.alloc(RObject::String(vec![
        interner.intern_string("name"),
        interner.intern_string("address"),
        interner.intern_string("dll"),
        interner.intern_string("numParameters"),
    ]));
    let object =
        r_core::prim::copy_with_attrib(heap, interner, object, "names", names).unwrap_or(object);
    let interface = format!("{}Routine", registration.interface);
    let class = heap.alloc(RObject::String(vec![
        interner.intern_string(&interface),
        interner.intern_string("NativeSymbolInfo"),
    ]));
    r_core::prim::copy_with_attrib(heap, interner, object, "class", class).unwrap_or(object)
}

// src/main/registration.c is separate from the generated package init.c
// inventory. Keep GNU registration order, including the hidden base bindings.
const fn base_routine(
    binding: &'static str,
    symbol: &'static str,
    interface: &'static str,
    arity: i32,
) -> NativeRoutineRegistration {
    NativeRoutineRegistration {
        package: "base",
        binding,
        symbol,
        interface,
        arity,
    }
}

pub(crate) const BASE_REGISTRATIONS: &[NativeRoutineRegistration] = &[
    base_routine(".C_R_addTaskCallback", "R_addTaskCallback", "Call", 4),
    base_routine(
        ".C_R_getTaskCallbackNames",
        "R_getTaskCallbackNames",
        "Call",
        0,
    ),
    base_routine(".C_R_removeTaskCallback", "R_removeTaskCallback", "Call", 1),
    base_routine(".F_dqrcf", "dqrcf", "Fortran", 8),
    base_routine(".F_dqrdc2", "dqrdc2", "Fortran", 9),
    base_routine(".F_dqrqty", "dqrqty", "Fortran", 7),
    base_routine(".F_dqrqy", "dqrqy", "Fortran", 7),
    base_routine(".F_dqrrsd", "dqrrsd", "Fortran", 7),
    base_routine(".F_dqrxb", "dqrxb", "Fortran", 7),
    base_routine(".F_dtrco", "dtrco", "Fortran", 6),
];

pub fn install_registered_native_symbols(heap: &mut Heap, interner: &mut SymbolInterner) {
    let dll = native_dll_info(heap, interner, "base");
    for declaration in BASE_REGISTRATIONS {
        let symbol = make_symbol_for_dll(heap, interner, declaration, dll);
        let binding = interner.intern_symbol(declaration.binding);
        for target in [heap.packages.base_env_id, heap.packages.base_namespace_id]
            .into_iter()
            .flatten()
        {
            env::define(heap, target, binding, symbol)
                .expect("base must admit registered symbols before namespace sealing");
        }
    }
    let mut providers = std::collections::BTreeMap::new();
    for registration in crate::native_inventory::baked_native_inventory() {
        let Some(namespace) = heap
            .packages
            .package_registry
            .get(registration.package)
            .copied()
        else {
            continue;
        };
        let dll = *providers
            .entry(registration.package)
            .or_insert_with(|| native_dll_info(heap, interner, registration.package));
        let symbol = make_symbol_for_dll(heap, interner, registration, dll);
        let binding = interner.intern_symbol(registration.binding);
        let _ = r_core::env::define(heap, namespace, binding, symbol);
    }
}
