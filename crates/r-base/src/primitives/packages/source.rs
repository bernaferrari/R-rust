//! Read provisioned source packages through the session filesystem.

use super::*;
use r_core::{env, heap::NamespaceS3Method, vfile};
use std::collections::BTreeMap;

struct Dependency {
    package: String,
    requirement: Option<(String, String)>,
}

pub(in crate::primitives) fn directory(
    heap: &Heap,
    package: &str,
    roots: &[String],
) -> Option<String> {
    if !package.starts_with(|c: char| c.is_ascii_alphabetic())
        || !package
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.')
    {
        return None;
    }
    roots
        .iter()
        .map(|root| format!("{}/{package}", root.trim_end_matches('/')))
        .find(|dir| vfile::file_exists(heap, &format!("{dir}/DESCRIPTION")))
        .or_else(|| {
            // GNU always searches the system library after user libraries.
            // The pure world's system library is resident rather than host-
            // backed; its DESCRIPTION files are provisioned at bootstrap.
            let dir = format!("{}/{package}", crate::assets::BAKED_LIBRARY_ROOT);
            vfile::file_exists(heap, &format!("{dir}/DESCRIPTION")).then_some(dir)
        })
}

fn description(heap: &Heap, dir: &str) -> Result<BTreeMap<String, String>, RSignal> {
    let source = vfile::read_to_string(heap, &format!("{dir}/DESCRIPTION")).map_err(|error| {
        EvalError::Condition(format!("cannot read package DESCRIPTION: {error}"))
    })?;
    let mut fields = BTreeMap::<String, String>::new();
    let mut current = None;
    for line in source.lines() {
        if line.starts_with(char::is_whitespace) {
            if let Some(value) = current.and_then(|key| fields.get_mut(key)) {
                value.push(' ');
                value.push_str(line.trim());
            }
        } else if let Some((key, value)) = line.split_once(':') {
            current = Some(key);
            fields.insert(key.to_owned(), value.trim().to_owned());
        }
    }
    Ok(fields)
}

pub(super) fn installed_version(
    heap: &Heap,
    interner: &mut SymbolInterner,
    package: &str,
    roots: Option<&[String]>,
) -> Result<String, RSignal> {
    if let Some(dir) = directory(heap, package, roots.unwrap_or(&heap.packages.lib_paths)) {
        return description(heap, &dir)?
            .remove("Version")
            .ok_or(EvalError::TypeError("missing package Version").into());
    }
    if roots.is_none() {
        if package == "base" {
            return Ok(r_core::compatibility_target::NUMERIC_VERSION.to_owned());
        }
        if let Some(namespace) = heap
            .packages
            .namespace_runtime
            .get(package)
            .and_then(|runtime| runtime.namespace_env)
            && let Some(version) = namespace_version(heap, interner, namespace)
        {
            return Ok(version);
        }
    }
    Err(package_not_found_condition(package))
}

fn dependencies(field: Option<&String>) -> Vec<Dependency> {
    field
        .into_iter()
        .flat_map(|value| value.split(','))
        .filter_map(|part| {
            let (name, requirement) = match part.split_once('(') {
                Some((name, clause)) => (
                    name,
                    clause
                        .trim_end_matches(')')
                        .split_whitespace()
                        .collect::<Vec<_>>(),
                ),
                None => (part, Vec::new()),
            };
            let name = name.trim();
            (!name.is_empty()).then(|| Dependency {
                package: name.to_owned(),
                requirement: match requirement.as_slice() {
                    [op, version] => Some(((*op).to_owned(), (*version).to_owned())),
                    _ => None,
                },
            })
        })
        .collect()
}

