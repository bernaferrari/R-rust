//! Filesystem creation, mutation, linking, existence checks, and directory listing.

use super::super::*;
use super::listing;
use super::paths::expanded_paths;
use super::unlink;

pub(in crate::primitives) fn unlink_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let values = eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["x", "recursive", "force", "expand"],
    )?;
    let paths = string_vec(heap, interner, values[0].unwrap_or(ValueId::NIL));
    if paths.is_empty() {
        return Ok(heap.alloc(RObject::Integer(vec![0])));
    }
    // Validate every control before deleting anything. Never treat NA as true.
    let recursive = unlink::flag(heap, interner, values[1], "recursive", false)?;
    unlink::flag(heap, interner, values[2], "force", false)?;
    let expand = unlink::flag(heap, interner, values[3], "expand", true)?;
    let mut failed = false;
    for path in paths {
        if path == "\0NA" {
            failed = true;
            continue;
        }
        heap.check_numerical_limits()?;
        failed |= unlink::remove(heap, &path, recursive, expand);
    }
    heap.check_numerical_limits()?;
    Ok(heap.alloc(RObject::Integer(vec![i32::from(failed)])))
}

/// The browser file store supplies ErrorKind without an OS errno. Match
/// the file diagnostics produced by strerror on the native Unix path.
pub(in crate::primitives) fn file_reason(error: &std::io::Error) -> String {
    use std::io::ErrorKind;
    match error.kind() {
        ErrorKind::NotFound => "No such file or directory".into(),
        ErrorKind::AlreadyExists => "File exists".into(),
        ErrorKind::InvalidInput => "Invalid argument".into(),
        ErrorKind::IsADirectory => "Is a directory".into(),
        ErrorKind::NotADirectory => "Not a directory".into(),
        _ => {
            let text = error.to_string();
            text.split(" (os error ").next().unwrap_or(&text).to_owned()
        }
    }
}

pub(in crate::primitives) fn dir_create_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let args = r_core::prim::eval_matched_args_rooted(
        heap,
        interner,
        args,
        caller_env,
        &["path", "showWarnings", "recursive", "mode"],
        &roots,
    )?;
    // base::dir.create converts the mode before entering the filesystem.
    // Use the installed helper with a pre-forced value, including calls.
    let requested = if let Some(mode) = args[3] {
        let base = heap.packages.base_env_id.unwrap_or(ValueId::GLOBAL_ENV);
        let octal = roots.protect(evaluation::eval_call_with_values(
            heap,
            interner,
            base,
            "as.octmode",
            &[mode],
        )?);
        match heap.object(octal) {
            Some(RObject::Integer(v)) => v
                .first()
                .copied()
                .filter(|&n| n != r_core::object::NA_INTEGER)
                .unwrap_or(0o777),
            _ => return Err(EvalError::TypeError("invalid 'mode' argument").into()),
        }
    } else {
        0o777
    };
    let mode = (requested as u32) & !(heap.io.umask_state as u32) & 0o7777;
    let paths = expanded_paths(
        heap,
        interner,
        args[0].unwrap_or(ValueId::NIL),
        "invalid 'path' argument",
    )?;
    let [path] = paths.as_slice() else {
        return Err(EvalError::TypeError("invalid 'path' argument").into());
    };
    if path.is_empty() {
        return Err(EvalError::TypeError("zero-length 'path' argument").into());
    }
    let flag = |arg: Option<ValueId>, default: bool| -> Result<bool, EvalError> {
        match arg {
            Some(v) => Ok(coerce_logical_scalar(heap, v)?.unwrap_or(false)),
            None => Ok(default),
        }
    };
    let warn = flag(args[1], true)?;
    let recursive = flag(args[2], false)?;
    let result = if path == "\0NA" {
        return Ok(heap.alloc(RObject::Logical(vec![0])));
    } else if heap.io.browser_files_enabled {
        let result = r_core::vfile::browser_create_dir(heap, path, recursive);
        if result.is_ok()
            && mode != 0o755
            && let Some(meta) = r_core::vfile::browser_metadata_mut(heap, path)
        {
            meta.mode = Some(mode);
        }
        result
    } else {
        r_core::path_policy::gate_host_write_path(heap.io.path_policy.as_ref(), path).and_then(
            |host| {
                // Create only parents recursively. The leaf must still fail
                // with EEXIST and must never chmod an existing directory.
                if recursive && let Some(parent) = std::path::Path::new(&host).parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let builder = std::fs::DirBuilder::new();
                #[cfg(unix)]
                let builder = {
                    use std::os::unix::fs::DirBuilderExt;
                    let mut builder = builder;
                    builder.mode(mode);
                    builder
                };
                builder.create(host)?;
                Ok(())
            },
        )
    };
    if warn && let Err(error) = &result {
        let message = if error.kind() == std::io::ErrorKind::AlreadyExists {
            format!("'{path}' already exists")
        } else {
            format!(
                "cannot create dir '{path}', reason '{}'",
                file_reason(error)
            )
        };
        signal_warning(heap, interner, &message, caller_env)?;
    }
    Ok(heap.alloc(RObject::Logical(vec![i32::from(result.is_ok())])))
}

