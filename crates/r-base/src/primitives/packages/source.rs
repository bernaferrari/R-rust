//! Read provisioned source packages through the session filesystem.

use super::*;
use r_core::{env, heap::NamespaceS3Method, vfile};
use std::collections::{BTreeMap, BTreeSet};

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
    Err(package_not_found_condition(heap, interner, package))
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
    patterns: Vec<String>,
    classes: Vec<String>,
    class_patterns: Vec<String>,
    methods: Vec<String>,
    imports: Vec<(String, Import)>,
    dynlibs: Vec<DynlibDirective>,
    s3methods: Vec<NamespaceS3Method>,
}

// Use the session's grep implementation for POSIX classes, locale,
// invalid patterns and workspace checks. Names are passed as data.
fn matching_names(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    namespace: ValueId,
    names: &[String],
    patterns: &[String],
) -> Result<Vec<String>, RSignal> {
    let mut matches = Vec::new();
    if patterns.is_empty() {
        return Ok(matches);
    }
    let roots = heap.eval.eval_roots.frame();
    let names = heap.alloc(RObject::String(
        names
            .iter()
            .map(|name| interner.intern_string(name))
            .collect(),
    ));
    roots.protect(names);
    let no = heap.alloc(RObject::Logical(vec![0]));
    roots.protect(no);
    let yes = heap.alloc(RObject::Logical(vec![1]));
    roots.protect(yes);
    for pattern in patterns {
        let work = heap.eval.eval_roots.frame();
        let pattern = heap.alloc(RObject::String(vec![interner.intern_string(pattern)]));
        work.protect(pattern);
        let args = promise_args(heap, &[pattern, names, no, yes, no, no, no, no], namespace);
        work.protect(args);
        let found = grep_primitive(heap, interner, args, namespace, false)?;
        matches.extend(string_vec(heap, interner, found));
    }
    Ok(matches)
}

fn frame_names(heap: &Heap, interner: &SymbolInterner, frame: ValueId) -> Vec<String> {
    env::frame_symbols(heap, frame)
        .into_iter()
        .map(|symbol| interner.symbol_name(symbol).to_owned())
        .collect()
}

// Method tables are named for the generic's defining package. A package
// extending an imported generic need not own the generic itself.
fn table_generic(name: &str) -> Option<&str> {
    name.strip_prefix(".__T__")?
        .rsplit_once(':')
        .map(|(generic, _)| generic)
}

fn namespace_exports(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    package: &str,
    namespace: ValueId,
    imports: ValueId,
    directives: &Directives,
) -> Result<BTreeSet<String>, RSignal> {
    let local = frame_names(heap, interner, namespace);
    let mut exports: BTreeSet<_> = directives.exports.iter().cloned().collect();
    exports.extend(matching_names(
        heap,
        interner,
        namespace,
        &local,
        &directives.patterns,
    )?);
    if package != "methods"
        && local.iter().any(|name| {
            [".__C__", ".__T__", ".__A__"]
                .iter()
                .any(|prefix| name.starts_with(prefix))
        })
    {
        add_s4_exports(
            heap,
            interner,
            package,
            namespace,
            imports,
            directives,
            &mut exports,
        )?;
    }
    // GNU loadNamespace excludes these implementation bindings even for
    // an explicit export or an all-matching regular expression.
    for name in [
        ".__NAMESPACE__.",
        ".__S3MethodsTable__.",
        ".packageName",
        ".First.lib",
        ".onLoad",
        ".onAttach",
        ".conflicts.OK",
        ".noGenerics",
        ".__global__",
        ".__suppressForeign__",
    ] {
        exports.remove(name);
    }
    Ok(exports)
}

