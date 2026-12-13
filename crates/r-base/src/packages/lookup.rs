//! Expose the registrations actually installed in this session. These
//! providers are baked into Rust and never represent host DLL addresses.

use super::*;
use r_core::eval::{EvalError, EvalResult};
use r_core::prim::copy_with_attrib;
use std::rc::Rc;

#[derive(Debug)]
pub(super) struct DllInfoReference(pub(super) String);

struct Entry {
    declaration: NativeRoutineRegistration,
    object: ValueId,
    dll: ValueId,
}

fn list_item(heap: &Heap, object: ValueId, index: usize) -> Option<ValueId> {
    let RObject::List(items) = heap.object(object)? else {
        return None;
    };
    items.get(index).copied()
}

fn same_handle(heap: &Heap, first: ValueId, second: ValueId) -> bool {
    matches!((heap.object(first),heap.object(second)),(Some(RObject::External(x)), Some(RObject::External(y))) if Rc::ptr_eq(x,y))
}

// Check the namespace's original allocation, even for an address whose
// surrounding R attributes were edited or copied. A replacement namespace
// or another session may use the same package name and slot numbers.
fn address_of(heap: &Heap, id: ValueId) -> Option<&RegisteredAddress> {
    let RObject::External(payload) = heap.object(id)? else {
        return None;
    };
    payload
        .downcast_ref::<TaggedResource>()?
        .payload
        .downcast_ref::<RegisteredAddress>()
}

pub(crate) fn registration(heap: &Heap, address: ValueId) -> Option<NativeRoutineRegistration> {
    let registered = address_of(heap, address)?;
    let ns = *heap
        .packages
        .package_registry
        .get(registered.declaration.package)?;
    let object = env::lookup_in_frame(heap, ns, registered.binding)?.value;
    let original = address_of(heap, list_item(heap, object, 1)?)?;
    Rc::ptr_eq(&original.identity, &registered.identity).then(|| registered.declaration.clone())
}

fn entries(heap: &Heap, package: &str) -> Vec<Entry> {
    let Some(&ns) = heap.packages.package_registry.get(package) else {
        return Vec::new();
    };
    let mut entries = env::frame_symbols(heap, ns)
        .into_iter()
        .filter_map(|key| {
            let object = env::lookup_in_frame(heap, ns, key)?.value;
            let registered = address_of(heap, list_item(heap, object, 1)?)?;
            // An imported or aliased symbol is not another registration.
            if registered.binding != key || registered.declaration.package != package {
                return None;
            }
            Some(Entry {
                declaration: registered.declaration.clone(),
                object,
                dll: list_item(heap, object, 2)?,
            })
        })
        .collect::<Vec<_>>();
    let inventory = match package {
        "base" => super::BASE_REGISTRATIONS,
        _ => crate::native_inventory::native_inventory_for_package(package),
    };
    entries.sort_by_key(|entry| {
        inventory
            .iter()
            .position(|r| r.binding == entry.declaration.binding)
    });
    entries
}

fn provider(heap: &Heap, reference: ValueId) -> Result<Vec<Entry>, EvalError> {
    let invalid = || EvalError::TypeError("NULL value passed for DllInfo");
    let Some(RObject::External(payload)) = heap.object(reference) else {
        return Err(invalid());
    };
    let name = &payload
        .downcast_ref::<TaggedResource>()
        .and_then(|r| r.payload.downcast_ref::<DllInfoReference>())
        .ok_or_else(invalid)?
        .0;
    let entries = entries(heap, name);
    if !entries.iter().any(|entry| {
        list_item(heap, entry.dll, 4).is_some_and(|actual| same_handle(heap, actual, reference))
    }) {
        return Err(invalid());
    }
    Ok(entries)
}

pub(crate) fn loaded(heap: &mut Heap, interner: &mut SymbolInterner) -> EvalResult {
    let mut packages = heap.packages.loaded_namespace_order.clone();
    let defaults = ["base", "methods", "utils", "grDevices", "graphics", "stats"];
    packages.sort_by_key(|p| {
        defaults
            .iter()
            .position(|x| *x == p.as_str())
            .unwrap_or(defaults.len())
    });
    let mut names = Vec::new();
    let mut dlls = Vec::new();
    for package in packages {
        if let Some(entry) = entries(heap, &package).first() {
            names.push(interner.intern_string(&package));
            dlls.push(entry.dll);
        }
    }
    let list = heap.alloc(RObject::List(dlls));
    let names = heap.alloc(RObject::String(names));
    let list = copy_with_attrib(heap, interner, list, "names", names)?;
    let class = small_string(heap, interner, "DLLInfoList");
    Ok(copy_with_attrib(heap, interner, list, "class", class)?)
}

