//! Filesystem metadata, permissions, timestamps, links, and executable lookup.

use super::super::*;
use super::fs_ops::virtual_dir_exists;
use super::paths::expanded_paths;

pub(in crate::primitives) fn set_file_time(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let values = eval_args(heap, interner, args, caller_env, 2)?;
    let paths = expanded_paths(heap, interner, values[0], "invalid 'path' argument")?;
    let times = coercion::coerce_double(heap, interner, values[1], Some(caller_env))?;
    let times = r_core::prim::numeric_vector(heap, times);
    if times.is_empty() && !paths.is_empty() {
        return Err(EvalError::TypeError("'time' must be of length at least one").into());
    }
    let mut result = Vec::with_capacity(paths.len());
    for (path, &seconds) in paths.iter().zip(times.iter().cycle()) {
        let ok = if !seconds.is_finite() || path.is_empty() || path == "\0NA" {
            false
        } else if heap.io.browser_files_enabled {
            r_core::vfile::browser_metadata_mut(heap, path).is_some_and(|meta| {
                meta.modified = Some(seconds);
                meta.accessed = Some(seconds);
                true
            })
        } else {
            r_core::path_policy::resolve_host_write_path(heap.io.path_policy.as_ref(), path)
                .is_some_and(|host| set_host_time(&host, seconds).is_ok())
        };
        result.push(i32::from(ok));
    }
    heap.eval.visible = false;
    Ok(heap.alloc(RObject::Logical(result)))
}

fn set_host_time(path: &str, seconds: f64) -> std::io::Result<()> {
    use std::time::{Duration, UNIX_EPOCH};
    let duration =
        Duration::try_from_secs_f64(seconds.abs()).map_err(|_| std::io::ErrorKind::InvalidInput)?;
    let time = if seconds < 0. {
        UNIX_EPOCH.checked_sub(duration)
    } else {
        UNIX_EPOCH.checked_add(duration)
    }
    .ok_or(std::io::ErrorKind::InvalidInput)?;
    let metadata = std::fs::metadata(path)?;
    if !metadata.is_file() && !metadata.is_dir() {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    std::fs::File::open(path)?.set_times(
        std::fs::FileTimes::new()
            .set_accessed(time)
            .set_modified(time),
    )
}

pub(in crate::primitives) fn sys_chmod_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // chmod each path to the octal mode, reporting per-file success
    // exactly as GNU — missing files yield FALSE, not an error.
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let paths = string_vec(heap, interner, operands[0]);
    let mode_text =
        string_operand(heap, interner, operands[1]).unwrap_or_else(|| "0644".to_string());
    let trimmed = mode_text.trim_start_matches('0');
    let mode =
        u32::from_str_radix(if trimmed.is_empty() { "0" } else { trimmed }, 8).unwrap_or(0o644);
    let mut out = Vec::new();
    for path in &paths {
        if heap.io.browser_files_enabled {
            let ok = r_core::vfile::browser_metadata_mut(heap, path).is_some_and(|meta| {
                meta.mode = Some(mode & 0o7777);
                true
            });
            out.push(i32::from(ok));
            continue;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let ok =
                r_core::path_policy::resolve_host_write_path(heap.io.path_policy.as_ref(), path)
                    .and_then(|host| {
                        std::fs::metadata(&host)
                            .map(|_| {
                                std::fs::set_permissions(
                                    &host,
                                    std::fs::Permissions::from_mode(mode),
                                )
                                .is_ok()
                            })
                            .ok()
                    })
                    .unwrap_or(false);
            out.push(ok as i32);
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            let _ = mode;
            out.push(0);
        }
    }
    Ok(heap.alloc(RObject::Logical(out)))
}

