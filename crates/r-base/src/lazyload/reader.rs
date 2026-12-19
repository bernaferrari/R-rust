use super::RecordInventory;
use super::codec::{Record, bytecode_error, record_envelope};
use super::index::{decode_database_index, vector_elements};
use r_core::eval::force_if_promise;
use r_core::heap::{LazyDatabaseBacking, LazyDatabaseState, LazyReferenceKey};
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::{env, gnuser, vfile};

type LazyDatabaseParts = (usize, LazyDatabaseBacking, i32, (u32, u32), ValueId);

fn database_parts(
    heap: &r_core::heap::Heap,
    package: &str,
    name: &str,
) -> Option<LazyDatabaseParts> {
    let runtime = heap.packages.namespace_runtime.get(package)?;
    let namespace = runtime.namespace_env.unwrap_or(ValueId::EMPTY_ENV);
    for (index, database) in runtime.lazy_databases.iter().enumerate() {
        if let Some(pair) = database
            .variables
            .get(name)
            .or_else(|| database.lazy_entries.get(name))
            .copied()
        {
            return Some((
                index,
                database.backing.clone()?,
                database.compressed,
                pair,
                namespace,
            ));
        }
    }
    None
}

fn eval_error_message(error: r_core::eval::EvalError) -> String {
    match error {
        r_core::eval::EvalError::TypeError(msg) => msg.to_string(),
        r_core::eval::EvalError::Condition(msg) => msg,
        other => format!("{other:?}"),
    }
}

pub(super) fn decode_database_record(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    backing: &LazyDatabaseBacking,
    compressed: i32,
    pair: (u32, u32),
    default_env: ValueId,
    placeholders: &std::collections::HashMap<String, ValueId>,
) -> Result<(ValueId, Vec<String>), String> {
    let LazyDatabaseBacking::SessionFile(path) = backing;
    let offset =
        usize::try_from(pair.0).map_err(|_| "lazy database offset overflow".to_string())?;
    let length =
        usize::try_from(pair.1).map_err(|_| "lazy database length overflow".to_string())?;
    let end = offset
        .checked_add(length)
        .ok_or_else(|| "lazy database extent overflow".to_string())?;
    let available = vfile::file_len(heap, path).map_err(|error| {
        format!(
            "cannot read lazy-load database '{path}' at offset {} length {}: {error}",
            pair.0, pair.1
        )
    })?;
    if end > available {
        return Err(format!(
            "cannot read lazy-load database '{path}' at offset {} length {}: unexpected end of file",
            pair.0, pair.1
        ));
    }
    let encoded = heap.reserve_workspace(length).map_err(eval_error_message)?;
    let raw = vfile::read_file_at(heap, path, offset, length).map_err(|error| {
        format!(
            "cannot read lazy-load database '{path}' at offset {} length {}: {error}",
            pair.0, pair.1
        )
    })?;
    let invalid_envelope = || {
        format!(
            "lazy-load database '{path}' record at offset {} length {} has invalid compression envelope",
            pair.0, pair.1
        )
    };
    let record = record_envelope(&raw, compressed).ok_or_else(invalid_envelope)?;
    let codec_window = match &record {
        Record::Stored(_) => None,
        Record::Compressed(compressed_record) => {
            let stream_buf = (compressed_record.expected as usize).clamp(1, 8192);
            heap.check_allocation(stream_buf, 1)
                .map_err(eval_error_message)?;
            let window = compressed_record.window_bytes();
            if window > 0 {
                Some(heap.reserve_workspace(window).map_err(eval_error_message)?)
            } else {
                None
            }
        }
    };
    let encountered = std::cell::RefCell::new(Vec::new());
    let resolver = |names: &[String]| {
        let [key] = names else {
            return None;
        };
        encountered.borrow_mut().push(key.clone());
        placeholders.get(key).copied()
    };
    let issue = std::cell::Cell::new(None);
    let decoded = record
        .decode(
            heap,
            interner,
            default_env,
            Some(gnuser::PersistentRestore::Package {
                resolve: &resolver,
                issue: &issue,
            }),
        )
        .map_err(|_| invalid_envelope())?;
    drop(codec_window);
    drop(raw);
    drop(encoded);
    heap.check_numerical_limits().map_err(eval_error_message)?;
    let Some((value, _)) = decoded else {
        if let Some(problem) = issue.get() {
            return Err(bytecode_error(path, offset, length, problem));
        }
        if heap.limits.memory_cap_tripped {
            return Err("memory limit exceeded".to_string());
        }
        return Err(format!(
            "lazy-load database '{path}' record at offset {} length {} is not a valid GNU serialization stream",
            pair.0, pair.1
        ));
    };
    let roots = heap.eval.eval_roots.frame();
    roots.protect(value);
    // GNU forces a promise if the serialized record itself is one. Package
    // records ordinarily are direct values, but keeping the rule here makes
    // the fetch primitive faithful rather than shape-dependent.
    let value = if matches!(heap.object(value), Some(RObject::Promise { .. })) {
        force_if_promise(heap, interner, value).map_err(|_| {
            format!(
                "lazy-load database '{path}' promise record at offset {} length {} failed to force",
                pair.0, pair.1
            )
        })?
    } else {
        value
    };
    Ok((value, encountered.into_inner()))
}

