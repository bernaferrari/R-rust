mod source;
pub(super) use source::{
    directory as source_package_directory, eval_source_file, register_deferred_methods,
    source_files,
};
pub(in crate::primitives) use source::{package_hook_path, run_user_hooks};

use super::*;

/// asNamespace(ns) — the package's namespace environment exactly as GNU.
/// Base is deliberately not baseenv(): GNU distinguishes the base namespace
/// (the lexical parent of package imports) from package:base at the end of
/// the search path, while the two environments carry the same implementation
/// objects. Registered packages answer their namespace frames and absent
/// names raise GNU's exact condition.
pub fn asnamespace_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let name = match heap.object(operands[0]) {
        Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_owned(),
        Some(RObject::String(_)) => string_operand(heap, interner, operands[0]).unwrap_or_default(),
        _ => {
            return if is_namespace(heap, interner, operands[0])? {
                Ok(operands[0])
            } else {
                Err(EvalError::Condition("not a namespace".into()).into())
            };
        }
    };
    match load_namespace_impl(heap, interner, &name) {
        Ok(namespace) => Ok(namespace),
        Err(_) => {
            Err(EvalError::Condition(format!("there is no namespace called '{name}'")).into())
        }
    }
}

fn namespace_metadata(
    heap: &Heap,
    interner: &mut SymbolInterner,
    env: ValueId,
    field: &str,
) -> Option<ValueId> {
    let info =
        r_core::env::lookup_in_frame(heap, env, interner.intern_symbol(".__NAMESPACE__."))?.value;
    r_core::env::lookup_in_frame(heap, info, interner.intern_symbol(field))
        .map(|binding| binding.value)
}

pub(super) fn namespace_spec(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    env: ValueId,
) -> Result<Option<ValueId>, RSignal> {
    let info = interner.intern_symbol(".__NAMESPACE__.");
    let Some(binding) = r_core::env::lookup_in_frame(heap, env, info) else {
        return Ok(None);
    };
    let info = read_binding(heap, interner, binding, env)?;
    let Some(spec) = r_core::env::lookup_in_frame(heap, info, interner.intern_symbol("spec"))
    else {
        return Ok(None);
    };
    let value = read_binding(heap, interner, spec, info)?;
    Ok(
        matches!(heap.object(value), Some(RObject::String(items)) if !items.is_empty())
            .then_some(value),
    )
}

pub(super) fn is_namespace(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    env: ValueId,
) -> Result<bool, RSignal> {
    Ok(Some(env) == heap.packages.base_namespace_id
        || heap.packages.package_registry.values().any(|ns| *ns == env)
        || namespace_spec(heap, interner, env)?.is_some())
}

pub(super) fn unregister_namespace(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let value = eval_args(heap, interner, args, caller_env, 1)?[0];
    let name =
        string_operand(heap, interner, value).ok_or(EvalError::TypeError("bad namespace name"))?;
    let packages = &mut heap.packages;
    let Some(&ns) = packages.package_registry.get(&name) else {
        return Err(EvalError::TypeError("namespace not registered").into());
    };
    if !packages
        .namespace_runtime
        .get(&name)
        .is_some_and(|runtime| runtime.rebuild_on_unload && runtime.namespace_env == Some(ns))
    {
        return Err(EvalError::TypeError("namespace does not support unloading").into());
    }
    packages.package_registry.remove(&name);
    packages
        .loaded_namespace_order
        .retain(|entry| entry != &name);
    packages.namespace_runtime.remove(&name);
    Ok(ValueId::NIL)
}

pub(super) fn namespace_exports_env(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let ns = eval_args(heap, interner, args, caller_env, 1)?[0];
    if let Some(exports) = namespace_metadata(heap, interner, ns, "exports") {
        return Ok(exports);
    }
    // Hand-built packages can keep export metadata directly in the registry.
    // Packages without a separate exports frame expose their own bindings.
    Ok(heap
        .packages
        .namespace_runtime
        .values()
        .find(|runtime| runtime.namespace_env == Some(ns))
        .and_then(|runtime| runtime.exports_env)
        .unwrap_or(ns))
}

// GNU envir.c: stop at the first matching lexical boundary, including a
// package under construction that already has a local .packageName binding.
pub(super) fn topenv(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let values = eval_args(heap, interner, args, caller_env, 2)?;
    top_environment(heap, interner, values[0], values[1], caller_env)
}

pub(super) fn top_environment(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    mut env: ValueId,
    target: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    if env != ValueId::EMPTY_ENV && !matches!(heap.object(env), Some(RObject::Environment { .. })) {
        env = caller_env;
    }
    let global = heap.packages.global_env_id.unwrap_or(caller_env);
    let marker = interner.intern_symbol(".packageName");
    for _ in 0..r_core::env::MAX_CHAIN_DEPTH {
        if env == ValueId::EMPTY_ENV {
            return Ok(global);
        }
        let package_env = get_attrib(heap, interner, env, "name")
            .and_then(|attr| heap.object(attr))
            .is_some_and(|value| matches!(value, RObject::String(names)
                if names.first().is_some_and(|name| interner.string_text(*name).starts_with("package:"))));
        if env == target
            || env == global
            || Some(env) == heap.packages.base_env_id
            || package_env
            || is_namespace(heap, interner, env)?
            || r_core::env::lookup_in_frame(heap, env, marker).is_some()
        {
            return Ok(env);
        }
        env = r_core::env::enclosure_of(heap, env).unwrap_or(ValueId::EMPTY_ENV);
    }
    Err(EvalError::Condition("environment chain is too deep".into()).into())
}

pub fn ns_get_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    allow_private: bool,
) -> EvalResult {
    let raw = raw_args(heap, args);
    if raw.len() != 2 {
        return Err(EvalError::TypeError(":: requires a package and a name").into());
    }
    let pkg_name = match heap.object(raw[0]) {
        Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
        Some(RObject::String(_)) => {
            let v = eval(heap, interner, raw[0], caller_env)?;
            string_operand(heap, interner, v).unwrap_or_default()
        }
        _ => return Err(EvalError::TypeError(":: requires a package symbol").into()),
    };
    let member = match heap.object(raw[1]) {
        Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
        Some(RObject::String(entries)) => entries
            .first()
            .map(|e| interner.string_text(*e).to_string())
            .unwrap_or_default(),
        _ => return Err(EvalError::TypeError(":: requires a name symbol").into()),
    };
    namespace_member(heap, interner, pkg_name, member, allow_private)
}