pub(in crate::primitives) fn list_dirs_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut full_names = true;
    let mut recursive = true;
    let mut path_arg = ValueId::NIL;
    let mut cursor = args;
    let mut positional = 0usize;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        positional += 1;
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, evaluated)?;
        match tag_name.as_deref() {
            Some("full.names") => {
                if let Some(RObject::Logical(vals)) = heap.object(v) {
                    full_names =
                        !vals.is_empty() && vals[0] != 0 && vals[0] != r_core::object::NA_INTEGER;
                }
            }
            Some("recursive") => {
                if let Some(RObject::Logical(vals)) = heap.object(v) {
                    recursive =
                        !vals.is_empty() && vals[0] != 0 && vals[0] != r_core::object::NA_INTEGER;
                }
            }
            _ => {
                if positional == 1 {
                    path_arg = v;
                }
            }
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    // GNU's default path is the working directory per the usage line —
    // an absent argument still enumerates.
    let mut roots = string_vec(heap, interner, path_arg);
    if roots.is_empty() {
        roots.push(".".to_string());
    }
    let mut listing = listing::Listing::new(heap, full_names, recursive, true);
    let mut out = Vec::new();
    for root in &roots {
        if listing.scan(root, |_, dir| dir)? && recursive {
            listing.push(root, "")?;
        }
        listing.paths.sort_unstable();
        listing.paths.dedup();
        out.extend(
            listing
                .paths
                .drain(..)
                .map(|path| interner.intern_string(&path)),
        );
    }
    Ok(heap.alloc(RObject::String(out)))
}