fn reference_parts(
    heap: &r_core::heap::Heap,
    package: &str,
    database_index: usize,
    key: &str,
) -> Option<(LazyDatabaseBacking, i32, LazyReferenceKey, ValueId, ValueId)> {
    let runtime = heap.packages.namespace_runtime.get(package)?;
    let database = runtime.lazy_databases.get(database_index)?;
    Some((
        database.backing.clone()?,
        database.compressed,
        database.references.get(key)?.clone(),
        *database.reference_envs.get(key)?,
        runtime.namespace_env.unwrap_or(ValueId::EMPTY_ENV),
    ))
}

fn lazy_entry_token(database_index: usize, environment_key: &str, name: &str) -> String {
    format!("\u{1f}gnu-lazyref\u{1f}{database_index}\u{1f}{environment_key}\u{1f}{name}")
}

/// Materialize one persistent environment and every reference encountered
/// while decoding it. The placeholder exists before any fetch, exactly as
/// lazyload.R's envhook cache arranges, so cyclic environment graphs close
/// over one identity rather than recursing forever. Decode and validate every
/// reachable reference before installing bindings or marking any key loaded so
/// a budget or I/O failure leaves every placeholder cleanly retryable.
fn ensure_database_reference_materialized(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    package: &str,
    database_index: usize,
    key: &str,
) -> Result<ValueId, String> {
    let placeholders = heap
        .packages
        .namespace_runtime
        .get(package)
        .and_then(|runtime| runtime.lazy_databases.get(database_index))
        .map(|database| database.reference_envs.clone())
        .unwrap_or_default();
    let roots = heap.eval.eval_roots.frame();
    let mut decoded = Vec::new();
    let mut queue = vec![key.to_string()];
    let mut queued = std::collections::HashSet::new();
    queued.insert(key.to_string());
    while let Some(current) = queue.pop() {
        let already = heap
            .packages
            .namespace_runtime
            .get(package)
            .and_then(|runtime| runtime.lazy_databases.get(database_index))
            .is_some_and(|database| database.materialized_references.contains(&current));
        if already {
            continue;
        }
        let (backing, compressed, reference, environment, namespace) =
            reference_parts(heap, package, database_index, &current).ok_or_else(|| {
                format!("lazy-load reference '{current}' is missing from package '{package}'")
            })?;
        let eager = match &reference {
            LazyReferenceKey::Eager(offset, size) => (*offset, *size),
            LazyReferenceKey::Split { eager, .. } => *eager,
        };
        let (record, encountered) = decode_database_record(
            heap,
            interner,
            &backing,
            compressed,
            eager,
            namespace,
            &placeholders,
        )?;
        roots.protect(record);
        if vector_elements(heap, record).len() != 5
            || !matches!(heap.object(environment), Some(RObject::Environment { .. }))
        {
            return Err(format!(
                "lazy-load reference '{current}' in package '{package}' is not a GNU environment record"
            ));
        }
        decoded.push((current, reference, environment, namespace, record));
        for dependency in encountered {
            if queued.insert(dependency.clone()) {
                queue.push(dependency);
            }
        }
    }
    for (current, reference, environment, namespace, record) in decoded {
        crate::packages::install_reference_record(heap, interner, environment, record)
            .ok_or_else(|| format!("lazy-load reference '{current}' in package '{package}' is not a GNU environment record"))?;
        if let LazyReferenceKey::Split { lazy, .. } = &reference {
            for name in lazy.keys() {
                let token = lazy_entry_token(database_index, &current, name);
                let promise = crate::packages::make_lazy_variable_promise(
                    heap, interner, package, &token, namespace,
                );
                let _ = env::define(heap, environment, interner.intern_symbol(name), promise);
            }
        }
        if let Some(database) = heap
            .packages
            .namespace_runtime
            .get_mut(package)
            .and_then(|runtime| runtime.lazy_databases.get_mut(database_index))
        {
            database.materialized_references.insert(current);
        }
    }
    heap.packages
        .namespace_runtime
        .get(package)
        .and_then(|runtime| runtime.lazy_databases.get(database_index))
        .and_then(|database| database.reference_envs.get(key).copied())
        .ok_or_else(|| format!("lazy-load reference '{key}' is missing from package '{package}'"))
}