pub(super) fn namespace_member(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    pkg_name: String,
    member: String,
    allow_private: bool,
) -> EvalResult {
    // Namespace access autoloads exactly as GNU's :: contract: the package
    // enters the loaded registry but no package:* environment is attached.
    let namespace = match heap.packages.package_registry.get(&pkg_name).copied() {
        Some(namespace) => namespace,
        None => load_namespace_impl(heap, interner, &pkg_name)?,
    };
    let exports = heap
        .packages
        .namespace_runtime
        .get(&pkg_name)
        .and_then(|rt| rt.exports_env);
    let lazydata = heap
        .packages
        .namespace_runtime
        .get(&pkg_name)
        .and_then(|rt| rt.lazydata_env);
    let binding = if !allow_private {
        let exported = if pkg_name != "base" && exports.is_some() {
            crate::packages::resolve_imported_binding(heap, interner, namespace, exports, &member)
        } else {
            let sym = interner.intern_symbol(&member);
            r_core::env::lookup_in_frame(heap, namespace, sym)
        };
        exported.or_else(|| {
            lazydata.and_then(|ld| {
                let sym = interner.intern_symbol(&member);
                r_core::env::lookup_in_frame(heap, ld, sym)
            })
        })
    } else {
        let sym = interner.intern_symbol(&member);
        r_core::env::lookup_in_frame(heap, namespace, sym)
    };
    match binding {
        Some(binding) => force_if_promise(heap, interner, binding.value),
        // Base has no export indirection. Missing base and private
        // bindings signal an ordinary lookup error in the active closure.
        None if allow_private || pkg_name == "base" => {
            let call = r_core::apply::condition_call(heap, interner);
            let call = if call == ValueId::NIL {
                ValueId::NO_CALL
            } else {
                call
            };
            r_core::eval::set_error_call(heap, interner, call);
            Err(EvalError::UnboundVariable(member).into())
        }
        None => {
            // A failed public export lookup uses GNU errorcall(NULL).
            r_core::eval::set_error_call(heap, interner, ValueId::NO_CALL);
            Err(EvalError::Condition(format!(
                "'{member}' is not an exported object from 'namespace:{pkg_name}'"
            ))
            .into())
        }
    }
}

/// Match sQuote in loadNamespace, including C locales and useFancyQuotes.
pub(super) fn package_not_found_condition(
    heap: &Heap,
    interner: &mut SymbolInterner,
    pkg_name: &str,
) -> RSignal {
    let (left, right) = super::attributes::squote_marks(heap, interner);
    EvalError::Condition(format!(
        "there is no package called {left}{pkg_name}{right}"
    ))
    .into()
}

/// Copy the exported namespace bindings into one fresh attachment
/// environment. Synthetic filesystem packages have no NAMESPACE file yet;
/// their documented transitional export surface remains every namespace
/// binding. Baked packages use only the exports indirection, resolving values
/// through the provider namespace chain so re-exports preserve GNU identity.
fn build_namespace_attachment(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    pkg_name: &str,
    namespace: ValueId,
    parent: ValueId,
) -> ValueId {
    let attached = r_core::env::new_environment(heap, parent);
    crate::packages::name_package_attachment(heap, interner, attached, namespace, pkg_name);
    let exports = heap
        .packages
        .namespace_runtime
        .get(pkg_name)
        .and_then(|runtime| runtime.exports_env);
    if let Some(exports) = exports {
        for alias_sym in r_core::env::frame_symbols(heap, exports) {
            let Some(indirection) = r_core::env::lookup_in_frame(heap, exports, alias_sym) else {
                continue;
            };
            let alias = interner.symbol_name(alias_sym).to_string();
            let target = string_vec(heap, interner, indirection.value)
                .into_iter()
                .next()
                .unwrap_or(alias);
            let target_sym = interner.intern_symbol(&target);
            if let Some((_, binding)) = r_core::env::lookup(heap, namespace, target_sym) {
                let _ = r_core::env::define(heap, attached, alias_sym, binding.value);
            }
        }
    } else {
        for sym in r_core::env::frame_symbols(heap, namespace) {
            if let Some(binding) = r_core::env::lookup_in_frame(heap, namespace, sym) {
                let _ = r_core::env::define(heap, attached, sym, binding.value);
            }
        }
    }
    // attachNamespace copies lazydata bindings into the search-path
    // environment after exports exactly as GNU's importIntoEnv(dimpenv)
    // step arranges. Copying the binding object preserves the hidden fetch
    // promise; it must not force the database merely to attach the package.
    let lazydata = heap
        .packages
        .namespace_runtime
        .get(pkg_name)
        .and_then(|runtime| runtime.lazydata_env);
    if let Some(data_env) = lazydata {
        for sym in r_core::env::frame_symbols(heap, data_env) {
            if let Some(binding) = r_core::env::lookup_in_frame(heap, data_env, sym) {
                let _ = r_core::env::define(heap, attached, sym, binding.value);
            }
        }
    }
    attached
}

/// Insert the fresh package environment at the requested one-based search
/// position. Position two is GNU's ordinary directly-after-.GlobalEnv case;
/// larger positions splice before the environment currently occupying that
/// position, with the terminal base frame never moving.
fn splice_attached_environment(heap: &mut Heap, genv: ValueId, attached: ValueId, pos: usize) {
    let chain = enclosure_chain(heap, genv);
    let index = pos
        .saturating_sub(1)
        .clamp(1, chain.len().saturating_sub(1).max(1));
    let predecessor = chain.get(index.saturating_sub(1)).copied().unwrap_or(genv);
    let successor = chain.get(index).copied().unwrap_or(ValueId::EMPTY_ENV);
    if let Some(RObject::Environment { enclos, .. }) = heap.object_mut(attached) {
        *enclos = successor;
    }
    if let Some(RObject::Environment { enclos, .. }) = heap.object_mut(predecessor) {
        *enclos = attached;
    }
}

/// attachNamespace's environment operation, shared by library(). It never
/// mutates the namespace's own lexical enclosure: the namespace stays
/// namespace -> imports -> base namespace, while a fresh exports copy enters
/// the search path exactly as GNU arranges.
fn attach_namespace_env(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    namespace: ValueId,
    caller_env: ValueId,
    pos: usize,
) -> Result<ValueId, RSignal> {
    attach_selected_namespace(
        heap,
        interner,
        namespace,
        caller_env,
        pos,
        &AttachNames::default(),
    )
}

#[derive(Default)]
struct AttachNames {
    include: Option<Vec<String>>,
    exclude: Vec<String>,
}

impl AttachNames {
    fn apply(
        &self,
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        package: &str,
        attached: ValueId,
        caller_env: ValueId,
    ) -> Result<(), RSignal> {
        // Only the fresh search-path frame is filtered. Do not force
        // bindings while checking for requested exports or lazy data.
        if let Some(include) = &self.include {
            let mut keep = std::collections::BTreeSet::new();
            let missing: Vec<_> = include
                .iter()
                .filter(|name| {
                    keep.insert(name.as_str())
                        && r_core::env::lookup_in_frame(
                            heap,
                            attached,
                            interner.intern_symbol(name),
                        )
                        .is_none()
                })
                .cloned()
                .collect();
            if !missing.is_empty() {
                return Err(EvalError::Condition(format!("package or namespace load failed for ‘{package}’:\n not found in namespace ‘{package}’: \n\n    {}\n", missing.join(", "))).into());
            }
            for symbol in r_core::env::frame_symbols(heap, attached) {
                if !keep.contains(interner.symbol_name(symbol)) {
                    r_core::env::remove(heap, attached, symbol)
                        .map_err(|_| EvalError::TypeError("cannot filter attached package"))?;
                }
            }
        }
        for name in &self.exclude {
            let removed = r_core::env::remove(heap, attached, interner.intern_symbol(name))
                .map_err(|_| EvalError::TypeError("cannot filter attached package"))?;
            if !removed {
                signal_warning(
                    heap,
                    interner,
                    &format!("object '{name}' not found"),
                    caller_env,
                )?;
            }
        }
        Ok(())
    }
}