pub(in crate::primitives) fn list_files_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's directory listing contract: byte-sorted names, hidden
    // files excluded unless all.files, dot entries only with
    // all.files and dropped again by no.., regex pattern filtering,
    // recursive descent joining paths with the platform separator.
    let mut positional: Vec<ValueId> = Vec::new();
    let mut named: Vec<(String, ValueId)> = Vec::new();
    let mut cursor = args;
    for _ in 0..1000 {
        if cursor == ValueId::NIL {
            break;
        }
        let (car, tag, next) = match heap.object(cursor) {
            Some(RObject::Pairlist { car, tag, cdr, .. }) => (*car, *tag, *cdr),
            _ => break,
        };
        let vpre = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, vpre)?;
        match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => {
                named.push((interner.symbol_name(*name).to_string(), v))
            }
            _ => positional.push(v),
        }
        cursor = next;
    }
    let lookup = |name: &str, position: usize| -> Option<ValueId> {
        named
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| *v)
            .or_else(|| positional.get(position).copied())
    };
    let full_names = lookup("full.names", 3).is_some_and(|value| logical_scalar(heap, value));
    let all_files = lookup("all.files", 2)
        .map(|v| logical_scalar(heap, v))
        .unwrap_or(false);
    let recursive = lookup("recursive", 4)
        .map(|v| logical_scalar(heap, v))
        .unwrap_or(false);
    let ignore_case = lookup("ignore.case", 5)
        .map(|v| logical_scalar(heap, v))
        .unwrap_or(false);
    let no_dots = lookup("no..", 7)
        .map(|v| logical_scalar(heap, v))
        .unwrap_or(false);
    let include_dirs = lookup("include.dirs", 6)
        .map(|v| logical_scalar(heap, v))
        .unwrap_or(false);
    let pattern = match lookup("pattern", 1).and_then(|value| heap.object(value)) {
        None | Some(RObject::Nil) => None,
        Some(RObject::String(values)) if values.is_empty() => None,
        Some(RObject::String(values)) if interner.string_text(values[0]) != "\0NA" => {
            let raw = interner.string_text(values[0]);
            let folded;
            let pattern = if ignore_case {
                folded = raw.to_lowercase();
                folded.as_str()
            } else {
                raw
            };
            regex_workspace_guard(pattern)?;
            // list.files reports its own error without a TRE warning.
            r_core::regex::validate_posix_ere(pattern)
                .map_err(|_| EvalError::Condition("invalid 'pattern' regular expression".into()))?;
            Some(r_core::regex::SessionPattern::search(heap, pattern)?)
        }
        _ => return Err(EvalError::Condition("invalid 'pattern' argument".into()).into()),
    };
    let root_arg = lookup("path", 0);
    let root = match root_arg {
        Some(v) => {
            let paths = string_vec(heap, interner, v);
            if paths.is_empty() {
                return Ok(heap.alloc(RObject::String(Vec::new())));
            }
            paths[0].clone()
        }
        None => ".".to_string(),
    };
    let matches_pattern = |name: &str| -> bool {
        pattern.as_ref().is_none_or(|compiled| {
            let folded;
            let text = if ignore_case {
                folded = name.to_lowercase();
                folded.as_str()
            } else {
                name
            };
            compiled
                .find(&text.chars().collect::<Vec<_>>(), 0)
                .is_some()
        })
    };
    let mut listing = listing::Listing::new(heap, full_names, recursive, all_files);
    let opened = listing.scan(&root, |name, dir| {
        (!recursive || !dir || include_dirs) && matches_pattern(name)
    })?;
    if opened && all_files && !no_dots && !recursive {
        for dot in [".", ".."] {
            if matches_pattern(dot) {
                listing.push(&root, dot)?;
            }
        }
    }
    listing.paths.sort_unstable();
    listing.paths.dedup();
    let out = listing
        .paths
        .iter()
        .map(|path| interner.intern_string(path))
        .collect();
    Ok(heap.alloc(RObject::String(out)))
}

pub(in crate::primitives) fn file_append_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let Some(RObject::String(targets)) = heap.object(operands[0]) else {
        return Err(EvalError::TypeError("invalid 'file1' argument").into());
    };
    let Some(RObject::String(sources)) = heap.object(operands[1]) else {
        return Err(EvalError::TypeError("invalid 'file2' argument").into());
    };
    if targets.is_empty() {
        return Err(EvalError::TypeError("nothing to append to").into());
    }
    if sources.is_empty() {
        return Ok(heap.alloc(RObject::Logical(Vec::new())));
    }
    let n = targets.len().max(sources.len());
    heap.check_allocation(n, size_of::<i32>())?;
    let mut out = Vec::new();
    out.try_reserve_exact(n)
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    for i in 0..n {
        heap.check_numerical_limits()?;
        let path = |id| {
            let Some(RObject::String(paths)) = heap.object(id) else {
                unreachable!()
            };
            interner.string_text(paths[i % paths.len()])
        };
        let target = path(operands[0]);
        let source = path(operands[1]);
        let result = r_core::vfile::append_file(heap, target, source);
        if result
            .as_ref()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::Interrupted)
        {
            heap.check_numerical_limits()?;
        }
        out.push(i32::from(result.is_ok()));
    }
    Ok(heap.alloc(RObject::Logical(out)))
}