/// Fetch one ordinary variable or one hidden split-source-record entry from
/// a GNU database attached to the package namespace.
pub(crate) fn load_database_variable_result(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    package: &str,
    name: &str,
) -> Result<ValueId, String> {
    let (database_index, backing, compressed, pair, namespace) =
        database_parts(heap, package, name).ok_or_else(|| {
            format!(
                "lazy-load database for package '{package}' is corrupt or missing binding '{name}'"
            )
        })?;
    let placeholders = heap
        .packages
        .namespace_runtime
        .get(package)
        .and_then(|runtime| runtime.lazy_databases.get(database_index))
        .map(|database| database.reference_envs.clone())
        .unwrap_or_default();
    let (value, encountered) = decode_database_record(
        heap,
        interner,
        &backing,
        compressed,
        pair,
        namespace,
        &placeholders,
    )?;
    let roots = heap.eval.eval_roots.frame();
    roots.protect(value);
    for key in encountered {
        let _ =
            ensure_database_reference_materialized(heap, interner, package, database_index, &key)?;
    }
    Ok(value)
}

/// Option-shaped compatibility facade shared with the baked inventory path.
pub(crate) fn load_database_variable(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    package: &str,
    name: &str,
) -> Option<ValueId> {
    load_database_variable_result(heap, interner, package, name).ok()
}

/// True when an installed package directory carries GNU's binary lazy-load
/// code database rather than source files.
pub(crate) fn has_code_database(heap: &r_core::heap::Heap, dir: &str, package: &str) -> bool {
    let base = format!("{dir}/R/{package}");
    vfile::file_exists(heap, &format!("{base}.rdx"))
        && vfile::file_exists(heap, &format!("{base}.rdb"))
}