fn attach_selected_namespace(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    namespace: ValueId,
    caller_env: ValueId,
    pos: usize,
    names: &AttachNames,
) -> Result<ValueId, RSignal> {
    let mut pkg_name = get_attrib(heap, interner, namespace, "name")
        .and_then(|value| string_operand(heap, interner, value))
        .unwrap_or_default();
    if pkg_name.is_empty() {
        // Synthetic host tests register the namespace object directly. GNU's
        // namespace carries a name attribute, but registry identity is the
        // same ownership fact and keeps that transitional shape truthful.
        pkg_name = heap
            .packages
            .package_registry
            .iter()
            .find_map(|(name, registered)| (*registered == namespace).then(|| name.clone()))
            .unwrap_or_default();
    }
    if pkg_name.is_empty() {
        return Err(EvalError::TypeError("attachNamespace requires a namespace").into());
    }
    let genv = {
        let sym = interner.intern_symbol(".GlobalEnv");
        match r_core::env::lookup(heap, caller_env, sym) {
            Some((_, binding)) => binding.value,
            None => caller_env,
        }
    };
    let search_names = search_path_names(heap, interner, genv);
    if search_names
        .iter()
        .any(|name| name == &format!("package:{pkg_name}"))
    {
        return Err(EvalError::Condition("namespace is already attached".to_string()).into());
    }
    let first_enclos = match heap.object(genv) {
        Some(RObject::Environment { enclos, .. }) => *enclos,
        _ => ValueId::EMPTY_ENV,
    };
    let attached = build_namespace_attachment(heap, interner, &pkg_name, namespace, first_enclos);
    let roots = heap.eval.eval_roots.frame();
    roots.protect(attached);
    splice_attached_environment(heap, genv, attached, pos);
    let result = (|| {
        if let Some(library) = heap
            .packages
            .namespace_runtime
            .get(&pkg_name)
            .and_then(|runtime| runtime.source_library.clone())
        {
            source::run_hook(heap, interner, namespace, &pkg_name, &library, ".onAttach")?;
        }
        let hook_path = package_hook_path(heap, interner, Some(namespace), &pkg_name);
        run_user_hooks(heap, interner, &pkg_name, &hook_path, "attach", false)?;
        names.apply(heap, interner, &pkg_name, attached, caller_env)
    })();
    if let Err(error) = result {
        // A callback can attach other packages or move this one. Find this
        // exact frame again, leaving all other search path changes intact.
        let chain = enclosure_chain(heap, genv);
        if let Some(pair) = chain.windows(2).find(|pair| pair[1] == attached) {
            super::environment::unlink_environment(heap, pair[0], attached);
        }
        return Err(error);
    }
    let _ = r_core::env::lock_all_bindings(heap, attached);
    let _ = r_core::env::lock_environment(heap, attached);
    heap.eval.visible = false;
    Ok(attached)
}

/// The search-path package names in visibility order — library()'s
/// invisible character-vector result exactly as GNU composes it.
fn attached_package_names(
    heap: &Heap,
    interner: &SymbolInterner,
    caller_env: ValueId,
) -> Vec<String> {
    let genv = heap.packages.global_env_id.unwrap_or(caller_env);
    search_path_names(heap, interner, genv)
        .into_iter()
        .filter_map(|name| name.strip_prefix("package:").map(str::to_string))
        .collect()
}

/// .Internal(rportLoadNamespace(package)) — load without attaching. The
/// base closure surrounding this internal supplies GNU's user-visible
/// function shape while this operation supplies the identity/caching logic.
pub fn rport_loadnamespace_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args_up_to(heap, interner, args, caller_env, 3)?;
    let pkg_name = operands
        .first()
        .and_then(|id| string_operand(heap, interner, *id))
        .ok_or(EvalError::TypeError("invalid package name"))?;
    let roots = operands
        .get(1)
        .filter(|value| **value != ValueId::NIL)
        .map(|value| string_vec(heap, interner, *value))
        .unwrap_or_else(|| heap.packages.lib_paths.clone());
    let requirement = source::version_requirement(
        heap,
        interner,
        operands.get(2).copied().unwrap_or(ValueId::NIL),
    )?;
    source::load_checked(heap, interner, &pkg_name, &roots, requirement.as_ref())
}

/// Inspect provisioned package versions without evaluating package source.
pub(super) fn source_package_version(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let name = string_operand(heap, interner, operands[0])
        .ok_or(EvalError::TypeError("invalid package name"))?;
    let roots = (operands[1] != ValueId::NIL).then(|| string_vec(heap, interner, operands[1]));
    let version = source::installed_version(heap, interner, &name, roots.as_deref())?;
    Ok(heap.alloc(RObject::String(vec![interner.intern_string(&version)])))
}

/// .Internal(rportAttachNamespace(ns, pos)) — attach a fresh exports copy
/// without changing namespace loading state or lexical parents.
pub fn rport_attachnamespace_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let ns_value = force_if_promise(heap, interner, operands[0])?;
    let namespace = match heap.object(ns_value) {
        Some(RObject::Environment { .. }) => ns_value,
        Some(RObject::String(_)) => {
            let pkg_name = string_operand(heap, interner, ns_value).unwrap_or_default();
            load_namespace_impl(heap, interner, &pkg_name)?
        }
        _ => return Err(EvalError::TypeError("attachNamespace requires a namespace").into()),
    };
    let pos = match heap.object(operands[1]) {
        Some(RObject::Integer(values)) => values.first().copied().unwrap_or(2).max(2) as usize,
        Some(RObject::Real(values)) => values.first().copied().unwrap_or(2.0).max(2.0) as usize,
        _ => 2,
    };
    attach_namespace_env(heap, interner, namespace, caller_env, pos)
}

/// .Internal(rportLoadedNamespaces()) — registry names in load order.
pub fn rport_loadednamespaces_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    _args: ValueId,
    _caller_env: ValueId,
) -> EvalResult {
    let mut names: Vec<String> = heap
        .packages
        .loaded_namespace_order
        .iter()
        .filter(|name| heap.packages.package_registry.contains_key(*name))
        .cloned()
        .collect();
    for name in heap.packages.package_registry.keys() {
        if !names.iter().any(|known| known == name) {
            names.push(name.clone());
        }
    }
    // GNU's registry enumeration is deterministic rather than insertion
    // ordered. Preserve the observed base-package order exactly, with
    // foreign dynamically loaded packages ahead of base in registration
    // order.
    fn registry_rank(name: &str) -> usize {
        match name {
            "compiler" => 0,
            "graphics" => 1,
            "tools" => 2,
            "utils" => 3,
            "grDevices" => 4,
            "stats" => 5,
            "datasets" => 6,
            "methods" => 7,
            "stats4" => 8,
            "base" => 10,
            _ => 9,
        }
    }
    names.sort_by_key(|name| registry_rank(name));
    let interned: Vec<_> = names
        .iter()
        .map(|name| interner.intern_string(name))
        .collect();
    Ok(heap.alloc(RObject::String(interned)))
}

/// .Internal(rportIsNamespaceLoaded(name)) — logical registry membership.
pub fn rport_isnamespaceloaded_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let pkg_name = string_operand(heap, interner, operands[0]).unwrap_or_default();
    Ok(heap.alloc(RObject::Logical(vec![
        heap.packages.package_registry.contains_key(&pkg_name) as i32,
    ])))
}

pub(super) fn load_source_package(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    package: &str,
) -> EvalResult {
    let roots = heap.packages.lib_paths.clone();
    source::load_checked(heap, interner, package, &roots, None)
}