pub(in crate::primitives) fn file_info_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's file.info(..., extra_cols = TRUE) returns a data.frame with
    // columns size, isdir, mode (octmode integer), mtime/ctime/atime (POSIXct),
    // and (when extra_cols is TRUE) uid, gid, uname, grname, with row.names = paths.
    let mut paths: Vec<String> = Vec::new();
    let mut extra_cols = true;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        if tag_name.as_deref() == Some("extra_cols") {
            extra_cols = logical_scalar(heap, value);
        } else {
            paths.extend(string_vec(heap, interner, value));
        }
        cursor = cdr;
    }

    let na_real = f64::from_bits(r_core::object::NA_REAL_BITS);
    let na_int = r_core::object::NA_INTEGER;
    let na_str = interner.intern_string("\0NA");
    let empty_str = interner.intern_string("");

    let n = paths.len();
    let mut sizes = Vec::with_capacity(n);
    let mut dirs = Vec::with_capacity(n);
    let mut modes = Vec::with_capacity(n);
    let mut mtimes = Vec::with_capacity(n);
    let mut ctimes = Vec::with_capacity(n);
    let mut atimes = Vec::with_capacity(n);
    let mut uids = Vec::with_capacity(n);
    let mut gids = Vec::with_capacity(n);
    let mut unames = Vec::with_capacity(n);
    let mut grnames = Vec::with_capacity(n);
    // Directory listings commonly repeat one owner and group. Keep both
    // hits and misses local to this call so later grant changes and
    // account directory updates are observed.
    #[cfg(all(unix, not(target_os = "android"), not(target_arch = "wasm32")))]
    let (mut users, mut groups) = (
        std::collections::HashMap::new(),
        std::collections::HashMap::new(),
    );

    let sys_time_secs = |t: Result<std::time::SystemTime, std::io::Error>| -> f64 {
        match t {
            Ok(st) => match st.duration_since(std::time::UNIX_EPOCH) {
                Ok(d) => d.as_secs_f64(),
                Err(e) => -(e.duration().as_secs_f64()),
            },
            Err(_) => na_real,
        }
    };

    for path in &paths {
        let host_meta = if heap.io.browser_files_enabled {
            None
        } else {
            r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), path)
                .and_then(|host| std::fs::metadata(&host).ok())
        };
        if let Some(m) = host_meta {
            sizes.push(m.len() as f64);
            dirs.push(i32::from(m.is_dir()));
            mtimes.push(sys_time_secs(m.modified()));
            atimes.push(sys_time_secs(m.accessed()));
            #[cfg(unix)]
            {
                use std::os::unix::fs::{MetadataExt, PermissionsExt};
                modes.push((m.permissions().mode() & 0o7777) as i32);
                ctimes.push(m.ctime() as f64);
                uids.push(m.uid() as i32);
                gids.push(m.gid() as i32);
                #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
                if extra_cols && heap.io.host_process_allowed() {
                    use nix::unistd::{Gid, Group, Uid, User};
                    let user = *users.entry(m.uid()).or_insert_with(|| {
                        User::from_uid(Uid::from_raw(m.uid()))
                            .ok()
                            .flatten()
                            .map_or(empty_str, |user| interner.intern_string(&user.name))
                    });
                    let group = *groups.entry(m.gid()).or_insert_with(|| {
                        Group::from_gid(Gid::from_raw(m.gid()))
                            .ok()
                            .flatten()
                            .map_or(empty_str, |group| interner.intern_string(&group.name))
                    });
                    unames.push(user);
                    grnames.push(group);
                    continue;
                }
            }
            #[cfg(not(unix))]
            {
                modes.push(if m.is_dir() { 0o755 } else { 0o644 });
                ctimes.push(sys_time_secs(m.created()));
                uids.push(na_int);
                gids.push(na_int);
            }
            unames.push(empty_str);
            grnames.push(empty_str);
        } else if let Some(size) = r_core::vfile::browser_bytes(heap, path)
            .map(|bytes| Some(bytes.len()))
            .or_else(|| virtual_dir_exists(heap, path).then_some(None))
        {
            let meta = r_core::vfile::browser_metadata(heap, path);
            sizes.push(size.unwrap_or_default() as f64);
            dirs.push(i32::from(size.is_none()));
            modes.push(
                meta.mode
                    .unwrap_or(if size.is_some() { 0o644 } else { 0o755 }) as i32,
            );
            mtimes.push(meta.modified.unwrap_or(0.0));
            ctimes.push(0.0);
            atimes.push(meta.accessed.unwrap_or(0.0));
            uids.push(0);
            gids.push(0);
            unames.push(empty_str);
            grnames.push(empty_str);
        } else {
            sizes.push(na_real);
            dirs.push(na_int);
            modes.push(na_int);
            mtimes.push(na_real);
            ctimes.push(na_real);
            atimes.push(na_real);
            uids.push(na_int);
            gids.push(na_int);
            unames.push(na_str);
            grnames.push(na_str);
        }
    }

    let size_col = heap.alloc(RObject::Real(sizes));
    let isdir_col = heap.alloc(RObject::Logical(dirs));
    let mode_raw = heap.alloc(RObject::Integer(modes));
    let octmode_cls = heap.alloc(RObject::String(vec![interner.intern_string("octmode")]));
    let mode_col =
        copy_with_attrib(heap, interner, mode_raw, "class", octmode_cls).map_err(RSignal::from)?;

    let posix_cls = heap.alloc(RObject::String(vec![
        interner.intern_string("POSIXct"),
        interner.intern_string("POSIXt"),
    ]));
    let mtime_raw = heap.alloc(RObject::Real(mtimes));
    let mtime_col =
        copy_with_attrib(heap, interner, mtime_raw, "class", posix_cls).map_err(RSignal::from)?;
    let ctime_raw = heap.alloc(RObject::Real(ctimes));
    let ctime_col =
        copy_with_attrib(heap, interner, ctime_raw, "class", posix_cls).map_err(RSignal::from)?;
    let atime_raw = heap.alloc(RObject::Real(atimes));
    let atime_col =
        copy_with_attrib(heap, interner, atime_raw, "class", posix_cls).map_err(RSignal::from)?;

    let (cols, col_names): (Vec<ValueId>, Vec<&str>) = if extra_cols {
        let uid_col = heap.alloc(RObject::Integer(uids));
        let gid_col = heap.alloc(RObject::Integer(gids));
        let uname_col = heap.alloc(RObject::String(unames));
        let grname_col = heap.alloc(RObject::String(grnames));
        (
            vec![
                size_col, isdir_col, mode_col, mtime_col, ctime_col, atime_col, uid_col, gid_col,
                uname_col, grname_col,
            ],
            vec![
                "size", "isdir", "mode", "mtime", "ctime", "atime", "uid", "gid", "uname", "grname",
            ],
        )
    } else {
        (
            vec![
                size_col, isdir_col, mode_col, mtime_col, ctime_col, atime_col,
            ],
            vec!["size", "isdir", "mode", "mtime", "ctime", "atime"],
        )
    };

    let frame = heap.alloc(RObject::List(cols));
    let names_obj = heap.alloc(RObject::String(
        col_names
            .into_iter()
            .map(|c| interner.intern_string(c))
            .collect(),
    ));
    let frame =
        copy_with_attrib(heap, interner, frame, "names", names_obj).map_err(RSignal::from)?;
    let rn_obj = if paths.is_empty() {
        heap.alloc(RObject::Integer(Vec::new()))
    } else {
        heap.alloc(RObject::String(
            paths.iter().map(|p| interner.intern_string(p)).collect(),
        ))
    };
    let frame =
        copy_with_attrib(heap, interner, frame, "row.names", rn_obj).map_err(RSignal::from)?;
    let class_obj = heap.alloc(RObject::String(vec![interner.intern_string("data.frame")]));
    copy_with_attrib(heap, interner, frame, "class", class_obj).map_err(RSignal::from)
}

