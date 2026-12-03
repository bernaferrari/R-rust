//! Read provisioned source packages through the session filesystem.

use super::*;
use r_core::{env, vfile};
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
        let directive = interner.symbol_name(*name);
        if !matches!(directive, "export" | "import" | "importFrom") {
            continue;
        }
        let mut names = Vec::new();
        let mut args = *cdr;
        while let Some((arg, next, _)) = pairlist_parts(heap, args) {
            let name = match heap.object(arg) {
                Some(RObject::Symbol { name, .. }) => interner.symbol_name(*name).to_owned(),
                Some(RObject::String(strings)) if strings.len() == 1 => {
                    interner.string_text(strings[0]).to_owned()
                }
                _ => return Err(EvalError::TypeError("invalid NAMESPACE directive").into()),
            };
            names.push(name);
            args = next;
        }
        match directive {
            "export" => result.exports.extend(names),
            "import" => result
                .imports
                .extend(names.into_iter().map(|name| (name, Vec::new()))),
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

pub(super) fn attach_dependencies(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    package: &str,
) -> Result<(), RSignal> {
    let roots = heap.packages.lib_paths.clone();
    let Some(dir) = directory(heap, package, &roots) else {
        return Ok(());
    };
    let fields = description(heap, &dir)?;
    for dependency in dependencies(fields.get("Depends")) {
        if dependency.package != "R" {
            load_checked(
                heap,
                interner,
                &dependency.package,
                &roots,
                dependency.requirement.as_ref(),
            )?;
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
    let result = load(heap, interner, package, &dir, roots, requirement);
    heap.packages.loading_source_packages.remove(package);
    result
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
    if !kernsmooth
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
    let mut files = if heap.io.browser_files_enabled {
        vfile::browser_entries(heap, &r_dir)
            .into_iter()
            .filter(|(name, directory)| !directory && !name.contains('/'))
            .map(|(name, _)| name)
            .collect::<Vec<_>>()
    } else {
        let host = r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), &r_dir)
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
    let mut metadata = env::new_environment(heap, ValueId::EMPTY_ENV);
    saved.protect(metadata);
    let mut exports = env::new_environment(heap, ValueId::EMPTY_ENV);
    saved.protect(exports);

    if kernsmooth {
        let registration = crate::native_inventory::NativeRoutineRegistration {
            package: "KernSmooth",
            binding: "F_linbin",
            symbol: "linbin",
            interface: "Fortran",
            arity: 7,
        };
        let binding = crate::packages::make_native_symbol_object(heap, interner, &registration);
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
    crate::packages::name_environment(heap, interner, namespace, package);
    for (frame, name, value) in [
        (namespace, ".__NAMESPACE__.", metadata),
        (metadata, "spec", spec),
        (metadata, "path", path),
        (metadata, "exports", exports),
    ] {
        env::define(heap, frame, interner.intern_symbol(name), value)
            .map_err(|_| EvalError::TypeError("cannot define namespace metadata"))?;
    }

    let use_lazy_database = crate::lazyload::has_code_database(heap, dir, package);
    if use_lazy_database {
        // GNU registers the namespace before unserializing package objects:
        // closure environments cross as NAMESPACESXP self references and must
        // resolve to this in-progress identity rather than a fresh substitute.
        heap.register_loaded_namespace(package, namespace);
        if let Err(message) = crate::lazyload::install_namespace_database(
            heap,
            interner,
            package,
            namespace,
            dir,
            exports,
        )
        .map(|(loaded_metadata, loaded_exports, _)| {
            metadata = loaded_metadata;
            exports = loaded_exports;
        }) {
            heap.packages.package_registry.remove(package);
            heap.packages
                .loaded_namespace_order
                .retain(|name| name != package);
            heap.packages.namespace_runtime.remove(package);
            return Err(EvalError::Condition(message).into());
        }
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
        let text = vfile::read_to_string(heap, &format!("{r_dir}/{file}")).map_err(|error| {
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
            eval(heap, interner, expression, namespace)?;
        }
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
    }
    for frame in [imports, namespace, exports] {
        let _ = env::lock_all_bindings(heap, frame);
        let _ = env::lock_environment(heap, frame);
    }
    let runtime = heap
        .packages
        .namespace_runtime
        .entry(package.to_owned())
        .or_default();
    runtime.namespace_env = Some(namespace);
    runtime.imports_env = Some(imports);
    runtime.exports_env = directives.is_some().then_some(exports);
    heap.register_loaded_namespace(package, namespace);
    Ok(namespace)
}