pub fn library_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    require_form: bool,
) -> EvalResult {
    let raw = raw_args(heap, args);
    if raw.is_empty() {
        return Err(EvalError::TypeError("library requires a package").into());
    }
    let pkg_name = match heap.object(raw[0]) {
        Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
        _ => {
            let v = eval(heap, interner, raw[0], caller_env)?;
            match heap.object(v) {
                // The base closure forwards substitute(package); evaluating
                // that call yields the literal package symbol itself rather
                // than the package object the symbol might otherwise name.
                Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_string(),
                _ => string_operand(heap, interner, v).unwrap_or_default(),
            }
        }
    };
    let frame = heap.eval.eval_roots.frame();
    let mut option = |index: usize| -> EvalResult {
        let Some(&expr) = raw.get(index) else {
            return Ok(ValueId::NIL);
        };
        let value = eval(heap, interner, expr, caller_env)?;
        let value = force_if_promise(heap, interner, value)?;
        frame.protect(value);
        Ok(value)
    };
    let lib = option(1)?;
    let pos = option(2)?;
    let quiet = option(3)?;
    let attach_required = option(4)?;
    let include = option(5)?;
    let exclude = option(6)?;
    let names = AttachNames {
        include: (include != ValueId::NIL && !matches!(heap.object(include), Some(RObject::Nil)))
            .then(|| string_vec(heap, interner, include)),
        exclude: string_vec(heap, interner, exclude),
    };
    let roots = if lib == ValueId::NIL {
        heap.packages.lib_paths.clone()
    } else {
        string_vec(heap, interner, lib)
    };
    let pos = first_as_integer(heap, pos).max(2) as usize;
    let quietly = first_as_logical(heap, quiet) == Some(1);
    let genv = heap.packages.global_env_id.unwrap_or(caller_env);
    let already = search_path_names(heap, interner, genv)
        .iter()
        .any(|name| name == &format!("package:{pkg_name}"));
    if !already {
        let namespace = (|| {
            if raw.len() < 5 || gnu_boolean_scalar(heap, interner, attach_required)? {
                source::attach_dependencies(heap, interner, &pkg_name, &roots, caller_env)?;
            }
            source::load_checked(heap, interner, &pkg_name, &roots, None)
        })();
        let namespace = match namespace {
            Ok(namespace) => namespace,
            Err(_) if require_form => {
                heap.eval.visible = false;
                return Ok(heap.alloc(RObject::Logical(vec![0])));
            }
            Err(error) => return Err(error),
        };
        attach_selected_namespace(heap, interner, namespace, caller_env, pos, &names)?;
        if require_form && !quietly {
            heap.io
                .emit_message(&format!("Loading required package: {pkg_name}\n"));
        }
    }
    heap.eval.visible = false;
    if require_form {
        return Ok(heap.alloc(RObject::Logical(vec![1])));
    }
    let names = attached_package_names(heap, interner, caller_env);
    let interned: Vec<_> = names
        .iter()
        .map(|name| interner.intern_string(name))
        .collect();
    Ok(heap.alloc(RObject::String(interned)))
}

fn source_line_vector(source: &str) -> Vec<String> {
    let chars: Vec<char> = source.chars().collect();
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut i = 0usize;
    while i < chars.len() {
        match chars[i] {
            '\r' => {
                lines.push(std::mem::take(&mut current));
                if chars.get(i + 1) == Some(&'\n') {
                    i += 1;
                }
            }
            '\n' => lines.push(std::mem::take(&mut current)),
            ch => current.push(ch),
        }
        i += 1;
    }
    if !current.is_empty() || (!source.is_empty() && !source.ends_with(['\n', '\r'])) {
        lines.push(current);
    }
    lines
}

fn normalize_source_newlines(source: &str) -> String {
    source.replace("\r\n", "\n").replace('\r', "\n")
}

fn emit_source_echo_lines(
    heap: &mut Heap,
    lines: &[String],
    mut leading: usize,
    prompt: &str,
    continue_prompt: &str,
    spaced: bool,
) {
    let mut start = 0usize;
    while start < lines.len() && lines[start].trim_start_matches([' ', '\t']).is_empty() {
        start += 1;
        leading = leading.saturating_sub(1);
    }
    if start == lines.len() {
        return;
    }
    if spaced {
        heap.emit("\n");
    }
    for (index, line) in lines[start..].iter().enumerate() {
        let prefix = if index < leading {
            prompt
        } else {
            continue_prompt
        };
        heap.emit(prefix);
        if heap.io.native_encoding == r_core::locale::NativeEncoding::Latin1
            && let Ok(encoded) = super::native_encoding::translate_char_to_native(
                line.as_bytes(),
                r_core::intern::EncMark::Utf8,
                heap.io.native_encoding,
            )
        {
            heap.io.emit_bytes(&encoded);
        } else {
            heap.emit(line);
        }
        heap.emit("\n");
    }
}

fn srcref_line_span(heap: &Heap, srcref: ValueId) -> Option<(usize, usize)> {
    let Some(RObject::Integer(values)) = heap.object(srcref) else {
        return None;
    };
    if values.len() >= 8 {
        Some((values[6].max(0) as usize, values[7].max(0) as usize))
    } else if values.len() >= 3 {
        Some((values[0].max(0) as usize, values[2].max(0) as usize))
    } else {
        None
    }
}

/// GNU's source() deparse-echo behavior exactly — the expression deparsed
/// as a length-one expression vector so the outer expression() frame
/// shapes the width-break indentation, the frame itself stripped by
/// character position exactly as substr(dep, 12L, 1e6L) arranges, the
/// prompt and continuation prefixes applied before the max.deparse.length
/// truncation exactly as base::source arranges.
struct EchoConfig<'a> {
    prompt: &'a str,
    continue_prompt: &'a str,
    width_cutoff: usize,
    control: u32,
    max_deparse_length: usize,
    spaced: bool,
}

fn echo_deparsed_expression(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    expr: ValueId,
    config: &EchoConfig<'_>,
) {
    let wrapped = heap.alloc(RObject::Expression(vec![expr]));
    let flat = r_core::print::deparse_with_width_control(
        heap,
        interner,
        wrapped,
        false,
        config.width_cutoff,
        config.control,
    );
    let dep: String = flat.chars().skip(11).collect();
    let mut prefixed = String::with_capacity(dep.len() + config.prompt.len() + 2);
    prefixed.push_str(config.prompt);
    prefixed.push_str(&dep.replace('\n', &format!("\n{}", config.continue_prompt)));
    let nd = prefixed.chars().count().saturating_sub(1);
    emit_echo_text(heap, config, &prefixed, nd);
}

fn emit_echo_text(heap: &mut Heap, config: &EchoConfig<'_>, prefixed: &str, nd: usize) {
    let do_trunc = nd > config.max_deparse_length;
    let take = if do_trunc {
        config.max_deparse_length
    } else {
        nd
    };
    let shown: String = prefixed.chars().take(take).collect();
    if config.spaced {
        heap.emit("\n");
    }
    heap.emit(&shown);
    if do_trunc {
        // GNU's oddsd rule exactly — an odd delimiter count inside the
        // truncated text closes the open string before the truncation
        // marker exactly as base::source arranges.
        let quotes = shown.chars().filter(|c| *c == '"').count();
        if quotes % 2 == 1 {
            heap.emit(" ...\\\" ... [TRUNCATED] ");
        } else {
            heap.emit(" .... [TRUNCATED] ");
        }
    }
    heap.emit("\n");
}