fn components(version: &str) -> Option<Vec<i32>> {
    let mut result = version
        .split(['.', '-'])
        .map(str::parse::<i32>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    while result.last() == Some(&0) {
        result.pop();
    }
    Some(result)
}

fn fulfills(current: &str, op: &str, required: &str) -> bool {
    let Some(current) = components(current) else {
        return false;
    };
    let Some(required) = components(required) else {
        return false;
    };
    match op {
        "==" => current == required,
        "!=" => current != required,
        ">=" => current >= required,
        "<=" => current <= required,
        ">" => current > required,
        "<" => current < required,
        _ => false,
    }
}

pub(super) fn namespace_version(
    heap: &Heap,
    interner: &mut SymbolInterner,
    namespace: ValueId,
) -> Option<String> {
    let spec = namespace_metadata(heap, interner, namespace, "spec")?;
    string_vec(heap, interner, spec).get(1).cloned()
}

pub(super) fn version_requirement(
    heap: &Heap,
    interner: &mut SymbolInterner,
    value: ValueId,
) -> Result<Option<(String, String)>, RSignal> {
    if value == ValueId::NIL {
        return Ok(None);
    }
    let Some(RObject::List(fields)) = heap.object(value) else {
        return Err(EvalError::TypeError("invalid 'versionCheck' argument").into());
    };
    let names = get_attrib(heap, interner, value, "names")
        .map(|names| string_vec(heap, interner, names))
        .unwrap_or_default();
    let field = |name| {
        names
            .iter()
            .position(|item| item == name)
            .and_then(|i| fields.get(i).copied())
    };
    let op = field("op").and_then(|id| string_operand(heap, interner, id));
    let version = field("version").and_then(|id| match heap.object(id) {
        Some(RObject::List(parts)) => match heap.object(*parts.first()?) {
            Some(RObject::Integer(values)) => Some(
                values
                    .iter()
                    .map(i32::to_string)
                    .collect::<Vec<_>>()
                    .join("."),
            ),
            _ => None,
        },
        _ => string_operand(heap, interner, id),
    });
    match (op, version) {
        (Some(op), Some(version)) => Ok(Some((op, version))),
        _ => Err(EvalError::TypeError("invalid 'versionCheck' argument").into()),
    }
}

pub(super) fn check_version(
    package: &str,
    version: &str,
    requirement: Option<&(String, String)>,
    loaded: bool,
) -> Result<(), RSignal> {
    if let Some((op, required)) = requirement
        && !fulfills(version, op, required)
    {
        let state = if loaded {
            "already loaded"
        } else {
            "being loaded"
        };
        return Err(EvalError::Condition(format!(
            "namespace '{package}' {version} is {state}, but {op} {required} is required"
        ))
        .into());
    }
    Ok(())
}

#[derive(Default)]
struct Directives {
    exports: Vec<String>,
    imports: Vec<(String, Vec<String>)>,
    dynlibs: Vec<DynlibDirective>,
    s3methods: Vec<NamespaceS3Method>,
}

struct DynlibDirective {
    name: Option<String>,
    registration: bool,
}

fn namespace_atom_text(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> Option<String> {
    match heap.object(value) {
        Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_owned()),
        Some(RObject::String(strings)) if strings.len() == 1 => {
            Some(interner.string_text(strings[0]).to_owned())
        }
        _ => None,
    }
}

fn namespace_tag_text(heap: &Heap, interner: &SymbolInterner, tag: ValueId) -> Option<String> {
    match heap.object(tag) {
        Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_owned()),
        _ => None,
    }
}

fn namespace_literal_true(heap: &Heap, interner: &SymbolInterner, value: ValueId) -> bool {
    match heap.object(value) {
        Some(RObject::Logical(values)) => values.first().copied().unwrap_or(0) != 0,
        Some(RObject::Symbol { name, .. }) => matches!(interner.symbol_name(*name), "TRUE" | "T"),
        _ => false,
    }
}