fn add_s4_exports(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    package: &str,
    namespace: ValueId,
    imports: ValueId,
    directives: &Directives,
    exports: &mut BTreeSet<String>,
) -> Result<(), RSignal> {
    let local = frame_names(heap, interner, namespace);
    let (left, right) = attributes::squote_marks(heap, interner);
    let mut missing = Vec::new();
    let classes: Vec<_> = local
        .iter()
        .filter_map(|name| name.strip_prefix(".__C__").map(str::to_owned))
        .collect();
    let patterns = if directives.class_patterns.is_empty() {
        &directives.patterns
    } else {
        &directives.class_patterns
    };
    let matches = matching_names(heap, interner, namespace, &classes, patterns)?;
    for class in directives.classes.iter().chain(&matches) {
        let key = format!(".__C__{class}");
        if env::lookup(heap, namespace, interner.intern_symbol(&key)).is_none() {
            missing.push(class.as_str());
        }
        exports.insert(key);
    }
    if !missing.is_empty() {
        return Err(EvalError::Condition(format!("in package {left}{package}{right} classes {} were specified for export but not defined",missing.join(", "))).into());
    }
    let imported = frame_names(heap, interner, imports);
    let tables: Vec<_> = local
        .iter()
        .chain(&imported)
        .filter_map(|name| table_generic(name).map(|generic| (generic, name)))
        .collect();
    let mut absent = BTreeSet::new();
    let mut missing_methods = Vec::new();
    for method in &directives.methods {
        if !tables.iter().any(|(generic, _)| *generic == method) {
            missing_methods.push(method.as_str());
        }
        if !exports.contains(method) {
            if let Some((_, binding)) = env::lookup(heap, namespace, interner.intern_symbol(method))
            {
                let value = force_if_promise(heap, interner, binding.value)?;
                if !matches!(heap.object(value), Some(RObject::Primitive(_))) {
                    exports.insert(method.clone());
                }
            } else {
                absent.insert(format!("{left}{method}{right}"));
            }
        }
    }
    if !absent.is_empty() {
        let names = absent.into_iter().collect::<Vec<_>>().join(", ");
        signal_warning(
            heap,
            interner,
            &format!(
                "no function found corresponding to methods exports from {left}{package}{right} for: {names}"
            ),
            namespace,
        )?;
    }
    if !missing_methods.is_empty() {
        let names = missing_methods.join(", ");
        let text = if tables.is_empty() {
            format!(
                "in package {left}{package}{right} methods {names} were specified for export but not defined"
            )
        } else {
            format!("in {left}{package}{right} methods for export not found: {names}")
        };
        return Err(EvalError::Condition(text).into());
    }
    for (generic, table) in tables {
        let primitive = env::lookup(heap, namespace, interner.intern_symbol(generic)).is_some_and(
            |(_, binding)| matches!(heap.object(binding.value), Some(RObject::Primitive(_))),
        );
        if primitive
            || exports.contains(generic)
            || directives.methods.iter().any(|method| method == generic)
        {
            exports.insert(table.clone());
        }
    }
    Ok(())
}

enum Import {
    All,
    Names(Vec<String>),
    Classes(Vec<String>),
    Methods(Vec<String>),
}