/// Echo retained parse text once per physical line. GNU source.R uses
/// the first line number relative to the previous expression, even when
/// two expressions share a line and the continuation starts with blanks.
fn echo_saved_span(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    srcref: ValueId,
    lastshown: &mut usize,
    tail: bool,
    config: &EchoConfig<'_>,
) -> bool {
    let Some((first, last)) = srcref_line_span(heap, srcref) else {
        return false;
    };
    if last <= *lastshown {
        return true;
    }
    let Some(src) = get_attrib(heap, interner, srcref, "srcfile") else {
        return false;
    };
    let lines_sym = interner.intern_symbol("lines");
    let binding = r_core::env::lookup_in_frame(heap, src, lines_sym).or_else(|| {
        let original =
            r_core::env::lookup_in_frame(heap, src, interner.intern_symbol("original"))?.value;
        r_core::env::lookup_in_frame(heap, original, lines_sym)
    });
    let Some(binding) = binding else {
        return false;
    };
    let Some(RObject::String(lines)) = heap.object(binding.value) else {
        return false;
    };
    let end = last.min(lines.len());
    if *lastshown >= end {
        return false;
    }
    let mut start = *lastshown;
    *lastshown = last;
    while start < end
        && interner
            .string_text(lines[start])
            .trim_matches([' ', '\t'])
            .is_empty()
    {
        start += 1;
    }
    if start == end {
        return true;
    }
    let leading = if tail {
        end - start
    } else {
        first.min(end).saturating_sub(start)
    };
    // paste0 recycles the nonblank lines against the two rep.int
    // prefix counts when removing blanks makes the first count negative.
    let count = if tail {
        end - start
    } else {
        end - first.min(start)
    };
    let mut text = String::new();
    let mut chars = 0usize;
    for n in 0..count {
        let prefix = if n < leading {
            config.prompt
        } else {
            config.continue_prompt
        };
        let line = interner.string_text(lines[start + n % (end - start)]);
        for part in [if n == 0 { "" } else { "\n" }, prefix, line] {
            for ch in part
                .chars()
                .take((config.max_deparse_length + 1).saturating_sub(chars))
            {
                text.push(ch);
                chars += 1;
            }
        }
        if chars > config.max_deparse_length {
            break;
        }
    }
    if chars > 0 {
        emit_echo_text(heap, config, &text, chars);
    }
    true
}