fn directives(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    source: &str,
) -> Result<Directives, RSignal> {
    let calls = r_core::parser::parse_native_expressions(source, heap, interner)
        .map_err(|error| EvalError::Condition(format!("invalid NAMESPACE: {error}")))?;
    let mut result = Directives::default();
    for call in calls {
        let Some(RObject::Language { car, cdr, .. }) = heap.object(call) else {
            continue;
        };
        let Some(RObject::Symbol { name, .. }) = heap.object(*car) else {
            continue;
        };
        let directive = interner.symbol_name(*name).to_owned();
        if directive == "useDynLib" {
            let name = pairlist_parts(heap, *cdr)
                .and_then(|(arg, _, _)| namespace_atom_text(heap, interner, arg));
            let mut registration = false;
            let mut args = *cdr;
            while let Some((arg, next, tag)) = pairlist_parts(heap, args) {
                if namespace_tag_text(heap, interner, tag).as_deref() == Some(".registration") {
                    registration = namespace_literal_true(heap, interner, arg);
                }
                args = next;
            }
            result.dynlibs.push(DynlibDirective { name, registration });
            continue;
        }
        if !matches!(
            directive.as_str(),
            "export" | "import" | "importFrom" | "S3method"
        ) {
            continue;
        }
        let mut names = Vec::new();
        let mut provider = None;
        let mut args = *cdr;
        while let Some((arg, next, tag)) = pairlist_parts(heap, args) {
            // S3method's triple is positional in package NAMESPACE files.
            // Named export/import forms are not part of GNU's grammar here.
            if namespace_tag_text(heap, interner, tag).is_some() {
                return Err(EvalError::TypeError("invalid NAMESPACE directive").into());
            }
            // S3method(pkg::generic, class) names a namespace, not an
            // expression to evaluate while parsing untrusted metadata.
            let arg = if directive == "S3method"
                && names.is_empty()
                && let Some(RObject::Language { car, cdr, .. }) = heap.object(arg)
                && namespace_atom_text(heap, interner, *car).as_deref() == Some("::")
                && let Some((pkg, tail, _)) = pairlist_parts(heap, *cdr)
                && let Some((generic, ValueId::NIL, _)) = pairlist_parts(heap, tail)
            {
                provider = Some(
                    namespace_atom_text(heap, interner, pkg)
                        .ok_or(EvalError::TypeError("invalid S3 method provider"))?,
                );
                generic
            } else {
                arg
            };
            let Some(name) = namespace_atom_text(heap, interner, arg) else {
                return Err(EvalError::TypeError("invalid NAMESPACE directive").into());
            };
            names.push(name);
            args = next;
        }
        match directive.as_str() {
            "export" => result.exports.extend(names),
            "import" => result
                .imports
                .extend(names.into_iter().map(|name| (name, Vec::new()))),
            "S3method" => {
                if names.len() >= 2 {
                    result.s3methods.push(NamespaceS3Method {
                        provider,
                        generic: names[0].clone(),
                        class: names[1].clone(),
                        method: names.get(2).cloned(),
                    });
                }
            }
            _ => {
                let mut names = names.into_iter();
                if let Some(package) = names.next() {
                    result.imports.push((package, names.collect()));
                }
            }
        }
    }
    Ok(result)
}

fn install_dynlib_registrations(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    package: &str,
    namespace: ValueId,
    directives: Option<&Directives>,
) -> Result<(), RSignal> {
    if !directives.is_some_and(|directives| directives.dynlibs.iter().any(|lib| lib.registration)) {
        return Ok(());
    }
    for registration in crate::native_inventory::native_inventory_for_package(package) {
        let symbol = crate::packages::make_native_symbol_object(heap, interner, registration);
        env::define(
            heap,
            namespace,
            interner.intern_symbol(registration.binding),
            symbol,
        )
        .map_err(|_| EvalError::TypeError("cannot define package native routine"))?;
    }
    Ok(())
}