impl Import {
    fn names(
        &self,
        heap: &mut Heap,
        interner: &mut SymbolInterner,
        provider: &str,
        package: &str,
        namespace: ValueId,
        exports: ValueId,
    ) -> Result<Vec<String>, RSignal> {
        match self {
            Self::Names(names) => Ok(names.clone()),
            Self::All => Ok(frame_names(heap, interner, exports)),
            Self::Classes(classes) => {
                let mut missing = Vec::new();
                let mut names = Vec::new();
                for class in classes {
                    let key = format!(".__C__{class}");
                    if env::lookup_in_frame(heap, exports, interner.intern_symbol(&key)).is_none() {
                        missing.push(format!("\"{class}\""));
                    }
                    names.push(key);
                }
                if !missing.is_empty() {
                    let (noun, verb) = if missing.len() == 1 {
                        ("class", "is")
                    } else {
                        ("classes", "are")
                    };
                    return Err(EvalError::Condition(format!(
                        "{noun} {} {verb} not exported by 'namespace:{provider}'",
                        missing.join(", ")
                    ))
                    .into());
                }
                Ok(names)
            }
            Self::Methods(methods) => {
                let mut names = BTreeSet::new();
                let mut found = BTreeSet::new();
                for name in frame_names(heap, interner, exports) {
                    if let Some(generic) = table_generic(&name)
                        && methods.iter().any(|method| method == generic)
                    {
                        found.insert(generic.to_owned());
                        if env::lookup_in_frame(heap, exports, interner.intern_symbol(generic))
                            .is_some()
                        {
                            names.insert(generic.to_owned());
                        }
                        names.insert(name);
                    }
                }
                let (left, right) = attributes::squote_marks(heap, interner);
                let missing: Vec<_> = methods
                    .iter()
                    .filter(|method| !found.contains(*method))
                    .map(|method| format!("{left}{method}{right}"))
                    .collect();
                if !missing.is_empty() {
                    let noun = if missing.len() == 1 {
                        "request"
                    } else {
                        "requests"
                    };
                    let text = format!(
                        "No methods found in package {left}{provider}{right} for {noun}: {} when loading {left}{package}{right}",
                        missing.join(", ")
                    );
                    let frame = heap.eval.eval_roots.frame();
                    let message = heap.alloc(RObject::String(vec![interner.intern_string(&text)]));
                    frame.protect(message);
                    let args = promise_args(heap, &[message], namespace);
                    frame.protect(args);
                    conditions::message_builtin(heap, interner, args, namespace)?;
                }
                Ok(names.into_iter().collect())
            }
        }
    }
}

// As in base:::.mergeImportMethods, preserve the first table's identity and
// delegate signature reconciliation to the installed methods package.
fn install_import(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    imports: ValueId,
    provider: ValueId,
    name: &str,
    value: ValueId,
) -> Result<(), RSignal> {
    let symbol = interner.intern_symbol(name);
    if table_generic(name).is_some()
        && let Some(previous) = env::lookup_in_frame(heap, imports, symbol)
    {
        let frame = heap.eval.eval_roots.frame();
        frame.protect(value);
        let table = force_if_promise(heap, interner, previous.value)?;
        if table == value {
            return Ok(());
        }
        frame.protect(table);
        let merge = namespace_member(
            heap,
            interner,
            "methods".to_owned(),
            ".mergeMethodsTable2".to_owned(),
            true,
        )?;
        frame.protect(merge);
        let key = heap.alloc(RObject::String(vec![interner.intern_string(name)]));
        frame.protect(key);
        apply_closure_value(
            heap,
            interner,
            merge,
            &[table, value, provider, key],
            imports,
        )?;
        return Ok(());
    }
    env::define(heap, imports, symbol, value)
        .map_err(|_| EvalError::TypeError("cannot define namespace import"))?;
    Ok(())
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
        if directive == "exportClassPatterns" {
            return Err(EvalError::Condition(format!(
                "unknown namespace directive: {}",
                r_core::print::deparse(heap, interner, call)
            ))
            .into());
        }
        if !matches!(
            directive.as_str(),
            "export"
                | "exportPattern"
                | "exportClass"
                | "exportClasses"
                | "exportClassPattern"
                | "exportMethods"
                | "import"
                | "importFrom"
                | "importClassFrom"
                | "importClassesFrom"
                | "importMethodsFrom"
                | "S3method"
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
            "exportPattern" => result.patterns.extend(names),
            "exportClass" | "exportClasses" => result.classes.extend(names),
            "exportClassPattern" => result.class_patterns.extend(names),
            "exportMethods" => result.methods.extend(names),
            "import" => result
                .imports
                .extend(names.into_iter().map(|name| (name, Import::All))),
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
                    let selection = match directive.as_str() {
                        "importClassFrom" | "importClassesFrom" => Import::Classes(names.collect()),
                        "importMethodsFrom" => Import::Methods(names.collect()),
                        _ => Import::Names(names.collect()),
                    };
                    result.imports.push((package, selection));
                }
            }
        }
    }
    // loadNamespace processes ordinary imports, then classes, then methods.
    result
        .imports
        .sort_by_key(|(_, selection)| match selection {
            Import::All | Import::Names(_) => 0,
            Import::Classes(_) => 1,
            Import::Methods(_) => 2,
        });
    Ok(result)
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
    if heap.packages.namespace_runtime.contains_key(package)
        || matches!(package, "grid" | "parallel")
    {
        let namespace = load_namespace_impl(heap, interner, package)?;
        if let Some(version) = namespace_version(heap, interner, namespace) {
            check_version(package, &version, requirement, false)?;
        }
        return Ok(namespace);
    }
    let dir = directory(heap, package, roots)
        .ok_or_else(|| package_not_found_condition(heap, interner, package))?;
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
        // Both lazy and source packages register before initialization finishes.
        // Never leave a partial namespace visible to retries.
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