pub(in crate::primitives) fn sys_which_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Do not consult PATH or even probe an explicit host path unless
    // the session can run host commands. Sys.which never starts a process.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let names_in = string_vec(heap, interner, operands[0]);
    let permitted = heap.io.host_process_allowed();
    let search_path = heap.io.environment_value("PATH");
    let executable = |path: &std::path::Path| {
        path.is_file() && path.to_str().is_some_and(|p| accessible(heap, p, 1))
    };
    heap.check_allocation(names_in.len(), size_of::<r_core::intern::InternedStr>())?;
    let mut out = Vec::new();
    out.try_reserve_exact(names_in.len())
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    for name in &names_in {
        heap.check_numerical_limits()?;
        let path = std::path::Path::new(name);
        let found = if name == "\0NA" {
            Some(name.clone())
        } else if !permitted || name.is_empty() {
            None
        } else if name.contains(std::path::is_separator) {
            executable(path).then(|| name.clone())
        } else {
            search_path.as_ref().and_then(|dirs| {
                std::env::split_paths(dirs)
                    .map(|dir| dir.join(path))
                    .find(|candidate| executable(candidate))
                    .map(|candidate| candidate.to_string_lossy().into_owned())
            })
        };
        out.push(interner.intern_string(found.as_deref().unwrap_or_default()));
    }
    let result = heap.alloc(RObject::String(out));
    let interned_names: Vec<_> = names_in.iter().map(|n| interner.intern_string(n)).collect();
    let names_obj = heap.alloc(RObject::String(interned_names));
    copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
}

pub(in crate::primitives) fn sys_umask_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU do_sysumask uses NA for a visible query and returns the old
    // mask invisibly on a change. Only this interpreter's mask is changed.
    let args = eval_args(heap, interner, args, caller_env, 1)?;
    let mode = first_as_integer(heap, args[0]);
    let old = heap.io.umask_state;
    heap.eval.visible = mode == r_core::object::NA_INTEGER;
    if mode != r_core::object::NA_INTEGER {
        heap.io.umask_state = i64::from(mode);
    }
    let value = heap.alloc(RObject::Integer(vec![old as i32]));
    let class = heap.alloc(RObject::String(vec![interner.intern_string("octmode")]));
    copy_with_attrib(heap, interner, value, "class", class).map_err(RSignal::from)
}