pub(super) fn attach_database(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    package: &str,
    namespace: ValueId,
    filebase: &str,
) -> Result<usize, String> {
    let index_path = format!("{filebase}.rdx");
    let data_path = format!("{filebase}.rdb");
    let index_len = vfile::file_len(heap, &index_path)
        .map_err(|error| format!("cannot read lazy-load index '{index_path}': {error}"))?;
    let index_charge = heap
        .reserve_workspace(index_len)
        .map_err(eval_error_message)?;
    let index_bytes = vfile::read_file(heap, &index_path)
        .map_err(|error| format!("cannot read lazy-load index '{index_path}': {error}"))?;
    let decoded = decode_database_index(heap, interner, &index_bytes, namespace);
    drop(index_bytes);
    drop(index_charge);
    let (variables, references, compressed) = decoded
        .ok_or_else(|| format!("lazy-load index '{index_path}' is not a GNU database index"))?;

    let database_index = heap
        .packages
        .namespace_runtime
        .get(package)
        .map(|runtime| runtime.lazy_databases.len())
        .unwrap_or(0);
    let mut reference_envs = std::collections::HashMap::new();
    for key in references.keys() {
        reference_envs.insert(key.clone(), env::new_environment(heap, ValueId::EMPTY_ENV));
    }
    let runtime = heap
        .packages
        .namespace_runtime
        .entry(package.to_string())
        .or_default();
    runtime.namespace_env = Some(namespace);
    let mut lazy_entries = RecordInventory::new();
    for (environment_key, reference) in &references {
        if let LazyReferenceKey::Split { lazy, .. } = reference {
            for (name, pair) in lazy {
                lazy_entries.insert(
                    lazy_entry_token(database_index, environment_key, name),
                    *pair,
                );
            }
        }
    }
    runtime.lazy_databases.push(LazyDatabaseState {
        backing: Some(LazyDatabaseBacking::SessionFile(data_path)),
        compressed,
        variables,
        references,
        lazy_entries,
        reference_envs,
        materialized_references: std::collections::HashSet::new(),
    });
    Ok(database_index)
}

fn database_alias_token(database_index: usize, name: &str) -> String {
    format!("\u{1f}gnu-lazydb\u{1f}{database_index}\u{1f}{name}")
}

fn install_database_promises(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    package: &str,
    database_index: usize,
    target: ValueId,
    alias_names: bool,
    skip_namespace_metadata: bool,
) -> Result<(), String> {
    let mut names: Vec<String> = heap
        .packages
        .namespace_runtime
        .get(package)
        .and_then(|runtime| runtime.lazy_databases.get(database_index))
        .map(|database| database.variables.keys().cloned().collect())
        .unwrap_or_default();
    names.sort();
    let namespace = heap
        .packages
        .namespace_runtime
        .get(package)
        .and_then(|runtime| runtime.namespace_env)
        .unwrap_or(target);
    for name in names {
        if skip_namespace_metadata && name == ".__NAMESPACE__." {
            continue;
        }
        let fetch_name = if alias_names {
            let token = database_alias_token(database_index, &name);
            let pair = heap
                .packages
                .namespace_runtime
                .get(package)
                .and_then(|runtime| runtime.lazy_databases.get(database_index))
                .and_then(|database| database.variables.get(&name))
                .copied()
                .ok_or_else(|| format!("missing lazy database binding '{name}'"))?;
            if let Some(database) = heap
                .packages
                .namespace_runtime
                .get_mut(package)
                .and_then(|runtime| runtime.lazy_databases.get_mut(database_index))
            {
                database.lazy_entries.insert(token.clone(), pair);
            }
            token
        } else {
            name.clone()
        };
        let promise = crate::packages::make_lazy_variable_promise(
            heap,
            interner,
            package,
            &fetch_name,
            namespace,
        );
        env::define(heap, target, interner.intern_symbol(&name), promise)
            .map_err(|_| format!("cannot install lazy binding '{name}'"))?;
    }
    Ok(())
}