// tools/R/admin.R checks the Collate declaration before evaluating any R
// source. Only reorder discovered names; never open paths supplied by DCF.
fn collate_sources(
    files: Vec<String>,
    fields: &BTreeMap<String, String>,
    dir: &str,
) -> Result<Vec<String>, EvalError> {
    let os_key = if cfg!(windows) {
        "Collate.windows"
    } else {
        "Collate.unix"
    };
    let Some((key, spec)) = [os_key, "Collate"]
        .into_iter()
        .find_map(|key| fields.get(key).map(|s| (key, s)))
    else {
        return Ok(files);
    };
    // .read_collate_field scans whitespace-separated paths, optionally
    // enclosed in single or double quotes. DCF continuation lines have
    // already been folded by description().
    let mut names = Vec::new();
    let mut chars = spec.chars().peekable();
    while let Some(first) = chars.next() {
        if first.is_whitespace() {
            continue;
        }
        let mut name = String::new();
        if matches!(first, '\'' | '"') {
            loop {
                match chars.next() {
                    Some(c) if c == first => break,
                    Some('\\') if chars.peek() == Some(&first) => {
                        chars.next();
                        name.push(first);
                    }
                    Some(c) => name.push(c),
                    None => {
                        return Err(EvalError::Condition(format!(
                            "unterminated quote in '{key}' field"
                        )));
                    }
                }
            }
        } else {
            name.push(first);
            name.extend(chars.by_ref().take_while(|c| !c.is_whitespace()));
        }
        names.push(name);
    }
    let mut seen = BTreeSet::new();
    let mut duplicates = Vec::new();
    let mut duplicated = BTreeSet::new();
    let available = files.iter().collect::<BTreeSet<_>>();
    let mut unknown = Vec::new();
    for name in &names {
        if !seen.insert(name) && duplicated.insert(name) {
            duplicates.push(name.as_str());
        }
        if !available.contains(name) {
            unknown.push(name.as_str());
        }
    }
    if !duplicates.is_empty() {
        return Err(EvalError::Condition(format!(
            "\nduplicated files in '{key}' field:\n  {}",
            duplicates.join("\n  ")
        )));
    }
    if !unknown.is_empty() {
        return Err(EvalError::Condition(format!(
            "\nfiles in '{key}' field missing from '{dir}':\n  {}",
            unknown.join("\n  ")
        )));
    }
    let omitted = files
        .iter()
        .filter(|file| !seen.contains(file))
        .map(String::as_str)
        .collect::<Vec<_>>();
    if !omitted.is_empty() {
        return Err(EvalError::Condition(format!(
            "\nfiles in '{dir}' missing from '{key}' field:\n  {}",
            omitted.join("\n  ")
        )));
    }
    Ok(names)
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

/// Run a namespace-local hook with the library that supplied this package.
/// The library can differ from .libPaths()[1] and must survive later changes
/// to .libPaths(). Never inherit a hook from imports or from the search path.
pub(super) fn run_hook(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    namespace: ValueId,
    package: &str,
    lib: &str,
    hook: &str,
) -> Result<(), RSignal> {
    let key = interner.intern_symbol(hook);
    let Some(binding) = env::lookup_in_frame(heap, namespace, key) else {
        return Ok(());
    };
    let roots = heap.eval.eval_roots.frame();
    roots.protect(namespace);
    let fun = read_binding(heap, interner, binding, namespace)?;
    if fun == ValueId::NIL || matches!(heap.object(fun), Some(RObject::Nil)) {
        return Ok(());
    }
    roots.protect(fun);
    let mut args = ValueId::NIL;
    for text in [package, lib] {
        let value = heap.alloc(RObject::String(vec![interner.intern_string(text)]));
        roots.protect(value);
        args = heap.alloc(RObject::Pairlist {
            car: value,
            cdr: args,
            tag: ValueId::NIL,
        });
        roots.protect(args);
    }
    let call = heap.alloc(RObject::Language {
        car: fun,
        cdr: args,
        tag: ValueId::NIL,
    });
    roots.protect(call);
    // Mirror GNU's namespace-load marker in the session overlay only.
    // Clear it before propagating a failing hook to the loader.
    let marker = "_R_NS_LOAD_".to_owned();
    heap.io
        .env_vars
        .insert(marker.clone(), Some(package.to_owned()));
    let result = eval(heap, interner, call, namespace);
    heap.io.env_vars.insert(marker, None);
    result.map(|_| ())
}

/// Run user hooks registered with `setHook(packageEvent(package, event), ...)`.
/// Mirrors GNU R's `runHook()` in `library()`, `loadNamespace()`, and `detach()`:
/// forward order for `"onLoad"`/`"attach"`, reverse order for `"detach"`,
/// passing `(pkgname, pkgpath)` to each hook function.
pub(in crate::primitives) fn run_user_hooks(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    package: &str,
    path: &str,
    event: &str,
    reverse: bool,
) -> Result<(), RSignal> {
    let base = heap
        .packages
        .base_namespace_id
        .or(heap.packages.base_env_id)
        .unwrap_or(ValueId::EMPTY_ENV);
    let hooks_env_sym = interner.intern_symbol(".userHooksEnv");
    let Some((_, hooks_env_binding)) = env::lookup(heap, base, hooks_env_sym) else {
        return Ok(());
    };
    let hooks_env = hooks_env_binding.value;
    if !matches!(heap.object(hooks_env), Some(RObject::Environment { .. })) {
        return Ok(());
    }
    let pkg_short = package.split('_').next().unwrap_or(package);
    let hook_key = format!("UserHook::{pkg_short}::{event}");
    let key_sym = interner.intern_symbol(&hook_key);
    let Some(binding) = env::lookup_in_frame(heap, hooks_env, key_sym) else {
        return Ok(());
    };
    let hook_list = binding.value;
    let mut funs: Vec<ValueId> = match heap.object(hook_list) {
        Some(RObject::List(items)) => items.clone(),
        _ => return Ok(()),
    };
    if funs.is_empty() {
        return Ok(());
    }
    if reverse {
        funs.reverse();
    }
    let roots = heap.eval.eval_roots.frame();
    for &f in &funs {
        roots.protect(f);
    }
    let call_env = heap.packages.global_env_id.unwrap_or(base);
    roots.protect(call_env);
    let pkg_val = heap.alloc(RObject::String(vec![interner.intern_string(package)]));
    roots.protect(pkg_val);
    let path_val = heap.alloc(RObject::String(vec![interner.intern_string(path)]));
    roots.protect(path_val);
    let mut args = heap.alloc(RObject::Pairlist {
        car: path_val,
        cdr: ValueId::NIL,
        tag: ValueId::NIL,
    });
    roots.protect(args);
    args = heap.alloc(RObject::Pairlist {
        car: pkg_val,
        cdr: args,
        tag: ValueId::NIL,
    });
    roots.protect(args);
    for fun in funs {
        if !matches!(
            heap.object(fun),
            Some(RObject::Closure { .. }) | Some(RObject::Primitive(_))
        ) {
            continue;
        }
        let call = heap.alloc(RObject::Language {
            car: fun,
            cdr: args,
            tag: ValueId::NIL,
        });
        roots.protect(call);
        if let Err(err) = eval(heap, interner, call, call_env) {
            match err {
                RSignal::Error(e) => {
                    let detail = match *e {
                        EvalError::TypeError(msg) => msg.to_owned(),
                        EvalError::Condition(msg) => msg,
                        other => format!("{other:?}"),
                    };
                    let msg = format!("user hook '{event}' for '{package}' failed: {detail}");
                    let _ = signal_warning(heap, interner, &msg, call_env);
                }
                other => return Err(other),
            }
        }
    }
    Ok(())
}

/// Resolve a package's library path from namespace metadata or runtime state.
pub(in crate::primitives) fn package_hook_path(
    heap: &Heap,
    interner: &mut SymbolInterner,
    namespace: Option<ValueId>,
    package: &str,
) -> String {
    if let Some(ns) = namespace {
        let info_sym = interner.intern_symbol(".__NAMESPACE__.");
        if let Some(info_binding) = env::lookup_in_frame(heap, ns, info_sym) {
            let path_sym = interner.intern_symbol("path");
            if let Some(path_binding) = env::lookup_in_frame(heap, info_binding.value, path_sym)
                && let Some(path) = string_operand(heap, interner, path_binding.value)
            {
                return path;
            }
        }
    }
    heap.packages
        .namespace_runtime
        .get(package)
        .and_then(|rt| rt.source_library.clone())
        .map(|lib| format!("{lib}/{package}"))
        .unwrap_or_default()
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
    let mut files = source_files(heap, &r_dir)?;
    if !files.is_empty() {
        files = collate_sources(files, &fields, &r_dir)?;
    }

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

    let registered = directives.as_ref().is_some_and(|d| {
        d.dynlibs
            .iter()
            .any(|lib| lib.registration && lib.name.as_deref() == Some(package))
    });
    if nnet && !registered {
        return Err(EvalError::TypeError("nnet requires registered routines").into());
    }
    let registrations = if nnet {
        super::super::foreign::nnet::ROUTINES
    } else if kernsmooth {
        &[crate::native_inventory::NativeRoutineRegistration {
            package: "KernSmooth",
            binding: "F_linbin",
            symbol: "linbin",
            interface: "Fortran",
            arity: 7,
        }][..]
    } else if registered {
        crate::native_inventory::native_inventory_for_package(package)
    } else {
        &[]
    };
    crate::packages::install_source_native_symbols(heap, interner, namespace, registrations)?;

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

    let use_lazy_database = crate::lazyload::has_code_database(heap, dir, package);
    if use_lazy_database {
        // GNU registers the namespace before unserializing package objects:
        // closure environments cross as NAMESPACESXP self references and must
        // resolve to this in-progress identity rather than a fresh substitute.
        heap.register_loaded_namespace(package, namespace);
        let (loaded_metadata, loaded_exports, _) = crate::lazyload::install_namespace_database(
            heap, interner, package, namespace, dir, exports,
        )
        .map_err(EvalError::Condition)?;
        metadata = loaded_metadata;
        saved.protect(metadata);
        exports = loaded_exports;
        saved.protect(exports);
    }

    if let Some(directives) = &directives {
        let requirements = dependencies(fields.get("Imports"));
        let mut providers = vec![("base", saved.protect(heap.alloc(RObject::Logical(vec![1]))))];
        for (provider, selection) in &directives.imports {
            let requirement = requirements
                .iter()
                .find(|entry| entry.package == *provider)
                .and_then(|entry| entry.requirement.as_ref());
            let imported = load_checked(heap, interner, provider, roots, requirement)?;
            let provider_exports = heap
                .packages
                .namespace_runtime
                .get(provider)
                .and_then(|runtime| runtime.exports_env)
                .unwrap_or(imported);
            let names = selection.names(
                heap,
                interner,
                provider,
                package,
                namespace,
                provider_exports,
            )?;
            for name in &names {
                let value =
                    namespace_member(heap, interner, provider.clone(), name.clone(), false)?;
                install_import(heap, interner, imports, imported, name, value)?;
            }
            // getNamespaceUsers consults the declared provider names before
            // unload. Retain only the imported names, not another namespace root.
            let items = names.iter().map(|n| interner.intern_string(n)).collect();
            let items = saved.protect(heap.alloc(RObject::String(items)));
            let selected = saved.protect(copy_with_attrib(heap, interner, items, "names", items)?);
            providers.push((provider.as_str(), selected));
        }
        let declared = saved.protect(r_core::prim::named_list(heap, interner, providers)?);
        env::define(heap, metadata, interner.intern_symbol("imports"), declared)
            .map_err(|_| EvalError::TypeError("cannot define namespace imports"))?;
    }
    // methods::getPackageName uses this binding when it creates local
    // classes and method tables during source evaluation.
    if !use_lazy_database && directives.is_some() {
        let name = heap.alloc(RObject::String(vec![interner.intern_string(package)]));
        env::define(
            heap,
            namespace,
            interner.intern_symbol(".packageName"),
            name,
        )
        .map_err(|_| EvalError::TypeError("cannot define package name"))?;
    }
    if !use_lazy_database {
        // Top-level code can look itself up via asNamespace() and assign into
        // this frame. Register after imports so dependency cycles still fail.
        heap.register_loaded_namespace(package, namespace);
        for file in &files {
            eval_source_file(heap, interner, &r_dir, file, namespace)?;
        }
    }
    let library = dir
        .rsplit_once('/')
        .map_or(".", |(path, _)| if path.is_empty() { "/" } else { path });
    // A hook can dispatch its own methods or load a qualified generic's
    // provider. Publish both eager and deferred declarations first.
    if let Some(directives) = &directives {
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
        let runtime = heap
            .packages
            .namespace_runtime
            .entry(package.to_owned())
            .or_default();
        runtime.namespace_env = Some(namespace);
        runtime.deferred_s3_methods = deferred;
    }
    run_hook(heap, interner, namespace, package, library, ".onLoad")?;
    if let Some(directives) = &directives {
        let public = namespace_exports(heap, interner, package, namespace, imports, directives)?;
        for name in &public {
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
    runtime.source_library = Some(library.to_owned());
    runtime.namespace_env = Some(namespace);
    runtime.imports_env = Some(imports);
    runtime.exports_env = directives.is_some().then_some(exports);
    runtime.s3methods_env = own_s3_table;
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
    let matches = |row: &NamespaceS3Method| row.provider.as_deref() == Some(provider);
    let mut resolved = Vec::new();
    for owner in heap.packages.loaded_namespace_order.clone() {
        let Some(runtime) = heap.packages.namespace_runtime.get(&owner) else {
            continue;
        };
        let Some(namespace) = runtime.namespace_env else {
            continue;
        };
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
        resolved.push(owner);
    }
    // Failure discards the provider and its table. Keep every owner's
    // declarations pending until the whole registration pass succeeds.
    for owner in resolved {
        if let Some(runtime) = heap.packages.namespace_runtime.get_mut(&owner) {
            runtime.deferred_s3_methods.retain(|row| !matches(row));
        }
    }
    Ok(())
}
