use super::codec::{Record, bytecode_error, record_envelope};
use r_core::eval::{EvalError, EvalResult, RSignal, eval, force_if_promise};
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::{gnuser, vfile};

/// Read only the requested extent. Retain the encoded bytes across
/// both codec passes and any reentrant hook, even if the hook rewrites
/// the source file. No plaintext staging buffer is necessary.
pub(crate) fn fetch_record(
    heap: &mut r_core::heap::Heap,
    interner: &mut SymbolInterner,
    path: &str,
    (offset, length): (u32, u32),
    mode: i32,
    hook: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bad_extent = || EvalError::TypeError("bad offset/length argument");
    let offset = offset as usize;
    let length = length as usize;
    let end = offset.checked_add(length).ok_or_else(bad_extent)?;
    let available = vfile::file_len(heap, path).map_err(|error| {
        let reason = match error.kind() {
            std::io::ErrorKind::NotFound => "No such file or directory",
            std::io::ErrorKind::PermissionDenied => "Permission denied",
            _ => "cannot read file",
        };
        EvalError::Condition(format!("cannot open file '{path}': {reason}"))
    })?;
    if end > available {
        return Err(bad_extent().into());
    }
    let encoded = heap.reserve_diagnostic(length)?;
    let raw = vfile::read_file_at(heap, path, offset, length).map_err(|e| {
        if e.kind() == std::io::ErrorKind::UnexpectedEof {
            bad_extent()
        } else {
            EvalError::Condition(format!("read failed on {path}"))
        }
    })?;
    let corrupt = || EvalError::Condition(format!("lazy-load database '{path}' is corrupt"));
    let Some(record) = record_envelope(&raw, mode) else {
        if let Some(&tag) = raw.get(4)
            && matches!(mode, 2 | 3)
            && !matches!(tag, b'0' | b'1' | b'2')
            && !(mode == 3 && tag == b'Z')
        {
            crate::primitives::signal_warning(
                heap,
                interner,
                &format!("unknown type in R_decompress{mode}"),
                caller_env,
            )?;
        }
        return Err(corrupt().into());
    };
    let global = heap.packages.global_env_id.unwrap_or(caller_env);
    let roots = heap.eval.eval_roots.frame();
    roots.protect(hook);
    let failure = std::cell::Cell::<Option<RSignal>>::new(None);
    let restore = |heap: &mut r_core::heap::Heap, interner: &mut SymbolInterner, keys: ValueId| {
        if hook == ValueId::NIL {
            failure.set(Some(
                EvalError::TypeError("no restore method available").into(),
            ));
            return None;
        }
        if heap
            .limits
            .node_cap
            .is_some_and(|cap| cap.saturating_sub(heap.live_count()) < 2)
        {
            failure.set(Some(
                EvalError::TypeError("arena node limit exceeded").into(),
            ));
            return None;
        }
        // GNU CallHook evaluates the hook object with a single, complete
        // character vector in the global environment. Preserve R signals.
        let args = heap.alloc(RObject::Pairlist {
            car: keys,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let call = heap.alloc(RObject::Language {
            car: hook,
            cdr: args,
            tag: ValueId::NIL,
        });
        match eval(heap, interner, call, global) {
            Ok(value) => Some(roots.protect(value)),
            Err(signal) => {
                failure.set(Some(signal));
                None
            }
        }
    };
    let namespace = |heap: &mut r_core::heap::Heap, interner: &mut SymbolInterner, name: &str| {
        // Only reactivate already decoded, bundled namespaces. Serialized names
        // must never cause a search of .libPaths() or evaluation of package files.
        crate::packages::asset_for_package(name)?;
        heap.packages.namespace_runtime.get(name)?.namespace_env?;
        match crate::primitives::load_namespace_impl(heap, interner, name) {
            Ok(value) => Some(roots.protect(value)),
            Err(signal) => {
                failure.set(Some(signal));
                None
            }
        }
    };
    let codec_window = match &record {
        Record::Stored(_) => None,
        Record::Compressed(compressed_record) => {
            let stream_buf = (compressed_record.expected as usize).clamp(1, 8192);
            heap.check_allocation(stream_buf, 1)?;
            let window = compressed_record.window_bytes();
            if window > 0 {
                Some(heap.reserve_workspace(window)?)
            } else {
                None
            }
        }
    };
    let issue = std::cell::Cell::new(None);
    let decoded = record
        .decode(
            heap,
            interner,
            global,
            Some(gnuser::PersistentRestore::LazyFetch {
                restore: &restore,
                namespace: &namespace,
                issue: &issue,
            }),
        )
        .map_err(|_| corrupt())?;
    drop(codec_window);
    if let Some(error) = failure.take() {
        return Err(error);
    }
    heap.check_numerical_limits()?;
    let Some((value, _)) = decoded else {
        if let Some(problem) = issue.get() {
            return Err(EvalError::Condition(bytecode_error(path, offset, length, problem)).into());
        }
        if mode == 0 && !matches!(raw.first(), Some(b'X' | b'B' | b'A' | b'\n')) {
            return Err(EvalError::TypeError("unknown input format").into());
        }
        return Err(corrupt().into());
    };
    roots.protect(value);
    drop(raw);
    drop(encoded);
    let value = force_if_promise(heap, interner, value)?;
    heap.eval.visible = true;
    Ok(value)
}