/// Register source-package S3 methods using the same decisive object GNU's
/// registerS3method uses: the closure environment of the generic as resolved
/// from the loading namespace. Foreign-generic methods consequently land in
/// the generic home's table (predict.polySpline in stats), while methods for
/// package-owned generics land in the package's own table.
fn register_s3_directives(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    namespace: ValueId,
    base: ValueId,
    rows: &[NamespaceS3Method],
) -> Result<(), RSignal> {
    let table_sym = interner.intern_symbol(".__S3MethodsTable__.");
    for row in rows {
        let method_name = row
            .method
            .clone()
            .unwrap_or_else(|| format!("{}.{}", row.generic, row.class));
        let method_sym = interner.intern_symbol(&method_name);
        let Some((_, method_binding)) = env::lookup(heap, namespace, method_sym) else {
            // GNU warns for a declared-but-missing method and continues the
            // namespace load. The warning surface is outside this low-level
            // loader; omitting the table entry preserves the operational part.
            continue;
        };
        let generic_namespace = if let Some(provider) = &row.provider {
            let Some(&target) = heap.packages.package_registry.get(provider) else {
                continue;
            };
            target
        } else {
            namespace
        };
        let generic_sym = interner.intern_symbol(&row.generic);
        let defenv = if matches!(
            row.generic.as_str(),
            "Math" | "Ops" | "matrixOps" | "Summary" | "Complex"
        ) {
            base
        } else if let Some((_, generic_binding)) = env::lookup(heap, generic_namespace, generic_sym)
        {
            let generic = force_if_promise(heap, interner, generic_binding.value)?;
            match heap.object(generic) {
                Some(RObject::Closure {
                    env: closure_env, ..
                }) => *closure_env,
                _ => base,
            }
        } else {
            base
        };
        let table = match env::lookup_in_frame(heap, defenv, table_sym) {
            Some(binding) => force_if_promise(heap, interner, binding.value)?,
            None => {
                let table = env::new_environment(heap, base);
                env::define(heap, defenv, table_sym, table)
                    .map_err(|_| EvalError::TypeError("cannot define S3 methods table"))?;
                table
            }
        };
        let registered_sym = interner.intern_symbol(&format!("{}.{}", row.generic, row.class));
        env::define(heap, table, registered_sym, method_binding.value)
            .map_err(|_| EvalError::TypeError("cannot register S3 method"))?;
        let home_package = heap
            .packages
            .package_registry
            .iter()
            .find_map(|(name, home)| (*home == defenv).then(|| name.clone()));
        if let Some(home_package) = home_package
            && let Some(runtime) = heap.packages.namespace_runtime.get_mut(&home_package)
        {
            runtime.s3methods_env = Some(table);
        }
    }
    Ok(())
}

// GNU looks up the requested package in lib.loc, then appends the
// session library path for its dependencies without changing .libPaths().
fn dependency_roots(heap: &Heap, roots: &[String]) -> Vec<String> {
    let mut paths = roots.to_vec();
    for root in &heap.packages.lib_paths {
        if !paths.contains(root) {
            paths.push(root.clone());
        }
    }
    paths
}

pub(super) fn attach_dependencies(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    package: &str,
    roots: &[String],
    caller_env: ValueId,
) -> Result<(), RSignal> {
    let Some(dir) = directory(heap, package, roots) else {
        return Ok(());
    };
    let roots = dependency_roots(heap, roots);
    let genv = heap.packages.global_env_id.unwrap_or(caller_env);
    let mut seen = std::collections::HashSet::from([package.to_owned()]);
    let mut pending = dependencies(description(heap, &dir)?.get("Depends"));
    // Resolve the entire graph before touching the search path. Using an
    // explicit stack keeps long or cyclic Depends chains off the wasm stack.
    let mut resolved = Vec::new();
    while let Some(dep) = pending.pop() {
        if dep.package == "R" {
            continue;
        }
        let ns = load_checked(
            heap,
            interner,
            &dep.package,
            &roots,
            dep.requirement.as_ref(),
        )?;
        if seen.insert(dep.package.clone()) {
            if let Some(dir) = directory(heap, &dep.package, &roots) {
                pending.extend(dependencies(description(heap, &dir)?.get("Depends")));
            }
            resolved.push((dep.package, ns));
        }
    }
    for (name, ns) in resolved.into_iter().rev() {
        if !search_path_names(heap, interner, genv).contains(&format!("package:{name}")) {
            attach_namespace_env(heap, interner, ns, caller_env, 2)?;
        }
    }
    Ok(())
}

pub(super) fn load_checked(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    package: &str,
    roots: &[String],
    requirement: Option<&(String, String)>,
) -> EvalResult {
    if let Some(namespace) = heap.packages.package_registry.get(package).copied() {
        if let Some(version) = namespace_version(heap, interner, namespace) {
            check_version(package, &version, requirement, true)?;
        }
        return Ok(namespace);
    }
    if heap.packages.namespace_runtime.contains_key(package) || package == "grid" {
        let namespace = load_namespace_impl(heap, interner, package)?;
        if let Some(version) = namespace_version(heap, interner, namespace) {
            check_version(package, &version, requirement, false)?;
        }
        return Ok(namespace);
    }
    let dir =
        directory(heap, package, roots).ok_or_else(|| package_not_found_condition(package))?;
    if !heap
        .packages
        .loading_source_packages
        .insert(package.to_owned())
    {
        return Err(EvalError::Condition(format!(
            "cyclic namespace dependency involving '{package}'"
        ))
        .into());
    }
    let roots = dependency_roots(heap, roots);
    let result = load(heap, interner, package, &dir, &roots, requirement);
    if result.is_err() {
        // Lazy databases register early to resolve namespace self references.
        // A failed import or export must not leave that partial identity cached.
        heap.packages.package_registry.remove(package);
        heap.packages
            .loaded_namespace_order
            .retain(|name| name != package);
        heap.packages.namespace_runtime.remove(package);
    }
    heap.packages.loading_source_packages.remove(package);
    result
}