/// The echo-control arguments source() and withAutoprint() share:
/// width.cutoff defaulting to 60 exactly as base::source, deparseCtrl
/// defaulting to bare showAttributes, max.deparse.length defaulting to
/// 150 with Inf arranging no truncation.
fn echo_control_args(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> Result<(usize, u32, usize), RSignal> {
    let mut width_cutoff = 60usize;
    let mut control: u32 = r_core::print::SHOWATTRIBUTES;
    let mut max_deparse_length = 150usize;
    let mut cursor = args;
    let mut seen = std::collections::HashSet::new();
    while cursor != ValueId::NIL && seen.insert(cursor) {
        let parts = match heap.object(cursor) {
            Some(RObject::Pairlist { car, cdr, tag }) => Some((*car, *cdr, *tag)),
            _ => None,
        };
        match parts {
            Some((car, cdr, tag)) => {
                let tag_name = match heap.object(tag) {
                    Some(RObject::Symbol { name, .. }) => {
                        Some(interner.symbol_name(*name).to_string())
                    }
                    _ => None,
                };
                match tag_name.as_deref() {
                    Some("width.cutoff") => {
                        let v = eval(heap, interner, car, caller_env)?;
                        let v = force_if_promise(heap, interner, v)?;
                        if let Ok(n) = first_real(heap, v)
                            && n.is_finite()
                        {
                            width_cutoff = (n as usize).max(1);
                        }
                    }
                    Some("max.deparse.length") => {
                        let v = eval(heap, interner, car, caller_env)?;
                        let v = force_if_promise(heap, interner, v)?;
                        if let Ok(n) = first_real(heap, v) {
                            max_deparse_length = if n.is_finite() {
                                (n as usize).min(1_000_000_000)
                            } else {
                                usize::MAX / 2
                            };
                        }
                    }
                    Some("deparseCtrl") => {
                        let v = eval(heap, interner, car, caller_env)?;
                        let v = force_if_promise(heap, interner, v)?;
                        control = super::printing::deparse_control_bits(heap, interner, v)?;
                    }
                    _ => {}
                }
                cursor = cdr;
            }
            _ => break,
        }
    }
    Ok((width_cutoff, control, max_deparse_length))
}

/// source/sys.source — parse the file through the native parser and
/// evaluate each expression in sequence, output visibility suppressed
/// exactly as GNU. sys.source targets the explicit environment.
pub fn source_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    sys_form: bool,
) -> EvalResult {
    // GNU's expr arrangement exactly — a list of language objects evaluates
    // in place of file input, echo prefixing each with the prompt and
    // continuation lines exactly as source(echo = TRUE) arranges.
    let roots = heap.eval.eval_roots.frame();
    roots.protect(args);
    roots.protect(caller_env);
    let mut expr_input: Option<ValueId> = None;
    let mut echo = false;
    let mut print_eval: Option<bool> = None;
    let mut exprs_local: Option<ValueId> = None;
    {
        let mut cursor = args;
        let mut seen = std::collections::HashSet::new();
        while cursor != ValueId::NIL && seen.insert(cursor) {
            let parts = match heap.object(cursor) {
                Some(RObject::Pairlist { car, cdr, tag }) => Some((*car, *cdr, *tag)),
                _ => None,
            };
            match parts {
                Some((car, cdr, tag)) => {
                    let tag_name = match heap.object(tag) {
                        Some(RObject::Symbol { name, .. }) => {
                            Some(interner.symbol_name(*name).to_string())
                        }
                        _ => None,
                    };
                    if let Some(tname) = tag_name {
                        if tname == "expr" || tname == "exprs" {
                            let evaluated = eval(heap, interner, car, caller_env)?;
                            expr_input =
                                Some(roots.protect(force_if_promise(heap, interner, evaluated)?));
                        } else if tname == "echo" {
                            let evaluated = eval(heap, interner, car, caller_env)?;
                            let evaluated = force_if_promise(heap, interner, evaluated)?;
                            echo = matches!(heap.object(evaluated), Some(RObject::Logical(v)) if v.first().copied().unwrap_or(0) != 0);
                        } else if tname == "print.eval" {
                            let evaluated = eval(heap, interner, car, caller_env)?;
                            let evaluated = force_if_promise(heap, interner, evaluated)?;
                            print_eval = Some(
                                matches!(heap.object(evaluated), Some(RObject::Logical(v)) if v.first().copied().unwrap_or(0) != 0),
                            );
                        } else if tname == "local" {
                            let evaluated = eval(heap, interner, car, caller_env)?;
                            let evaluated = force_if_promise(heap, interner, evaluated)?;
                            exprs_local = Some(roots.protect(evaluated));
                        }
                    }
                    cursor = cdr;
                }
                _ => break,
            }
        }
    }
    let print_eval = print_eval.unwrap_or(echo);
    if let Some(expr_value) = expr_input {
        let mut exprs: Vec<ValueId> = Vec::new();
        match heap.object(expr_value) {
            Some(RObject::List(items)) => exprs = items.clone(),
            Some(RObject::Expression(items)) => exprs = items.clone(),
            _ => exprs.push(expr_value),
        }
        let option_text =
            |heap: &Heap, interner: &mut SymbolInterner, name: &str, default: &str| -> String {
                lookup_option(heap, interner, name)
                    .and_then(|v| match heap.object(v) {
                        Some(RObject::String(vals)) if !vals.is_empty() => {
                            Some(interner.string_text(vals[0]).to_string())
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| default.to_string())
            };
        let mut prompt = option_text(heap, interner, "prompt", "> ");
        let mut continue_prompt = option_text(heap, interner, "continue", "+ ");
        let mut spaced = false;
        let mut skip = 0;
        if echo {
            for (arg, tag) in raw_args_tagged(heap, args) {
                let name = pairlist_tag_text(heap, interner, tag);
                if !matches!(
                    name.as_str(),
                    "prompt.echo" | "continue.echo" | "spaced" | "skip.echo"
                ) {
                    continue;
                }
                let value = eval(heap, interner, arg, caller_env)?;
                let value = force_if_promise(heap, interner, value)?;
                match name.as_str() {
                    "prompt.echo" => {
                        prompt = string_operand(heap, interner, value).unwrap_or_default()
                    }
                    "continue.echo" => {
                        continue_prompt = string_operand(heap, interner, value).unwrap_or_default()
                    }
                    "spaced" => spaced = logical_scalar(heap, value),
                    _ => skip = first_real(heap, value)? as usize,
                }
            }
        }
        let (width_cutoff, deparse_control, max_deparse_length) =
            echo_control_args(heap, interner, args, caller_env)?;
        // GNU's envir rule exactly — isTRUE(local) evaluating in the
        // caller, an environment in place, and every other shape in the
        // global environment exactly as base::source arranges.
        let target_env = match exprs_local {
            Some(v) if matches!(heap.object(v), Some(RObject::Environment { .. })) => v,
            Some(v) if matches!(heap.object(v), Some(RObject::Logical(l)) if l.first().copied().unwrap_or(0) != 0) => {
                caller_env
            }
            _ => {
                let global_sym = interner.intern_symbol(".GlobalEnv");
                r_core::env::lookup(heap, caller_env, global_sym)
                    .map(|(_, b)| b.value)
                    .unwrap_or(caller_env)
            }
        };
        let mut last = ValueId::NIL;
        let mut last_visible = false;
        let mut ran_any = false;
        let refs = get_attrib(heap, interner, expr_value, "srcref")
            .and_then(|id| match heap.object(id) {
                Some(RObject::List(refs)) => Some(refs.clone()),
                _ => None,
            })
            .unwrap_or_default();
        let tail = get_attrib(heap, interner, expr_value, "wholeSrcref");
        let config = EchoConfig {
            prompt: &prompt,
            continue_prompt: &continue_prompt,
            width_cutoff,
            control: deparse_control,
            max_deparse_length,
            spaced,
        };
        let mut lastshown = refs
            .first()
            .and_then(|&r| srcref_line_span(heap, r))
            .map_or(0, |(_, end)| skip.min(end.saturating_sub(1)));
        for (index, expr) in exprs.into_iter().enumerate() {
            if echo
                && !refs.get(index).is_some_and(|&r| {
                    echo_saved_span(heap, interner, r, &mut lastshown, false, &config)
                })
            {
                echo_deparsed_expression(heap, interner, expr, &config);
            }
            ran_any = true;
            let prev_srcref = heap.eval.current_srcref;
            if let Some(&srcref) = refs.get(index)
                && srcref != ValueId::NIL
            {
                heap.eval.current_srcref = srcref;
            }
            let eval_res = eval(heap, interner, expr, target_env);
            heap.eval.current_srcref = prev_srcref;
            last = eval_res?;
            if let Ok(forced) = force_if_promise(heap, interner, last) {
                last = forced;
            }
            last_visible = heap.eval.visible;
            if print_eval && heap.eval.visible {
                let forced = heap.alloc(RObject::Promise {
                    expr: last,
                    env: target_env,
                    value: last,
                });
                let print_args = heap.alloc(RObject::Pairlist {
                    car: forced,
                    cdr: ValueId::NIL,
                    tag: ValueId::NIL,
                });
                let _ = call_primitive(heap, interner, PRINT, print_args, target_env)?;
            }
        }
        if echo && let Some(tail) = tail {
            echo_saved_span(heap, interner, tail, &mut lastshown, true, &config);
        }
        heap.eval.visible = false;
        // GNU's invisible(yy) exactly — source answers the final
        // withVisible() pair as a named list, NULL when no expression ran.
        if !ran_any {
            return Ok(ValueId::NIL);
        }
        let vis = heap.alloc(RObject::Logical(vec![i32::from(last_visible)]));
        let pair = heap.alloc(RObject::List(vec![last, vis]));
        let names_obj = heap.alloc(RObject::String(vec![
            interner.intern_string("value"),
            interner.intern_string("visible"),
        ]));
        return copy_with_attrib(heap, interner, pair, "names", names_obj).map_err(Into::into);
    }
    let bound = bind_formals(heap, interner, args, caller_env, &["file", "envir"])?;
    let file_val = bound[0]
        .ok_or(EvalError::TypeError("source requires a file"))
        .map_err(RSignal::from)?;
    let path = string_operand(heap, interner, file_val).unwrap_or_default();
    // GNU's local, chdir, prompt.echo, continue.echo, skip.echo, and
    // keep.source options exactly as base::source arranges.
    let mut local_env: Option<ValueId> = None;
    let mut local_is_true = false;
    let mut local_is_false = false;
    let mut chdir = false;
    let mut keep_source_arg: Option<bool> = None;
    let mut prompt_echo_arg: Option<String> = None;
    let mut continue_echo_arg: Option<String> = None;
    let mut skip_echo: usize = 0;
    let mut toplevel_env_arg: Option<ValueId> = None;
    {
        let mut cursor = args;
        let mut pos_idx = 0usize;
        let mut seen = std::collections::HashSet::new();
        while cursor != ValueId::NIL && seen.insert(cursor) {
            let parts = match heap.object(cursor) {
                Some(RObject::Pairlist { car, cdr, tag }) => Some((*car, *cdr, *tag)),
                _ => None,
            };
            match parts {
                Some((car, cdr, tag)) => {
                    let tag_name = match heap.object(tag) {
                        Some(RObject::Symbol { name, .. }) => {
                            Some(interner.symbol_name(*name).to_string())
                        }
                        _ => None,
                    };
                    let effective_tag = if let Some(ref t) = tag_name {
                        Some(t.as_str())
                    } else {
                        let p = pos_idx;
                        pos_idx += 1;
                        if !sys_form && p == 1 {
                            Some("local")
                        } else {
                            None
                        }
                    };
                    match effective_tag {
                        Some("local") => {
                            let v = eval(heap, interner, car, caller_env)?;
                            let v = force_if_promise(heap, interner, v)?;
                            if matches!(heap.object(v), Some(RObject::Environment { .. })) {
                                local_env = Some(v);
                            } else if let Some(RObject::Logical(vals)) = heap.object(v) {
                                if vals.first().copied().unwrap_or(0) != 0 {
                                    local_is_true = true;
                                } else {
                                    local_is_false = true;
                                }
                            }
                        }
                        Some("chdir") => {
                            let v = eval(heap, interner, car, caller_env)?;
                            let v = force_if_promise(heap, interner, v)?;
                            chdir = matches!(heap.object(v), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(0) != 0);
                        }
                        Some("keep.source") => {
                            let v = eval(heap, interner, car, caller_env)?;
                            let v = force_if_promise(heap, interner, v)?;
                            if let Some(RObject::Logical(vals)) = heap.object(v) {
                                keep_source_arg = Some(vals.first().copied().unwrap_or(0) != 0);
                            }
                        }
                        Some("prompt.echo") => {
                            let v = eval(heap, interner, car, caller_env)?;
                            let v = force_if_promise(heap, interner, v)?;
                            if let Some(s) = string_operand(heap, interner, v) {
                                prompt_echo_arg = Some(s);
                            }
                        }
                        Some("continue.echo") => {
                            let v = eval(heap, interner, car, caller_env)?;
                            let v = force_if_promise(heap, interner, v)?;
                            if let Some(s) = string_operand(heap, interner, v) {
                                continue_echo_arg = Some(s);
                            }
                        }
                        Some("toplevel.env") if sys_form => {
                            let v = eval(heap, interner, car, caller_env)?;
                            toplevel_env_arg = Some(force_if_promise(heap, interner, v)?);
                        }
                        Some("skip.echo") => {
                            let v = eval(heap, interner, car, caller_env)?;
                            let v = force_if_promise(heap, interner, v)?;
                            if let Ok(n) = first_real(heap, v)
                                && n.is_finite()
                                && n > 0.0
                            {
                                skip_echo = n as usize;
                            }
                        }
                        _ => {}
                    }
                    cursor = cdr;
                }
                _ => break,
            }
        }
    }
    if chdir && !heap.io.browser_files_enabled && heap.io.path_policy.is_none() {
        system::require_host_process(heap)?;
    }
    let content = r_core::vfile::read_to_string(heap, &path)
        .map_err(|e| RSignal::from(EvalError::Condition(format!("cannot open file: {e}"))))?;
    let target_env = if let Some(env) = local_env {
        env
    } else if sys_form {
        bound[1].unwrap_or(caller_env)
    } else if local_is_true {
        caller_env
    } else if local_is_false || !sys_form {
        let global_sym = interner.intern_symbol(".GlobalEnv");
        r_core::env::lookup(heap, caller_env, global_sym)
            .map(|(_, b)| b.value)
            .unwrap_or(caller_env)
    } else {
        caller_env
    };
    // GNU reads file input as text lines: CR, LF and CRLF all terminate
    // source lines, and source(echo=TRUE) echoes those original lines when
    // keep.source retained them. Normalize the parser input to the same
    // logical newline convention before position collection.
    let content = normalize_source_newlines(&content);
    let source_lines = source_line_vector(&content);
    roots.protect(target_env);
    let keep_source = keep_source_arg.unwrap_or_else(|| {
        let option = if sys_form {
            "keep.source.pkgs"
        } else {
            "keep.source"
        };
        lookup_option(heap, interner, option).is_some_and(|v| logical_scalar(heap, v))
    });
    // echo controls display only. Even quiet files can define functions
    // whose source locations are needed after source() has returned.
    let (expressions, srcrefs, whole_srcref) = if keep_source {
        let srcfile = super::evaluation::make_srcfilecopy(
            heap,
            interner,
            &path,
            &source_lines,
            true,
            &content,
        );
        let mut parser = r_core::parser::Parser::new(&content, heap, interner);
        parser.set_srcfile(srcfile);
        parser.set_file_input(true);
        let parsed = parser
            .parse_with_srcrefs(None)
            .map_err(|error| RSignal::from(EvalError::Condition(error.0)))?;
        // Includes the saved spans used for echo after an explicit gc().
        roots.protect(parsed);
        let expressions = match heap.object(parsed) {
            Some(RObject::Expression(items)) => items.clone(),
            _ => Vec::new(),
        };
        let refs = get_attrib(heap, interner, parsed, "srcref")
            .and_then(|id| match heap.object(id) {
                Some(RObject::List(items)) => Some(items.clone()),
                _ => None,
            })
            .unwrap_or_default();
        let whole = get_attrib(heap, interner, parsed, "wholeSrcref");
        (expressions, refs, whole)
    } else {
        let expressions = r_core::parser::parse_native_expressions(&content, heap, interner)
            .map_err(|error| RSignal::from(EvalError::Condition(error.0)))?;
        for expression in &expressions {
            roots.protect(*expression);
        }
        (expressions, Vec::new(), None)
    };
    // The directory move surrounds only the evaluation exactly as GNU — the
    // original working directory restoring afterward even through errors.
    let browser_wd = if chdir && heap.io.browser_files_enabled {
        let absolute = r_core::vfile::browser_absolute(heap, &path)
            .map_err(|_| EvalError::TypeError("cannot change working directory"))?;
        let (parent, _) = absolute.rsplit_once('/').unwrap_or(("", ""));
        Some(
            r_core::vfile::browser_setwd(heap, if parent.is_empty() { "/" } else { parent })
                .map_err(|_| EvalError::TypeError("cannot change working directory"))?,
        )
    } else {
        None
    };
    let (previous_policy_wd, previous_wd) = if chdir && !heap.io.browser_files_enabled {
        if let Some(policy) = &mut heap.io.path_policy {
            let previous = match std::path::Path::new(&path).parent() {
                Some(parent) if !parent.as_os_str().is_empty() => {
                    let parent = parent
                        .to_str()
                        .ok_or(EvalError::TypeError("cannot change working directory"))?;
                    Some(
                        policy
                            .set_working_directory(parent)
                            .map_err(|_| EvalError::TypeError("cannot change working directory"))?,
                    )
                }
                _ => None,
            };
            (previous, None)
        } else {
            system::require_host_process(heap)?;
            let prior = std::env::current_dir()
                .map_err(|_| EvalError::TypeError("cannot determine working directory"))?;
            if let Some(parent) = std::path::Path::new(&path).parent()
                && !parent.as_os_str().is_empty()
            {
                std::env::set_current_dir(parent)
                    .map_err(|_| EvalError::TypeError("cannot change working directory"))?;
            }
            (None, Some(prior))
        }
    } else {
        (None, None)
    };
    let option_text = |heap: &Heap, interner: &mut SymbolInterner, name: &str, default: &str| {
        lookup_option(heap, interner, name)
            .and_then(|v| match heap.object(v) {
                Some(RObject::String(vals)) if !vals.is_empty() => {
                    Some(interner.string_text(vals[0]).to_string())
                }
                _ => None,
            })
            .unwrap_or_else(|| default.to_string())
    };
    let prompt = prompt_echo_arg.unwrap_or_else(|| option_text(heap, interner, "prompt", "> "));
    let continue_prompt =
        continue_echo_arg.unwrap_or_else(|| option_text(heap, interner, "continue", "+ "));
    // GNU's sys.source sets options(topLevelEnvironment = toplevel.env) so
    // methods:::.requirePackage resolves package metadata in the target env
    // (package.skeleton, reg-packages.R:47).
    let previous_toplevel_env = if sys_form {
        let toplevel = toplevel_env_arg.unwrap_or(target_env);
        roots.protect(toplevel);
        let prev = heap
            .eval
            .options
            .iter()
            .position(|(name, _)| name == "topLevelEnvironment")
            .map(|idx| std::mem::replace(&mut heap.eval.options[idx].1, toplevel));
        if prev.is_none() {
            heap.eval
                .options
                .push(("topLevelEnvironment".to_string(), toplevel));
        }
        Some(prev)
    } else {
        None
    };
    // Keep every fallible step inside the scope so failures in echo,
    // forcing or printing also restore the caller's directory and options.
    let result = (|| -> Result<_, RSignal> {
        let mut last_result = None;
        let mut lastshown = skip_echo;
        let iterations = expressions.len() + usize::from(echo);
        for index in 0..iterations {
            let tail = index >= expressions.len();
            if echo {
                let srcref = if tail {
                    whole_srcref
                } else {
                    srcrefs.get(index).copied()
                };
                if let Some((firstl, lastl)) = srcref.and_then(|id| srcref_line_span(heap, id)) {
                    if lastshown < lastl {
                        let end = lastl.min(source_lines.len());
                        if lastshown < end {
                            let dep = &source_lines[lastshown..end];
                            let leading = if tail {
                                dep.len()
                            } else {
                                firstl.saturating_sub(lastshown)
                            };
                            emit_source_echo_lines(
                                heap,
                                dep,
                                leading,
                                &prompt,
                                &continue_prompt,
                                true,
                            );
                        }
                        lastshown = lastl;
                    }
                } else if !tail {
                    let (width_cutoff, deparse_control, max_deparse_length) =
                        echo_control_args(heap, interner, args, caller_env)?;
                    echo_deparsed_expression(
                        heap,
                        interner,
                        expressions[index],
                        &EchoConfig {
                            prompt: &prompt,
                            continue_prompt: &continue_prompt,
                            width_cutoff,
                            control: deparse_control,
                            max_deparse_length,
                            spaced: true,
                        },
                    );
                }
            }
            if tail {
                break;
            }
            let value = eval(heap, interner, expressions[index], target_env)?;
            let last = force_if_promise(heap, interner, value)?;
            last_result = Some((last, heap.eval.visible));
            if echo && print_eval && heap.eval.visible {
                let forced = heap.alloc(RObject::Promise {
                    expr: last,
                    env: target_env,
                    value: last,
                });
                let print_args = heap.alloc(RObject::Pairlist {
                    car: forced,
                    cdr: ValueId::NIL,
                    tag: ValueId::NIL,
                });
                let _ = call_primitive(heap, interner, PRINT, print_args, target_env)?;
            }
        }
        Ok(last_result)
    })();
    if let Some(prior) = browser_wd {
        r_core::vfile::browser_setwd(heap, &prior)
            .map_err(|_| EvalError::TypeError("cannot restore working directory"))?;
    }
    if let Some(previous) = previous_toplevel_env {
        match previous {
            Some(old_val) => {
                if let Some(entry) = heap
                    .eval
                    .options
                    .iter_mut()
                    .find(|(name, _)| name == "topLevelEnvironment")
                {
                    entry.1 = old_val;
                }
            }
            None => {
                heap.eval
                    .options
                    .retain(|(name, _)| name != "topLevelEnvironment");
            }
        }
    }
    if let Some(prior) = previous_policy_wd
        && let Some(policy) = &mut heap.io.path_policy
    {
        policy
            .set_working_directory(&prior)
            .map_err(|_| EvalError::TypeError("cannot restore working directory"))?;
    }
    if let Some(prior) = previous_wd {
        std::env::set_current_dir(prior)
            .map_err(|_| EvalError::TypeError("cannot restore working directory"))?;
    }
    heap.eval.visible = false;
    let Some((last, last_visible)) = result? else {
        return Ok(ValueId::NIL);
    };
    let vis = heap.alloc(RObject::Logical(vec![i32::from(last_visible)]));
    let pair = heap.alloc(RObject::List(vec![last, vis]));
    let names_obj = heap.alloc(RObject::String(vec![
        interner.intern_string("value"),
        interner.intern_string("visible"),
    ]));
    copy_with_attrib(heap, interner, pair, "names", names_obj).map_err(Into::into)
}

pub(super) fn lib_paths_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let count = raw_args(heap, args).len();
    if count != 0 {
        let operands = eval_args(heap, interner, args, caller_env, count)?;
        // Only the virtual store accepts roots declared before file upload.
        // Native sessions must never start searching an absent host path.
        let requested = if heap.io.browser_files_enabled && count == 2 {
            operands[1]
        } else {
            operands[0]
        };
        let mut paths = string_vec(heap, interner, requested);
        let mut seen = std::collections::HashSet::new();
        paths.retain(|path| !path.is_empty() && path != "\0NA" && seen.insert(path.clone()));
        heap.packages.lib_paths = paths;
        heap.eval.visible = false;
    }
    let out: Vec<r_core::intern::InternedStr> = heap
        .packages
        .lib_paths
        .iter()
        .filter(|path| {
            !heap.io.browser_files_enabled || super::system::virtual_dir_exists(heap, path)
        })
        .map(|p| interner.intern_string(p))
        .collect();
    Ok(heap.alloc(RObject::String(out)))
}

pub(super) fn system_file_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's system.file(..., package = "base", lib.loc = NULL, mustWork = FALSE):
    // join all `...` components onto the located package root with file.path
    // recycling semantics, keep only existing paths (or "" when none match),
    // and error when mustWork = TRUE finds nothing.
    let mut positional: Vec<ValueId> = Vec::new();
    let mut package = "base".to_string();
    let mut package_len = 1usize;
    let mut lib_loc: Option<Vec<String>> = None;
    let mut must_work = false;
    let mut cursor = args;
    for _ in 0..1000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let tname = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let vpre = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, vpre)?;
        match tname.as_deref() {
            Some("package") => {
                let items = string_vec(heap, interner, v);
                package_len = items.len();
                package = items.into_iter().next().unwrap_or_default();
            }
            Some("lib.loc") => {
                if v != ValueId::NIL && !matches!(heap.object(v), Some(RObject::Nil)) {
                    let libs = string_vec(heap, interner, v);
                    if !libs.is_empty() {
                        lib_loc = Some(libs);
                    }
                }
            }
            Some("mustWork") => {
                must_work = logical_scalar(heap, v);
            }
            _ => positional.push(v),
        }
        cursor = next;
    }
    if package_len != 1 {
        return Err(EvalError::Condition("'package' must be of length 1".to_string()).into());
    }
    let empty = interner.intern_string("");
    let baked_root = |package: &str| -> Option<String> {
        if !package.starts_with(|c: char| c.is_ascii_alphabetic())
            || !package
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.')
            || !crate::assets::BAKED_PACKAGES
                .iter()
                .any(|(name, _)| *name == package)
        {
            return None;
        }
        let root = format!("{}/{package}", crate::assets::BAKED_LIBRARY_ROOT);
        r_core::vfile::file_exists(heap, &format!("{root}/DESCRIPTION")).then_some(root)
    };
    let search_libs = lib_loc
        .as_deref()
        .unwrap_or(heap.packages.lib_paths.as_slice());
    let pkg_root = source::directory(heap, &package, search_libs).or_else(|| {
        if lib_loc.is_none() {
            baked_root(&package)
        } else {
            None
        }
    });
    let Some(pkg_root) = pkg_root else {
        if must_work {
            return Err(EvalError::Condition("no file found".to_string()).into());
        }
        return Ok(heap.alloc(RObject::String(vec![empty])));
    };
    if positional.is_empty() {
        return Ok(heap.alloc(RObject::String(vec![interner.intern_string(&pkg_root)])));
    }
    let cols: Vec<Vec<String>> = positional
        .iter()
        .map(|&v| string_vec(heap, interner, v))
        .collect();
    let max_len = cols.iter().map(Vec::len).max().unwrap_or(0);
    if max_len == 0 || cols.iter().any(Vec::is_empty) {
        if must_work {
            return Err(EvalError::Condition("no file found".to_string()).into());
        }
        return Ok(heap.alloc(RObject::String(vec![empty])));
    }
    let mut found: Vec<r_core::intern::InternedStr> = Vec::new();
    for idx in 0..max_len {
        let mut joined = pkg_root.clone();
        for col in &cols {
            let part = &col[idx % col.len()];
            joined.push('/');
            joined.push_str(part);
        }
        if r_core::vfile::file_exists(heap, &joined) {
            found.push(interner.intern_string(&joined));
        }
    }
    if found.is_empty() {
        if must_work {
            return Err(EvalError::Condition("no file found".to_string()).into());
        }
        Ok(heap.alloc(RObject::String(vec![empty])))
    } else {
        Ok(heap.alloc(RObject::String(found)))
    }
}