pub(crate) fn symbol(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    name: &str,
    reference: ValueId,
    registered: bool,
) -> EvalResult {
    // The bundled DLLs force symbols. A string naming a package is not
    // interchangeable with its registered DLLInfoReference.
    if matches!(heap.object(reference), Some(RObject::String(_))) {
        return Ok(ValueId::NIL);
    }
    let Some(entry) = provider(heap, reference)?
        .into_iter()
        .find(|e| e.declaration.symbol == name)
    else {
        return Ok(ValueId::NIL);
    };
    if registered {
        return Ok(entry.object);
    }
    // GNU's ordinary NativeSymbol view keeps the same underlying identity.
    // It cannot erase the declaration checked at the adapter boundary.
    let original = list_item(heap, entry.object, 1)
        .and_then(|id| address_of(heap, id))
        .cloned()
        .ok_or(EvalError::TypeError("invalid native symbol reference"))?;
    let address = tagged_resource(heap, interner, "native symbol", "NativeSymbol", original);
    let name = small_string(heap, interner, entry.declaration.symbol);
    Ok(native_symbol_list(
        heap,
        interner,
        &entry.declaration,
        name,
        address,
        entry.dll,
    ))
}

pub(crate) fn routines(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    reference: ValueId,
) -> EvalResult {
    let entries = provider(heap, reference)?;
    let mut lists = Vec::new();
    let mut names = Vec::new();
    let class = small_string(heap, interner, "NativeRoutineList");
    for interface in ["C", "Call", "Fortran", "External"] {
        let values = entries
            .iter()
            .filter(|entry| entry.declaration.interface == interface)
            .map(|entry| entry.object)
            .collect();
        let list = heap.alloc(RObject::List(values));
        lists.push(copy_with_attrib(heap, interner, list, "class", class)?);
        names.push(interner.intern_string(&format!(".{interface}")));
    }
    let list = heap.alloc(RObject::List(lists));
    let names = heap.alloc(RObject::String(names));
    Ok(copy_with_attrib(heap, interner, list, "names", names)?)
}

/// Use the same namespace, DLL reference and address checks as a session.
/// A declaration in init.c alone cannot establish that a symbol is live.
#[cfg(test)]
pub(crate) fn authenticated_inventory(heap: &Heap) -> Vec<NativeRoutineRegistration> {
    let mut out = Vec::new();
    for package in heap.packages.package_registry.keys() {
        let Some(first) = entries(heap, package).into_iter().next() else {
            continue;
        };
        let reference = list_item(heap, first.dll, 4).expect("missing DLLInfoReference");
        for entry in provider(heap, reference).expect("unresolvable installed provider") {
            let address = list_item(heap, entry.object, 1).expect("missing routine address");
            let declaration = registration(heap, address).expect("unresolvable routine address");
            assert_eq!(declaration.package, package);
            out.push(declaration);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namespace_aliases_do_not_duplicate_registrations_or_revive_old_handles() {
        let mut heap = Heap::new();
        let mut interner = SymbolInterner::new();
        let declaration = NativeRoutineRegistration {
            package: "provider",
            symbol: "routine",
            binding: "C_routine",
            interface: "Call",
            arity: 1,
        };
        let ns = env::new_environment(&mut heap, ValueId::EMPTY_ENV);
        heap.register_loaded_namespace(declaration.package, ns);
        let binding = interner.intern_symbol(declaration.binding);
        let alias = interner.intern_symbol("alias");
        let first = make_native_symbol_object(&mut heap, &mut interner, &declaration);
        env::define(&mut heap, ns, binding, first).unwrap();
        env::define(&mut heap, ns, alias, first).unwrap();
        let dll = list_item(&heap, first, 2).unwrap();
        let info = list_item(&heap, dll, 4).unwrap();
        let address = list_item(&heap, first, 1).unwrap();
        assert_eq!(provider(&heap, info).unwrap().len(), 1);
        assert!(registration(&heap, address).is_some());
        let second = make_native_symbol_object(&mut heap, &mut interner, &declaration);
        env::define(&mut heap, ns, binding, second).unwrap();
        assert!(registration(&heap, address).is_none());
        assert!(provider(&heap, info).is_err());
        assert_eq!(entries(&heap, declaration.package)[0].object, second);
    }
}