pub(in crate::primitives) fn sys_readlink_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let Some(RObject::String(paths)) = heap.object(operands[0]) else {
        return Err(EvalError::TypeError("invalid 'paths' argument").into());
    };
    let missing = interner.intern_string("\0NA");
    let ordinary = interner.intern_string("");
    heap.check_allocation(paths.len(), size_of::<r_core::intern::InternedStr>())?;
    let mut out = Vec::new();
    out.try_reserve_exact(paths.len())
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    for &id in paths {
        heap.check_numerical_limits()?;
        let path = interner.string_text(id);
        let result = if heap.io.browser_files_enabled || heap.io.browser_files.contains_key(path) {
            if r_core::vfile::file_exists(heap, path) {
                ordinary
            } else {
                missing
            }
        } else if let Some(host) =
            r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), path)
        {
            // read_link itself works for dangling symlinks. Path::exists would
            // follow the target and misreport those links as missing.
            match std::fs::read_link(&host) {
                Ok(target) => interner.intern_string(&target.to_string_lossy()),
                Err(_) if std::fs::symlink_metadata(host).is_ok() => ordinary,
                Err(_) => missing,
            }
        } else {
            missing
        };
        out.push(result);
    }
    Ok(heap.alloc(RObject::String(out)))
}

fn accessible(heap: &Heap, path: &str, mode: i32) -> bool {
    if path.is_empty() || path == "\0NA" {
        return false;
    }
    let is_virtual_dir =
        r_core::vfile::browser_dir_exists(heap, path) || virtual_dir_exists(heap, path);
    if heap.io.browser_files_enabled || heap.io.browser_files.contains_key(path) || is_virtual_dir {
        let metadata = r_core::vfile::browser_metadata(heap, path);
        let permissions = metadata
            .mode
            .unwrap_or(if is_virtual_dir { 0o755 } else { 0o644 });
        return (r_core::vfile::file_exists(heap, path) || is_virtual_dir)
            && ((permissions >> 6) as i32 & mode) == mode;
    }
    let resolve = if mode & 2 != 0 {
        r_core::path_policy::resolve_host_write_path
    } else {
        r_core::path_policy::resolve_host_path
    };
    let Some(host) = resolve(heap.io.path_policy.as_ref(), path) else {
        return false;
    };
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    {
        use rustix::fs::{Access, access};
        let mut flags = Access::EXISTS;
        if mode & 1 != 0 {
            flags |= Access::EXEC_OK;
        }
        if mode & 2 != 0 {
            flags |= Access::WRITE_OK;
        }
        if mode & 4 != 0 {
            flags |= Access::READ_OK;
        }
        access(host.as_str(), flags).is_ok()
    }
    #[cfg(not(all(unix, not(target_arch = "wasm32"))))]
    std::fs::metadata(host).is_ok_and(|md| mode & 2 == 0 || !md.permissions().readonly())
}

pub(in crate::primitives) fn file_access_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let roots = heap.eval.eval_roots.frame();
    let args = r_core::prim::eval_args_rooted(heap, interner, args, caller_env, 2, &roots)?;
    let names = roots.protect(r_core::prim::materialize_operand(heap, args[0])?);
    if !matches!(heap.object(names), Some(RObject::String(_))) {
        return Err(EvalError::TypeError("invalid 'names' argument").into());
    }
    let mut value = roots.protect(r_core::prim::materialize_operand(heap, args[1])?);
    if vector_length(heap, value).is_some_and(|n| n > 1) {
        value = roots.protect(subset::extract_element_at(heap, value, 0)?);
    }
    let mode = coerce_integer(heap, interner, value, caller_env)?;
    let mode = first_as_integer(heap, mode);
    if !(0..=7).contains(&mode) {
        return Err(EvalError::TypeError("invalid 'mode' argument").into());
    }
    let Some(RObject::String(paths)) = heap.object(names) else {
        return Err(EvalError::TypeError("invalid 'names' argument").into());
    };
    heap.check_allocation(paths.len(), size_of::<i32>())?;
    let mut out = Vec::new();
    out.try_reserve_exact(paths.len())
        .map_err(|_| EvalError::TypeError("allocation is too large"))?;
    for &id in paths {
        heap.check_numerical_limits()?;
        out.push(if accessible(heap, interner.string_text(id), mode) {
            0
        } else {
            -1
        });
    }
    Ok(heap.alloc(RObject::Integer(out)))
}