/// Enumerate resident virtual files below one package R directory. The
/// built-in library is resident even in native sessions, where the browser
/// filesystem is not enabled wholesale; treat those provisioned bytes as
/// visible exactly as vfile::read_file already does for direct paths.
fn resident_virtual_files(heap: &Heap, dir: &str) -> Vec<String> {
    let absolute_prefix = format!("{}/", dir.trim_end_matches('/'));
    let canonical_prefix = absolute_prefix.trim_start_matches('/').to_owned();
    let mut out: Vec<String> = heap
        .io
        .browser_files
        .keys()
        .filter_map(|path| {
            path.strip_prefix(&absolute_prefix)
                .or_else(|| path.strip_prefix(&canonical_prefix))
        })
        .filter(|name| !name.contains('/'))
        .map(str::to_owned)
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

pub(in crate::primitives) fn source_files(
    heap: &Heap,
    dir: &str,
) -> Result<Vec<String>, EvalError> {
    let resident_files = resident_virtual_files(heap, dir);
    let mut files = if !resident_files.is_empty() {
        resident_files
    } else if heap.io.browser_files_enabled {
        vfile::browser_entries(heap, dir)
            .into_iter()
            .filter(|(name, directory)| !directory && !name.contains('/'))
            .map(|(name, _)| name)
            .collect::<Vec<_>>()
    } else {
        let host = r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), dir)
            .ok_or(EvalError::TypeError("package source path refused"))?;
        std::fs::read_dir(host)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect()
    };
    files.retain(|name| name.ends_with(".R") || name.ends_with(".r"));
    files.sort_unstable();

    Ok(files)
}

pub(in crate::primitives) fn eval_source_file(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    dir: &str,
    file: &str,
    target: ValueId,
) -> Result<(), RSignal> {
    let text = vfile::read_to_string(heap, &format!("{dir}/{file}")).map_err(|error| {
        EvalError::Condition(format!("cannot read package source {file}: {error}"))
    })?;
    let expressions =
        r_core::parser::parse_native_expressions(&text, heap, interner).map_err(|error| {
            EvalError::Condition(format!("cannot parse package source {file}: {error}"))
        })?;
    let batch = heap.eval.eval_roots.frame();
    for expression in &expressions {
        batch.protect(*expression);
    }
    for expression in expressions {
        eval(heap, interner, expression, target)?;
    }
    Ok(())
}