pub(in crate::primitives) fn file_link_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    id: PrimitiveId,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let from = string_vec(heap, interner, operands[0]);
    let to = string_vec(heap, interner, operands[1]);
    let n = from.len().max(to.len());
    if heap.io.browser_files_enabled
        || heap.io.path_policy.is_some()
        || from.is_empty()
        || to.is_empty()
    {
        return Ok(heap.alloc(RObject::Logical(vec![0; n])));
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let f = &from[i % from.len()];
        let t = &to[i % to.len()];
        let success = if id == FILE_LINK {
            std::fs::hard_link(f, t).is_ok()
        } else {
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink(f, t).is_ok()
            }
            #[cfg(not(unix))]
            {
                false
            }
        };
        out.push(success as i32);
    }
    Ok(heap.alloc(RObject::Logical(out)))
}

pub(in crate::primitives) fn virtual_dir_exists(heap: &Heap, path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    if heap.io.browser_files_enabled {
        return r_core::vfile::browser_dir_exists(heap, path);
    }
    if r_core::vfile::installed_directory(heap, path) {
        return true;
    }
    if heap.io.browser_files.is_empty() {
        return false;
    }
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return true;
    }
    let prefix_abs = format!("{trimmed}/");
    let prefix_rel = format!("{}/", trimmed.trim_start_matches('/'));
    heap.io
        .browser_files
        .keys()
        .any(|k| k.starts_with(&prefix_abs) || k.starts_with(&prefix_rel))
}

pub(in crate::primitives) fn directory_exists(heap: &Heap, path: &str) -> bool {
    !path.is_empty()
        && path != "\0NA"
        && (virtual_dir_exists(heap, path)
            || (!heap.io.browser_files_enabled
                && r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), path)
                    .is_some_and(|path| std::path::Path::new(&path).is_dir())))
}

pub(in crate::primitives) fn dir_exists_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let paths = expanded_paths(heap, interner, operands[0], "invalid filename argument")?;
    let out = paths
        .iter()
        .map(|p| i32::from(directory_exists(heap, p)))
        .collect();
    Ok(heap.alloc(RObject::Logical(out)))
}

pub(in crate::primitives) fn file_create_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let paths = expanded_paths(heap, interner, operands[0], "invalid filename argument")?;
    let warn = coerce_logical_scalar(heap, operands[1])?.unwrap_or(true);
    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        if path == "\0NA" {
            out.push(0);
            continue;
        }
        match create_file(heap, &path) {
            Ok(()) => out.push(1),
            Err(error) => {
                if warn {
                    let message = error.to_string();
                    let reason = message.split(" (os error ").next().unwrap_or(&message);
                    signal_warning(
                        heap,
                        interner,
                        &format!("cannot create file '{path}', reason '{reason}'"),
                        caller_env,
                    )?;
                }
                out.push(0);
            }
        }
    }
    Ok(heap.alloc(RObject::Logical(out)))
}

fn create_file(heap: &mut Heap, path: &str) -> std::io::Result<()> {
    let mode = 0o666 & !(heap.io.umask_state as u32);
    if heap.io.browser_files_enabled || heap.io.browser_files.contains_key(path) {
        let existing = r_core::vfile::file_exists(heap, path);
        r_core::vfile::write_file(heap, path, &[])?;
        if !existing
            && mode != 0o644
            && let Some(meta) = r_core::vfile::browser_metadata_mut(heap, path)
        {
            meta.mode = Some(mode);
        }
        return Ok(());
    }
    let host = r_core::path_policy::gate_host_write_path(heap.io.path_policy.as_ref(), path)?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(mode);
    }
    options.open(host).map(|_| ())
}