/// Install the package code database into an already constructed namespace.
/// The namespace must already be registered so NAMESPACESXP self references
/// inside serialized closures resolve to the correct identity. Answers the
/// materialized metadata environment and its exports/lazydata side frames.
pub(crate) fn install_namespace_database(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    package: &str,
    namespace: ValueId,
    dir: &str,
    fallback_exports: ValueId,
) -> Result<(ValueId, ValueId, Option<ValueId>), String> {
    let filebase = format!("{dir}/R/{package}");
    let database_index = attach_database(heap, interner, package, namespace, &filebase)?;

    // GNU keeps the namespace metadata itself in the database. Materialize it
    // before installing the ordinary variable promises exactly as namespace
    // registration does; its persistent references supply exports/imports
    // environment identities.
    let metadata = load_database_variable_result(heap, interner, package, ".__NAMESPACE__.")
        .ok()
        .filter(|value| matches!(heap.object(*value), Some(RObject::Environment { .. })))
        .ok_or_else(|| format!("lazy-load database '{filebase}' has no namespace metadata"))?;
    env::define(
        heap,
        namespace,
        interner.intern_symbol(".__NAMESPACE__."),
        metadata,
    )
    .map_err(|_| "cannot install lazy namespace metadata".to_string())?;

    // Installation rewrites the build-time path to this library directory.
    let path = heap.alloc(RObject::String(vec![interner.intern_string(dir)]));
    env::define(heap, metadata, interner.intern_symbol("path"), path)
        .map_err(|_| "cannot install lazy namespace path".to_string())?;

    let roots = heap.eval.eval_roots.frame();
    roots.protect(metadata);
    let exports_sym = interner.intern_symbol("exports");
    let exports = env::lookup_in_frame(heap, metadata, exports_sym)
        .map(|binding| binding.value)
        .filter(|value| matches!(heap.object(*value), Some(RObject::Environment { .. })))
        .unwrap_or(fallback_exports);
    roots.protect(exports);
    if env::lookup_in_frame(heap, metadata, exports_sym).is_none() {
        env::define(heap, metadata, exports_sym, exports)
            .map_err(|_| "cannot install lazy exports metadata".to_string())?;
    }
    let lazydata_sym = interner.intern_symbol("lazydata");
    let mut lazydata = env::lookup_in_frame(heap, metadata, lazydata_sym)
        .map(|binding| binding.value)
        .filter(|value| matches!(heap.object(*value), Some(RObject::Environment { .. })));
    if let Some(env_id) = lazydata {
        roots.protect(env_id);
    }

    install_database_promises(
        heap,
        interner,
        package,
        database_index,
        namespace,
        false,
        true,
    )?;

    // Sysdata extends the namespace itself after the code database, while
    // lazydata populates the separate metadata environment exactly as
    // loadNamespace arranges. Bindings in auxiliary databases fetch through
    // database-indexed hidden tokens so a name collision can never select the
    // code database's same-named record.
    let sysdata = format!("{dir}/R/sysdata");
    if vfile::file_exists(heap, &format!("{sysdata}.rdx"))
        && vfile::file_exists(heap, &format!("{sysdata}.rdb"))
    {
        let index = attach_database(heap, interner, package, namespace, &sysdata)?;
        install_database_promises(heap, interner, package, index, namespace, true, false)?;
    }
    let data = format!("{dir}/data/Rdata");
    if vfile::file_exists(heap, &format!("{data}.rdx"))
        && vfile::file_exists(heap, &format!("{data}.rdb"))
    {
        let data_env = lazydata.unwrap_or_else(|| {
            let created = env::new_environment(heap, ValueId::EMPTY_ENV);
            roots.protect(created);
            created
        });
        let index = attach_database(heap, interner, package, namespace, &data)?;
        install_database_promises(heap, interner, package, index, data_env, true, false)?;
        if lazydata.is_none() {
            env::define(heap, metadata, lazydata_sym, data_env)
                .map_err(|_| "cannot install lazydata metadata".to_string())?;
            lazydata = Some(data_env);
        }
    }

    if let Some(database) = heap
        .packages
        .namespace_runtime
        .get_mut(package)
        .and_then(|runtime| runtime.lazy_databases.get_mut(database_index))
    {
        // Touch the backing enum so future embedded databases share this
        // installation path rather than growing a parallel fetch path.
        let _ = &database.backing;
    }
    if let Some(runtime) = heap.packages.namespace_runtime.get_mut(package) {
        runtime.exports_env = Some(exports);
        runtime.lazydata_env = lazydata;
    }
    Ok((metadata, exports, lazydata))
}