fn load(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    package: &str,
    dir: &str,
    roots: &[String],
    requirement: Option<&(String, String)>,
) -> EvalResult {
    let fields = description(heap, dir)?;
    let version = fields
        .get("Version")
        .filter(|version| components(version).is_some())
        .ok_or(EvalError::TypeError("missing or invalid package Version"))?;
    check_version(package, version, requirement, false)?;
    let kernsmooth = package == "KernSmooth" && version == "2.23-27";
    let nnet = package == "nnet" && version == "7.3-21";
    // Only versions with checked Rust adapters may declare compiled code.
    let supported_compiled = kernsmooth || nnet || (package == "splines" && version == "4.7.0");
    for dependency in dependencies(fields.get("Depends")) {
        if dependency.package == "R"
            && let Some((op, required)) = dependency.requirement
            && !fulfills(
                r_core::compatibility_target::NUMERIC_VERSION,
                &op,
                &required,
            )
        {
            return Err(EvalError::Condition(format!(
                "package '{package}' requires R {op} {required}"
            ))
            .into());
        }
    }
    if !supported_compiled
        && fields
            .get("NeedsCompilation")
            .is_some_and(|value| value.eq_ignore_ascii_case("yes"))
    {
        return Err(EvalError::Condition(format!(
            "package '{package}' declares NeedsCompilation: yes"
        ))
        .into());
    }
    let directives = match vfile::read_to_string(heap, &format!("{dir}/NAMESPACE")) {
        Ok(source) => Some(directives(heap, interner, &source)?),
        Err(error)
            if error.kind() == std::io::ErrorKind::NotFound && !heap.io.browser_files_enabled =>
        {
            None
        }
        Err(_) => {
            return Err(
                EvalError::Condition(format!("package '{package}' has no NAMESPACE")).into(),
            );
        }
    };
    let r_dir = format!("{dir}/R");
    let files = source_files(heap, &r_dir)?;

    let base = heap
        .packages
        .base_namespace_id
        .or(heap.packages.base_env_id)
        .ok_or(EvalError::TypeError("missing base namespace"))?;
    let saved = heap.eval.eval_roots.frame();
    let imports = env::new_environment(heap, base);
    saved.protect(imports);
    let namespace = env::new_environment(heap, imports);
    saved.protect(namespace);
    let metadata = env::new_environment(heap, ValueId::EMPTY_ENV);
    saved.protect(metadata);
    let mut exports = env::new_environment(heap, ValueId::EMPTY_ENV);
    saved.protect(exports);

    if nnet
        && !directives.as_ref().is_some_and(|d| {
            d.dynlibs
                .iter()
                .any(|lib| lib.registration && lib.name.as_deref() == Some(package))
        })
    {
        return Err(EvalError::TypeError("nnet requires registered routines").into());
    }
    let extra = if nnet {
        super::super::foreign::nnet::ROUTINES
    } else if kernsmooth {
        &[crate::native_inventory::NativeRoutineRegistration {
            package: "KernSmooth",
            binding: "F_linbin",
            symbol: "linbin",
            interface: "Fortran",
            arity: 7,
        }][..]
    } else {
        &[]
    };
    for registration in extra {
        let binding = crate::packages::make_native_symbol_object(heap, interner, registration);
        env::define(
            heap,
            namespace,
            interner.intern_symbol(registration.binding),
            binding,
        )
        .map_err(|_| EvalError::TypeError("cannot define package native routine"))?;
    }

    let spec = heap.alloc(RObject::String(vec![
        interner.intern_string(package),
        interner.intern_string(version),
    ]));
    saved.protect(spec);
    let names = heap.alloc(RObject::String(vec![
        interner.intern_string("name"),
        interner.intern_string("version"),
    ]));
    let spec = copy_with_attrib(heap, interner, spec, "names", names)?;
    let path = heap.alloc(RObject::String(vec![interner.intern_string(dir)]));
    for (frame, name, value) in [
        (namespace, ".__NAMESPACE__.", metadata),
        (metadata, "spec", spec),
        (metadata, "path", path),
        (metadata, "exports", exports),
    ] {
        env::define(heap, frame, interner.intern_symbol(name), value)
            .map_err(|_| EvalError::TypeError("cannot define namespace metadata"))?;
    }

    install_dynlib_registrations(heap, interner, package, namespace, directives.as_ref())?;

    let use_lazy_database = crate::lazyload::has_code_database(heap, dir, package);
    if use_lazy_database {
        // GNU registers the namespace before unserializing package objects:
        // closure environments cross as NAMESPACESXP self references and must
        // resolve to this in-progress identity rather than a fresh substitute.
        heap.register_loaded_namespace(package, namespace);
        let (_, loaded_exports, _) = crate::lazyload::install_namespace_database(
            heap, interner, package, namespace, dir, exports,
        )
        .map_err(EvalError::Condition)?;
        exports = loaded_exports;
    }

    if let Some(directives) = &directives {
        let requirements = dependencies(fields.get("Imports"));
        for (provider, names) in &directives.imports {
            let requirement = requirements
                .iter()
                .find(|entry| entry.package == *provider)
                .and_then(|entry| entry.requirement.as_ref());
            let imported = load_checked(heap, interner, provider, roots, requirement)?;
            let all_names;
            let names = if names.is_empty() {
                let provider_exports = heap
                    .packages
                    .namespace_runtime
                    .get(provider)
                    .and_then(|runtime| runtime.exports_env)
                    .unwrap_or(imported);
                all_names = env::frame_symbols(heap, provider_exports)
                    .iter()
                    .map(|symbol| interner.symbol_name(*symbol).to_owned())
                    .collect::<Vec<_>>();
                &all_names
            } else {
                names
            };
            for name in names {
                let value =
                    namespace_member(heap, interner, provider.clone(), name.clone(), false)?;
                env::define(heap, imports, interner.intern_symbol(name), value)
                    .map_err(|_| EvalError::TypeError("cannot define namespace import"))?;
            }
        }
    }
    for file in files.iter().filter(|_| !use_lazy_database) {
        eval_source_file(heap, interner, &r_dir, file, namespace)?;
    }
    if let Some(directives) = &directives {
        for name in &directives.exports {
            let symbol = interner.intern_symbol(name);
            if env::lookup(heap, namespace, symbol).is_none() {
                return Err(EvalError::Condition(format!(
                    "missing export '{name}' in package '{package}'"
                ))
                .into());
            }
            let target = heap.alloc(RObject::String(vec![interner.intern_string(name)]));
            env::define(heap, exports, symbol, target)
                .map_err(|_| EvalError::TypeError("cannot define namespace export"))?;
        }
        register_s3_directives(heap, interner, namespace, base, &directives.s3methods)?;
        let deferred = directives
            .s3methods
            .iter()
            .filter(|row| {
                row.provider
                    .as_ref()
                    .is_some_and(|name| !heap.packages.package_registry.contains_key(name))
            })
            .cloned()
            .collect();
        heap.packages
            .namespace_runtime
            .entry(package.to_owned())
            .or_default()
            .deferred_s3_methods = deferred;
    }
    // Once sealed, a namespace cannot acquire a methods-table binding.
    // Late registrations write to the table, leaving the binding locked.
    let table_sym = interner.intern_symbol(".__S3MethodsTable__.");
    if env::lookup_in_frame(heap, namespace, table_sym).is_none() {
        let table = env::new_environment(heap, base);
        env::define(heap, namespace, table_sym, table)
            .map_err(|_| EvalError::TypeError("cannot define S3 methods table"))?;
    }
    for frame in [imports, namespace, exports] {
        let _ = env::lock_all_bindings(heap, frame);
        let _ = env::lock_environment(heap, frame);
    }
    let own_s3_table =
        env::lookup_in_frame(heap, namespace, table_sym).map(|binding| binding.value);
    let runtime = heap
        .packages
        .namespace_runtime
        .entry(package.to_owned())
        .or_default();
    runtime.namespace_env = Some(namespace);
    runtime.imports_env = Some(imports);
    runtime.exports_env = directives.is_some().then_some(exports);
    runtime.s3methods_env = own_s3_table;
    heap.register_loaded_namespace(package, namespace);
    register_deferred_methods(heap, interner, package)?;
    Ok(namespace)
}

pub(in crate::primitives) fn register_deferred_methods(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    provider: &str,
) -> Result<(), RSignal> {
    let Some(base) = heap
        .packages
        .base_namespace_id
        .or(heap.packages.base_env_id)
    else {
        return Ok(());
    };
    // Resolve declarations in load order, just like namespace load hooks.
    for owner in heap.packages.loaded_namespace_order.clone() {
        let Some(runtime) = heap.packages.namespace_runtime.get(&owner) else {
            continue;
        };
        let Some(namespace) = runtime.namespace_env else {
            continue;
        };
        let matches = |row: &NamespaceS3Method| row.provider.as_deref() == Some(provider);
        let pending: Vec<_> = runtime
            .deferred_s3_methods
            .iter()
            .filter(|row| matches(row))
            .cloned()
            .collect();
        if pending.is_empty() {
            continue;
        }
        register_s3_directives(heap, interner, namespace, base, &pending)?;
        if let Some(runtime) = heap.packages.namespace_runtime.get_mut(&owner) {
            runtime.deferred_s3_methods.retain(|row| !matches(row));
        }
    }
    Ok(())
}
