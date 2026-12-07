use super::*;

/// `tempfile()`: a unique non-existent path inside the system tempdir —
/// process id plus a counter makes collision impossible within the session
/// exactly as GNU's pattern randomization does across sessions.
pub fn tempfile_primitive(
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
        &["pattern", "tmpdir", "fileext"],
    )?;
    let default_dir = if heap.io.browser_files_enabled {
        "/tmp".to_owned()
    } else {
        temporary_directory()
    };
    let component = |value, default: String, invalid, empty| -> Result<Vec<String>, EvalError> {
        let Some(value) = value else {
            return Ok(vec![default]);
        };
        if !matches!(heap.object(value), Some(RObject::String(_))) {
            return Err(EvalError::TypeError(invalid));
        }
        let parts = string_vec(heap, interner, value);
        if parts.is_empty() {
            return Err(EvalError::TypeError(empty));
        }
        Ok(parts)
    };
    let patterns = component(
        values[0],
        "file".to_owned(),
        "invalid filename pattern",
        "no 'pattern'",
    )?;
    let directories = component(
        values[1],
        default_dir,
        "invalid 'tempdir' value",
        "no 'tempdir'",
    )?;
    let extensions = component(
        values[2],
        String::new(),
        "invalid file extension",
        "no 'fileext'",
    )?;
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let timestamp = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let pid = process_id();
    let count = patterns.len().max(directories.len()).max(extensions.len());
    let mut paths = Vec::with_capacity(count);
    for i in 0..count {
        let pattern = &patterns[i % patterns.len()];
        let dir = &directories[i % directories.len()];
        let extension = &extensions[i % extensions.len()];
        loop {
            let sequence = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let file = format!("{pattern}{pid:x}{timestamp:x}{sequence:x}{extension}");
            let path = std::path::Path::new(dir).join(file);
            let path = path.to_string_lossy();
            if !r_core::vfile::file_exists(heap, &path) {
                paths.push(interner.intern_string(&path));
                break;
            }
        }
    }
    Ok(heap.alloc(RObject::String(paths)))
}

pub(super) fn process_id() -> u32 {
    #[cfg(target_arch = "wasm32")]
    {
        1
    } // A browser worker has one isolated process namespace.
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::process::id()
    }
}

/// GNU's session Rtmp directory exactly as InitTempDir arranges — one
/// private directory per session, created uniquely on first use inside
/// the host temp root and answering every later tempdir()/tempfile()
/// exactly as GNU's per-session lattice. The check argument re-creates
/// the directory when a foreign removal erased it exactly as GNU's
/// tempdir(check=) arranges.
pub(super) fn session_temp_directory(heap: &mut Heap, check: bool) -> String {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (heap, check);
        "/tmp".to_owned()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        if heap.io.browser_files_enabled {
            return "/tmp".to_owned();
        }
        if let Some(ref existing) = heap.io.session_temp_dir
            && (!check || std::path::Path::new(existing).is_dir())
        {
            return existing.clone();
        }
        static TMPDIR_COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let base = std::env::temp_dir();
        let pid = std::process::id();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        for _ in 0..256 {
            let seq = TMPDIR_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let tag = ((nanos as u64)
                .wrapping_mul(6364136223846793005)
                .wrapping_add((pid as u64) << 16)
                .wrapping_add(seq as u64))
                & 0x00ff_ffff;
            let candidate = base.join(format!("Rtmp{tag:06x}"));
            if std::fs::create_dir(&candidate).is_ok() {
                let path = candidate.to_string_lossy().into_owned();
                heap.io.session_temp_dir = Some(path.clone());
                return path;
            }
        }
        base.to_string_lossy().into_owned()
    }
}

pub(super) fn temporary_directory() -> String {
    #[cfg(target_arch = "wasm32")]
    {
        "/tmp".to_owned()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::env::temp_dir().to_string_lossy().into_owned()
    }
}

/// GNU's `R_getProcTime` snapshot: process CPU usage from the host and
/// elapsed wall time since this session's creation. Non-Unix hosted
/// targets that lack a safe getrusage adapter retain zero CPU slots, but
/// the elapsed slot is portable across native and wasm sessions.
fn proc_time_values(heap: &Heap) -> [f64; 5] {
    let cpu = r_system_math::process_cpu_time().unwrap_or_default();
    [
        cpu.user_seconds,
        cpu.system_seconds,
        heap.timing.elapsed_seconds(),
        cpu.child_user_seconds,
        cpu.child_system_seconds,
    ]
}

/// Allocate the five-slot named/classed proc_time vector exactly as
/// GNU's do_proctime arranges.
fn proc_time_object(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: [f64; 5],
) -> EvalResult {
    let values = heap.alloc(RObject::Real(values.to_vec()));
    let names = heap.alloc(RObject::String(
        [
            "user.self",
            "sys.self",
            "elapsed",
            "user.child",
            "sys.child",
        ]
        .iter()
        .map(|s| interner.intern_string(s))
        .collect(),
    ));
    let class = heap.alloc(RObject::String(vec![interner.intern_string("proc_time")]));
    let with_names =
        copy_with_attrib(heap, interner, values, "names", names).map_err(RSignal::from)?;
    copy_with_attrib(heap, interner, with_names, "class", class).map_err(RSignal::from)
}

/// system.time(expr) — times the raw expression exactly as GNU,
/// returning the proc.time-shaped named vector.
pub fn system_time_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let raw_expr = match heap.object(args) {
        Some(RObject::Pairlist { car, .. }) => *car,
        _ => ValueId::NIL,
    };
    let start = proc_time_values(heap);
    let _ = eval(heap, interner, raw_expr, caller_env)?;
    let end = proc_time_values(heap);
    let delta = [
        end[0] - start[0],
        end[1] - start[1],
        end[2] - start[2],
        end[3] - start[3],
        end[4] - start[4],
    ];
    let result = proc_time_object(heap, interner, delta)?;
    heap.eval.visible = true;
    Ok(result)
}

/// system2 — command execution: stdout=TRUE captures output lines as a
/// character vector; the bare form returns the exit status invisibly.
pub fn system2_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let bound = bind_formals(
        heap,
        interner,
        args,
        caller_env,
        &[
            "command", "args", "stdout", "stderr", "stdin", "input", "env", "wait",
        ],
    )?;
    let command = bound[0]
        .and_then(|v| string_operand(heap, interner, v))
        .unwrap_or_default();
    let cmd_args: Vec<String> = match bound[1] {
        Some(v) => {
            let interned = strings_of_value(heap, interner, v).map_err(RSignal::from)?;
            interned
                .iter()
                .map(|s| interner.string_text(*s).to_string())
                .collect()
        }
        None => Vec::new(),
    };
    let capture = bound[2]
        .and_then(|v| {
            if matches!(heap.object(v), Some(RObject::Logical(_))) {
                logical_or_na(heap, v)
            } else {
                // stdout = "path" redirects; treated as no capture here.
                Some(false)
            }
        })
        .unwrap_or(false);
    let output = std::process::Command::new(&command)
        .args(&cmd_args)
        .output();
    match output {
        Ok(result) => {
            if capture {
                let text = String::from_utf8_lossy(&result.stdout);
                let lines: Vec<_> = text
                    .split('\n')
                    .filter(|l| !l.is_empty())
                    .map(|l| interner.intern_string(l))
                    .collect();
                return Ok(heap.alloc(RObject::String(lines)));
            }
            let status = result.status.code().unwrap_or(0);
            Ok(heap.alloc(RObject::Integer(vec![status])))
        }
        Err(e) => Err(RSignal::from(EvalError::Condition(format!(
            "system2 failed: {e}"
        )))),
    }
}

/// path.expand — tilde expansion against the HOME environment variable,
/// vectorized over the input exactly as GNU.
pub fn path_expand_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let positional = eval_args(heap, interner, args, caller_env, 1)?;
    let x = positional
        .first()
        .copied()
        .ok_or(EvalError::TypeError("path.expand requires input"))?;
    let vals = strings_of_value(heap, interner, x).map_err(RSignal::from)?;
    let home = std::env::var("HOME").unwrap_or_default();
    let expanded: Vec<_> = vals
        .iter()
        .map(|s| {
            let text = interner.string_text(*s);
            let out = if text == "~" {
                home.clone()
            } else if let Some(rest) = text.strip_prefix("~/") {
                format!("{}/{}", home, rest)
            } else {
                text.to_string()
            };
            interner.intern_string(&out)
        })
        .collect();
    Ok(heap.alloc(RObject::String(expanded)))
}

/// Run a command capturing stdout trimmed — the system identity shells
/// share exactly.
pub fn run_command_output(cmd: &str, args: &[&str]) -> Result<String, std::io::Error> {
    let output = std::process::Command::new(cmd).args(args).output()?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

pub(super) fn sys_setenv_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Tagged pairs name = value exactly as GNU — one result per
    // variable exactly as the vector arrangement arranges, names
    // containing '=' invalid exactly as the POSIX arrangement.
    let mut results: Vec<i32> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, evaluated)?;
        let mut ok = 0i32;
        if let (Some(n), Some(val)) = (name, string_operand(heap, interner, v))
            && !n.is_empty()
            && !n.contains('=')
        {
            heap.io.env_vars.insert(n, Some(val));
            ok = 1;
        }
        results.push(ok);
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    Ok(heap.alloc(RObject::Logical(results)))
}

pub(super) fn sys_getenv_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's public getenv.R wrapper coerces both x and unset through
    // as.character before the two-argument internal entry. rport exposes the
    // same public surface directly, so preserve that coercion here.
    let values = eval_matched_args(heap, interner, args, caller_env, &["x", "unset", "names"])?;
    let names_arg = match values[0] {
        Some(value) => coerce_character(heap, interner, value)?,
        None => ValueId::NIL,
    };
    let unset_arg = match values[1] {
        Some(value) => coerce_character(heap, interner, value)?,
        None => {
            let empty = interner.intern_string("");
            heap.alloc(RObject::String(vec![empty]))
        }
    };
    let unset_values = string_vec(heap, interner, unset_arg);
    if unset_values.len() != 1 {
        return Err(EvalError::TypeError("wrong type for argument").into());
    }
    let unset_text = unset_values[0].clone();
    let names = string_vec(heap, interner, names_arg);
    let out: Vec<r_core::intern::InternedStr> = names
        .iter()
        .map(|n| {
            // Session overrides first, the genuine process
            // environment as the fallback. Variables absent
            // everywhere resolve to unset exactly as GNU.
            let resolved: Option<String> = match heap.io.env_vars.get(n) {
                Some(Some(v)) => Some(v.clone()),
                Some(None) => None,
                None => std::env::var(n).ok(),
            };
            let text = match resolved {
                Some(v) => v,
                None => unset_text.clone(),
            };
            interner.intern_string(&text)
        })
        .collect();
    let result = heap.alloc(RObject::String(out));
    // getenv.R: isTRUE(names) always attaches names; otherwise a vectorized
    // query attaches them unless isFALSE(names). Numeric nonzero is not TRUE
    // for this surface exactly as GNU's isTRUE/isFALSE arrange.
    let (names_true, names_false) = match values[2].and_then(|value| heap.object(value).cloned()) {
        Some(RObject::Logical(items)) => match items.first().copied() {
            Some(1) => (true, false),
            Some(0) => (false, true),
            _ => (false, false),
        },
        _ => (false, false),
    };
    if names_true || (names.len() > 1 && !names_false) {
        let name_ids: Vec<r_core::intern::InternedStr> =
            names.iter().map(|n| interner.intern_string(n)).collect();
        let names_vec = heap.alloc(RObject::String(name_ids));
        if let Ok(named) = names_assign_core(heap, interner, result, names_vec) {
            return Ok(named);
        }
    }
    Ok(result)
}

pub(super) fn unlink_builtin(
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
    let recursive = values[1].is_some_and(|value| logical_scalar(heap, value));
    let mut failed = false;
    for path in string_vec(heap, interner, values[0].unwrap_or(ValueId::NIL)) {
        if heap.io.browser_files_enabled {
            failed |= r_core::vfile::browser_unlink(heap, &path, recursive).is_err();
            continue;
        }
        // The central contract owns removal exactly as the write
        // path arranges — virtual entries drop, enabled mode
        // never escapes to the host. Host directories keep their
        // recursive removal where the host is reachable at all.
        let virtual_hit = heap.io.browser_files.contains_key(&path);
        let _ = r_core::vfile::remove_file(heap, &path);
        if !virtual_hit
            && !heap.io.browser_files_enabled
            && let Some(host) =
                r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), &path)
        {
            let p = std::path::Path::new(&host);
            if p.is_dir() {
                let _ = std::fs::remove_dir_all(p);
            }
        }
    }
    Ok(heap.alloc(RObject::Integer(vec![i32::from(failed)])))
}

pub(super) fn dir_create_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let mut recursive = false;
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
        if tag_name.as_deref() == Some("recursive") {
            if let Some(RObject::Logical(vals)) = heap.object(v) {
                recursive =
                    !vals.is_empty() && vals[0] != 0 && vals[0] != r_core::object::NA_INTEGER;
            }
        } else if positional == 1 {
            path_arg = v;
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let mut created = true;
    for path in string_vec(heap, interner, path_arg) {
        if heap.io.browser_files_enabled {
            created &= r_core::vfile::browser_create_dir(heap, &path, recursive).is_ok();
            continue;
        }
        let host_path = r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), &path);
        let result = match &host_path {
            Some(host) => {
                if recursive {
                    std::fs::create_dir_all(host)
                } else {
                    std::fs::create_dir(host)
                }
            }
            None => Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "path refused",
            )),
        };
        if result.is_err() {
            created = false;
        } else {
            // 0777 & ~umask exactly as GNU's mkdir discipline.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = 0o777 & !heap.io.umask_state & 0o7777;
                if let Some(host) = &host_path {
                    let _ = std::fs::set_permissions(
                        host,
                        std::fs::Permissions::from_mode(mode as u32),
                    );
                }
            }
        }
    }
    Ok(heap.alloc(RObject::Logical(vec![if created { 1 } else { 0 }])))
}

pub(super) fn list_dirs_builtin(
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
    // GNU's default path is the working directory exactly as the
    // usage line arranges — an absent argument still enumerates.
    let mut roots = string_vec(heap, interner, path_arg);
    if roots.is_empty() {
        roots.push(".".to_string());
    }
    let mut out: Vec<r_core::intern::InternedStr> = Vec::new();
    for root in &roots {
        // GNU's recursive listing leads with the root itself —
        // empty text under full.names=FALSE exactly as "." resolves.
        if recursive {
            let text = if full_names {
                root.clone()
            } else {
                String::new()
            };
            out.push(interner.intern_string(&text));
        }
        let mut collected: Vec<String> = Vec::new();
        // The echoed root line keeps the user-facing text exactly as
        // GNU; descent walks the resolved host path, denial mirroring
        // the unreadable-directory empty listing.
        // Implied directories enumerate from key structure exactly
        // as the flat store arranges — every ancestor segment of
        // every key beneath the root is a directory that exists.
        if heap.io.browser_files_enabled {
            let mut entries = r_core::vfile::browser_entries(heap, root);
            entries.sort_unstable();
            for (relative, directory) in entries {
                if directory && (recursive || !relative.contains('/')) {
                    let text = if full_names {
                        format!("{}/{relative}", root.trim_end_matches('/'))
                    } else {
                        relative
                    };
                    out.push(interner.intern_string(&text));
                }
            }
            continue;
        }
        let host_root = r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), root);
        let mut stack: Vec<(String, String)> = match host_root {
            Some(host) => vec![(host, String::new())],
            None => Vec::new(),
        };
        while let Some((dir, rel)) = stack.pop() {
            if let Ok(entries) = std::fs::read_dir(&dir) {
                let mut names: Vec<String> = entries
                    .flatten()
                    .filter(|e| e.path().is_dir())
                    .map(|e| e.file_name().to_string_lossy().to_string())
                    .collect();
                names.sort();
                for name in names {
                    let child_rel = if rel.is_empty() {
                        name.clone()
                    } else {
                        format!("{rel}/{name}")
                    };
                    collected.push(child_rel.clone());
                    if recursive {
                        stack.push((format!("{dir}/{name}"), child_rel));
                    }
                }
            }
        }
        // GNU sorts the full relative listing byte-wise.
        collected.sort();
        for rel in collected {
            let text = if full_names {
                format!("{root}/{rel}")
            } else {
                rel
            };
            out.push(interner.intern_string(&text));
        }
    }
    Ok(heap.alloc(RObject::String(out)))
}

pub(super) fn system_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // system(cmd, intern): intern=FALSE streams child output and
    // returns the exit status invisibly; intern=TRUE captures
    // stdout into a character vector — one element per line —
    // exactly as GNU.
    let mut positional: Vec<ValueId> = Vec::new();
    let mut intern = false;
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        let evaluated = eval(heap, interner, car, caller_env)?;
        let v = force_if_promise(heap, interner, evaluated)?;
        match tag_name.as_deref() {
            Some("intern") => {
                intern = matches!(heap.object(v), Some(RObject::Logical(vals)) if vals.first().copied().unwrap_or(0) == 1);
            }
            _ => positional.push(v),
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    let command = positional
        .first()
        .and_then(|v| string_operand(heap, interner, *v))
        .unwrap_or_default();
    let (stdout, status) = std::process::Command::new("sh")
        .arg("-c")
        .arg(&command)
        .output()
        .map(|out| (out.stdout, out.status.code().unwrap_or(0)))
        .unwrap_or((Vec::new(), 127));
    if intern {
        // GNU splits captured output into lines; a trailing newline
        // does not yield a spurious empty final element.
        let stdout = String::from_utf8_lossy(&stdout);
        let mut lines: Vec<r_core::intern::InternedStr> = stdout
            .split('\n')
            .map(|line| interner.intern_string(line))
            .collect();
        if matches!(lines.last(), Some(last) if interner.string_text(*last).is_empty()) {
            lines.pop();
        }
        heap.eval.visible = true;
        return Ok(heap.alloc(RObject::String(lines)));
    }
    // Child stdout is part of the console's chronological byte stream:
    // routing through IoState preserves the transcript exactly as the
    // post-split output lanes arrange, rather than writing only the
    // legacy buffer.
    heap.io.emit_bytes(&stdout);
    heap.eval.visible = false;
    Ok(heap.alloc(RObject::Integer(vec![status])))
}

pub(super) fn sys_chmod_builtin(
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
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let ok = if heap.io.browser_files_enabled {
                // Permission bits have no meaning over a keyspace
                // — the operation answers exactly the existence
                // GNU keys it on, nothing more.
                r_core::vfile::file_exists(heap, path)
            } else {
                r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), path)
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
                    .unwrap_or(false)
            };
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

pub(super) fn file_info_builtin(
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
        } else if let Some(bytes) = r_core::vfile::browser_bytes(heap, path) {
            sizes.push(bytes.len() as f64);
            dirs.push(0);
            modes.push(0o644);
            mtimes.push(0.0);
            ctimes.push(0.0);
            atimes.push(0.0);
            uids.push(0);
            gids.push(0);
            unames.push(empty_str);
            grnames.push(empty_str);
        } else if virtual_dir_exists(heap, path) {
            sizes.push(0.0);
            dirs.push(1);
            modes.push(0o755);
            mtimes.push(0.0);
            ctimes.push(0.0);
            atimes.push(0.0);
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

pub(super) fn sys_getlocale_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // The process locale is the C locale in this runtime exactly
    // as a default POSIX session; category validation follows
    // GNU's exact error.
    let operands = eval_args(heap, interner, args, caller_env, 1).unwrap_or_default();
    let valid = [
        "LC_ALL",
        "LC_COLLATE",
        "LC_CTYPE",
        "LC_MONETARY",
        "LC_NUMERIC",
        "LC_TIME",
        "LC_MESSAGES",
        "LC_PAPER",
        "LC_MEASUREMENT",
    ];
    if let Some(first) = operands.first() {
        let category = string_operand(heap, interner, *first).unwrap_or_default();
        if !category.is_empty() && !valid.contains(&category.as_str()) {
            return Err(EvalError::Condition("invalid 'category' argument".to_string()).into());
        }
    }
    let ctype = heap.io.locale_ctype.as_str();
    let text = if matches!(ctype, "C" | "POSIX" | "") {
        "C".to_owned()
    } else {
        // GNU forces LC_NUMERIC to C even when every other category follows
        // the environment. Sys.getlocale()'s composite order is collate,
        // ctype, monetary, numeric, time, messages.
        format!("{ctype}/{ctype}/{ctype}/C/{ctype}/{ctype}")
    };
    let locale = interner.intern_string(&text);
    Ok(heap.alloc(RObject::String(vec![locale])))
}

pub(super) fn sys_setlocale_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let valid = [
        "LC_ALL",
        "LC_COLLATE",
        "LC_CTYPE",
        "LC_MONETARY",
        "LC_NUMERIC",
        "LC_TIME",
        "LC_MESSAGES",
        "LC_PAPER",
        "LC_MEASUREMENT",
    ];
    let mut category_arg: Option<ValueId> = None;
    let mut locale_arg: Option<ValueId> = None;
    let mut positional: Vec<ValueId> = Vec::new();
    let mut cursor = args;
    while let Some((car, cdr, tag)) = pairlist_parts(heap, cursor) {
        let evaluated = eval(heap, interner, car, caller_env)?;
        let value = force_if_promise(heap, interner, evaluated)?;
        let tag_name = match heap.object(tag) {
            Some(RObject::Symbol { name, .. }) => Some(interner.symbol_name(*name).to_string()),
            _ => None,
        };
        match tag_name.as_deref() {
            Some("category") => category_arg = Some(value),
            Some("locale") => locale_arg = Some(value),
            _ => positional.push(value),
        }
        if cdr == ValueId::NIL {
            break;
        }
        cursor = cdr;
    }
    if category_arg.is_none() && !positional.is_empty() {
        category_arg = Some(positional.remove(0));
    }
    if locale_arg.is_none() && !positional.is_empty() {
        locale_arg = Some(positional.remove(0));
    }
    let category = category_arg
        .and_then(|v| string_operand(heap, interner, v))
        .unwrap_or_else(|| "LC_ALL".to_string());
    if !valid.contains(&category.as_str()) {
        return Err(EvalError::Condition("invalid 'category' argument".to_string()).into());
    }
    let requested = locale_arg
        .and_then(|v| string_operand(heap, interner, v))
        .unwrap_or_default();
    if requested.is_empty() {
        let ctype = heap.io.locale_ctype.as_str();
        let text = if matches!(ctype, "C" | "POSIX" | "") {
            "C".to_owned()
        } else if category == "LC_ALL" {
            format!("{ctype}/{ctype}/{ctype}/C/{ctype}/{ctype}")
        } else {
            ctype.to_owned()
        };
        let locale = interner.intern_string(&text);
        return Ok(heap.alloc(RObject::String(vec![locale])));
    }
    let supported = matches!(requested.as_str(), "C" | "POSIX")
        || run_command_output("locale", &["-a"])
            .map(|out| out.lines().any(|line| line.trim() == requested))
            .unwrap_or(false);
    if supported {
        if matches!(category.as_str(), "LC_ALL" | "LC_CTYPE") {
            heap.io.locale_ctype = requested.clone();
        }
        let locale = interner.intern_string(&requested);
        Ok(heap.alloc(RObject::String(vec![locale])))
    } else {
        let call = heap.eval.primitive_call;
        crate::primitives::conditions::signal_warning_with_call(
            heap,
            interner,
            &format!("OS reports request to set locale to \"{requested}\" cannot be honored"),
            caller_env,
            call,
        )?;
        let empty = interner.intern_string("");
        Ok(heap.alloc(RObject::String(vec![empty])))
    }
}

pub(super) fn sys_info_builtin(heap: &mut Heap, interner: &mut SymbolInterner) -> EvalResult {
    // The eight-field system identity vector exactly as GNU's
    // ordering — uname fields first, user identity trailing.
    let sysname = run_command_output("uname", &["-s"]).unwrap_or_else(|_| "unknown".to_string());
    let release = run_command_output("uname", &["-r"]).unwrap_or_else(|_| "unknown".to_string());
    let version = run_command_output("uname", &["-v"]).unwrap_or_else(|_| "unknown".to_string());
    let nodename = run_command_output("uname", &["-n"]).unwrap_or_else(|_| "unknown".to_string());
    let machine = run_command_output("uname", &["-m"]).unwrap_or_else(|_| "unknown".to_string());
    let user = std::env::var("USER").unwrap_or_else(|_| "unknown".to_string());
    // GNU R reads `login` from getlogin() (exposed portably via `logname`),
    // falling back to "unknown" when no login session is attached.
    let login = run_command_output("logname", &[])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string());
    let fields = [
        ("sysname", sysname),
        ("release", release),
        ("version", version),
        ("nodename", nodename),
        ("machine", machine),
        ("login", login),
        ("user", user.clone()),
        ("effective_user", user),
    ];
    let values: Vec<_> = fields
        .iter()
        .map(|(_, v)| interner.intern_string(v.trim()))
        .collect();
    let names: Vec<_> = fields
        .iter()
        .map(|(n, _)| interner.intern_string(n))
        .collect();
    let result = heap.alloc(RObject::String(values));
    let names_obj = heap.alloc(RObject::String(names));
    copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
}

pub(super) fn sys_which_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // PATH resolution per name exactly as GNU — found commands
    // yield their absolute path, missing ones the empty string,
    // the input names riding as the names attribute.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let names_in = string_vec(heap, interner, operands[0]);
    let path_var = std::env::var("PATH").unwrap_or_default();
    let dirs: Vec<&str> = path_var.split(':').collect();
    let mut out: Vec<r_core::intern::InternedStr> = Vec::new();
    for name in &names_in {
        let mut found = String::new();
        if name.contains('/') {
            if std::path::Path::new(name).exists() {
                found = name.clone();
            }
        } else {
            for dir in &dirs {
                let candidate = format!("{dir}/{name}");
                if std::path::Path::new(&candidate).exists() {
                    found = candidate;
                    break;
                }
            }
        }
        out.push(interner.intern_string(&found));
    }
    let result = heap.alloc(RObject::String(out));
    let interned_names: Vec<_> = names_in.iter().map(|n| interner.intern_string(n)).collect();
    let names_obj = heap.alloc(RObject::String(interned_names));
    copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
}

pub(super) fn sys_localeconv_builtin(heap: &mut Heap, interner: &mut SymbolInterner) -> EvalResult {
    // The C locale's conversion table exactly as a default POSIX
    // session — 18 fields in GNU's order, numeric fields empty.
    let fields = [
        "decimal_point",
        "thousands_sep",
        "grouping",
        "int_curr_symbol",
        "currency_symbol",
        "mon_decimal_point",
        "mon_thousands_sep",
        "mon_grouping",
        "positive_sign",
        "negative_sign",
        "int_frac_digits",
        "frac_digits",
        "p_cs_precedes",
        "p_sep_by_space",
        "n_cs_precedes",
        "n_sep_by_space",
        "p_sign_posn",
        "n_sign_posn",
    ];
    let values: Vec<r_core::intern::InternedStr> = fields
        .iter()
        .map(|f| interner.intern_string(if *f == "decimal_point" { "." } else { "" }))
        .collect();
    let names: Vec<_> = fields.iter().map(|f| interner.intern_string(f)).collect();
    let result = heap.alloc(RObject::String(values));
    let names_obj = heap.alloc(RObject::String(names));
    copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
}

pub(super) fn sys_umask_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's mask is octal-rendered integer with the octmode class.
    // The argument form sets and returns the OLD mask invisibly;
    // the empty form reports the current one.
    let raw = raw_args(heap, args);
    let render = |heap: &mut Heap, interner: &mut SymbolInterner, mask: i64| -> EvalResult {
        let value = heap.alloc(RObject::Integer(vec![mask as i32]));
        let class = heap.alloc(RObject::String(vec![interner.intern_string("octmode")]));
        copy_with_attrib(heap, interner, value, "class", class).map_err(RSignal::from)
    };
    if raw.is_empty() {
        return render(heap, interner, heap.io.umask_state);
    }
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let text = string_operand(heap, interner, operands[0]).unwrap_or_default();
    let parsed = i64::from_str_radix(text.trim(), 8).unwrap_or(0);
    let old_mask = heap.io.umask_state;
    heap.io.umask_state = parsed;
    heap.eval.visible = false;
    render(heap, interner, old_mask)
}

pub(super) fn normalize_path_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's canonicalization contract: existing paths resolve
    // symlinks and relative segments; mustWork=FALSE passes
    // missing entries through verbatim while mustWork=TRUE errors
    // with the system message; NA propagates.
    let mut positional: Vec<ValueId> = Vec::new();
    let mut must_work: Option<bool> = Some(false);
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
            Some("mustWork") => {
                must_work = match heap.object(v) {
                    Some(RObject::Logical(vals)) => match vals.first().copied() {
                        Some(x) if x == r_core::object::NA_INTEGER => None,
                        Some(0) => Some(false),
                        Some(_) => Some(true),
                        None => Some(false),
                    },
                    _ => Some(logical_scalar(heap, v)),
                };
            }
            Some("winslash") => {}
            Some(_) => positional.push(v),
            None => positional.push(v),
        }
        cursor = next;
    }
    let paths = string_vec(
        heap,
        interner,
        positional.first().copied().unwrap_or(ValueId::NIL),
    );
    let mut out: Vec<r_core::intern::InternedStr> = Vec::new();
    for (i, path) in paths.iter().enumerate() {
        if path == "\0NA" {
            let msg = format!("path[{}]=\"NA\": No such file or directory", i + 1);
            match must_work {
                Some(true) => return Err(EvalError::Condition(msg).into()),
                None => {
                    signal_warning(heap, interner, &msg, caller_env)?;
                    out.push(interner.intern_string("\0NA"));
                    continue;
                }
                Some(false) => {
                    out.push(interner.intern_string("\0NA"));
                    continue;
                }
            }
        }
        if heap.io.browser_files_enabled
            && r_core::vfile::file_exists(heap, path)
            && let Ok(canonical) = r_core::vfile::browser_absolute(heap, path)
        {
            out.push(interner.intern_string(&canonical));
            continue;
        }
        let host_resolution = if heap.io.browser_files_enabled {
            None
        } else {
            r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), path)
                .and_then(|host| std::fs::canonicalize(&host).ok())
        };
        match host_resolution {
            Some(resolved) => {
                let text = resolved.to_string_lossy().to_string();
                // macOS canonicalize surfaces the /private prefix —
                // GNU's realpath does the same, so it rides through.
                out.push(interner.intern_string(&text));
            }
            None => {
                let msg = format!("path[{}]=\"{}\": No such file or directory", i + 1, path);
                match must_work {
                    Some(true) => return Err(EvalError::Condition(msg).into()),
                    None => {
                        signal_warning(heap, interner, &msg, caller_env)?;
                        out.push(interner.intern_string(path));
                    }
                    Some(false) => {
                        out.push(interner.intern_string(path));
                    }
                }
            }
        }
    }
    Ok(heap.alloc(RObject::String(out)))
}

pub(super) fn list_files_builtin(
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
    let full_names = lookup("full.names", 3).is_some_and(|value| logical_scalar(heap, value));
    let host_root = if heap.io.browser_files_enabled {
        String::new()
    } else {
        r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), &root)
            .unwrap_or_else(|| "\0refused".to_owned())
    };
    let pattern = lookup("pattern", 1).and_then(|v| string_operand(heap, interner, v));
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
    if let Some(p) = &pattern {
        regex_workspace_guard(p)?;
    }
    let matches_pattern = |name: &str| -> bool {
        match &pattern {
            None => true,
            Some(p) => {
                let (pat, text) = if ignore_case {
                    (p.to_lowercase(), name.to_lowercase())
                } else {
                    (p.clone(), name.to_string())
                };
                r_core::regex::regex_search(&pat, &text).is_some()
            }
        }
    };
    let mut out: Vec<String> = Vec::new();
    let mut scan = |dir: &str, prefix: &str, out: &mut Vec<String>, depth: usize| {
        let entries = match std::fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(_) => return,
        };
        let mut names: Vec<String> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        for name in names {
            let hidden = name.starts_with('.');
            if hidden && !all_files {
                continue;
            }
            let rel = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{}/{}", prefix, name)
            };
            let full = format!("{}/{}", dir, name);
            let is_dir = std::path::Path::new(&full).is_dir();
            if matches_pattern(&name) {
                out.push(rel.clone());
            }
            if recursive && is_dir && depth < 64 {
                // Recursive descent continues into subdirectories
                // regardless of the pattern exactly as GNU.
                let mut sub_out = Vec::new();
                scan_dir_entries(
                    &full,
                    &rel,
                    &mut sub_out,
                    depth + 1,
                    all_files,
                    recursive,
                    include_dirs,
                    &matches_pattern,
                );
                out.extend(sub_out);
            }
        }
    };
    #[allow(clippy::too_many_arguments)] // algorithm-shaped signature exactly as the GNU/Fortran port arranges
    fn scan_dir_entries(
        dir: &str,
        prefix: &str,
        out: &mut Vec<String>,
        depth: usize,
        all_files: bool,
        recursive: bool,
        include_dirs: bool,
        matches_pattern: &dyn Fn(&str) -> bool,
    ) {
        let entries = match std::fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(_) => return,
        };
        let mut names: Vec<String> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        for name in names {
            let hidden = name.starts_with('.');
            if hidden && !all_files {
                continue;
            }
            let rel = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{}/{}", prefix, name)
            };
            let full = format!("{}/{}", dir, name);
            let is_dir = std::path::Path::new(&full).is_dir();
            // Recursive listings skip directory entries themselves
            // unless include.dirs — descent happens either way
            // exactly as GNU.
            let skip_dir_entry = recursive && is_dir && !include_dirs;
            if !skip_dir_entry && matches_pattern(&name) {
                out.push(rel.clone());
            }
            if recursive && is_dir && depth < 64 {
                scan_dir_entries(
                    &full,
                    &rel,
                    out,
                    depth + 1,
                    all_files,
                    recursive,
                    include_dirs,
                    matches_pattern,
                );
            }
        }
    }
    #[allow(clippy::too_many_arguments)] // mirrors scan_dir_entries exactly over the byte-store tree
    fn scan_virtual_entries(
        keys: &[String],
        dir: &str,
        prefix: &str,
        out: &mut Vec<String>,
        depth: usize,
        all_files: bool,
        recursive: bool,
        include_dirs: bool,
        matches_pattern: &dyn Fn(&str) -> bool,
    ) {
        // The session filesystem carries pinned resources even when browser
        // mode is off: reads hit those exact paths through vfile, so directory
        // listing must reconstruct the same tree. Directories are implicit in
        // the key prefixes exactly as the browser store's entries helper
        // arranges.
        let dir_prefix = format!("{}/", dir.trim_end_matches('/'));
        let mut children: std::collections::BTreeMap<String, bool> =
            std::collections::BTreeMap::new();
        for key in keys {
            let Some(rest) = key.strip_prefix(&dir_prefix) else {
                continue;
            };
            let Some((name, tail)) = rest.split_once('/') else {
                children.insert(rest.to_string(), false);
                continue;
            };
            if !name.is_empty() && !tail.is_empty() {
                children.insert(name.to_string(), true);
            }
        }
        for (name, is_dir) in children {
            let hidden = name.starts_with('.');
            if hidden && !all_files {
                continue;
            }
            let rel = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{}/{}", prefix, name)
            };
            let skip_dir_entry = recursive && is_dir && !include_dirs;
            if !skip_dir_entry && matches_pattern(&name) {
                out.push(rel.clone());
            }
            if recursive && is_dir && depth < 64 {
                scan_virtual_entries(
                    keys,
                    &format!("{}/{}", dir.trim_end_matches('/'), name),
                    &rel,
                    out,
                    depth + 1,
                    all_files,
                    recursive,
                    include_dirs,
                    matches_pattern,
                );
            }
        }
    }
    let scan_matches = |out: &mut Vec<String>| {
        if all_files && !no_dots && !recursive {
            out.insert(0, "..".to_string());
            out.insert(0, ".".to_string());
        }
    };
    if heap.io.browser_files_enabled {
        for (relative, directory) in r_core::vfile::browser_entries(heap, &root) {
            if (!recursive && relative.contains('/'))
                || (recursive && directory && !include_dirs)
                || (!all_files && relative.split('/').any(|part| part.starts_with('.')))
            {
                continue;
            }
            if matches_pattern(relative.rsplit('/').next().unwrap_or(&relative)) {
                out.push(relative);
            }
        }
    } else {
        scan_dir_entries(
            &host_root,
            "",
            &mut out,
            0,
            all_files,
            recursive,
            include_dirs,
            &matches_pattern,
        );
        let virtual_keys: Vec<String> = heap.io.browser_files.keys().cloned().collect();
        let mut virtual_out = Vec::new();
        scan_virtual_entries(
            &virtual_keys,
            &root,
            "",
            &mut virtual_out,
            0,
            all_files,
            recursive,
            include_dirs,
            &matches_pattern,
        );
        for entry in virtual_out {
            if !out.iter().any(|existing| existing == &entry) {
                out.push(entry);
            }
        }
    }
    scan_matches(&mut out);
    // GNU byte-sorts the entire result — dots, hidden, visible
    // in one ordering exactly as the oracle pins.
    out.sort();
    if full_names {
        for entry in &mut out {
            *entry = format!("{}/{entry}", root.trim_end_matches('/'));
        }
    }
    let _ = &mut scan;
    let _ = recursive;
    let interned: Vec<_> = out.iter().map(|s| interner.intern_string(s)).collect();
    Ok(heap.alloc(RObject::String(interned)))
}

pub(super) fn extsoftversion_builtin(heap: &mut Heap, interner: &mut SymbolInterner) -> EvalResult {
    // GNU's named character vector — versions this runtime
    // honestly reports for the libraries it actually uses.
    // GNU's canonical ten-name shape exactly as the oracle pins.
    let pairs: Vec<(&str, &str)> = vec![
        ("zlib", "1.3"),
        ("bzlib", "1.0.8"),
        ("xz", "5.4.5"),
        ("PCRE", ""),
        ("ICU", ""),
        ("TRE", ""),
        (
            "iconv",
            if cfg!(target_os = "macos") {
                "Apple or GNU libiconv 1.11 /usr/lib/libiconv.2.dylib"
            } else {
                ""
            },
        ),
        ("readline", ""),
        ("BLAS", ""),
        ("curl", ""),
    ];
    let values: Vec<_> = pairs
        .iter()
        .map(|(_, v)| interner.intern_string(v))
        .collect();
    let result = heap.alloc(RObject::String(values));
    let names: Vec<_> = pairs
        .iter()
        .map(|(n, _)| interner.intern_string(n))
        .collect();
    let names_obj = heap.alloc(RObject::String(names));
    copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
}

pub(super) fn file_append_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Pairwise recycled append exactly as GNU — result length is
    // the longer operand, each element the success of its pair.
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let targets = string_vec(heap, interner, operands[0]);
    let sources = string_vec(heap, interner, operands[1]);
    let n = targets.len().max(sources.len());
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let target = &targets[i % targets.len().max(1)];
        let source = &sources[i % sources.len().max(1)];
        // Append is read-concatenate-write through the virtual
        // layer exactly as the flat store arranges — the bytes
        // either side travel the same contract.
        let virtual_mode = heap.io.browser_files_enabled
            || heap.io.browser_files.contains_key(source)
            || heap.io.browser_files.contains_key(target);
        let success = if virtual_mode {
            match r_core::vfile::read_file(heap, source) {
                Ok(bytes) => {
                    let mut combined = r_core::vfile::read_file(heap, target).unwrap_or_default();
                    combined.extend_from_slice(&bytes);
                    r_core::vfile::write_file(heap, target, &combined).is_ok()
                }
                Err(_) => false,
            }
        } else {
            r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), source)
                .and_then(|host_source| std::fs::read(&host_source).ok())
                .and_then(|bytes| {
                    use std::io::Write;
                    r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), target)
                        .and_then(|host_target| {
                            std::fs::OpenOptions::new()
                                .append(true)
                                .open(&host_target)
                                .and_then(|mut f| f.write_all(&bytes))
                                .ok()
                        })
                })
                .is_some()
        };
        out.push(success as i32);
    }
    Ok(heap.alloc(RObject::Logical(out)))
}

pub(super) fn file_link_builtin(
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
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let f = &from[i % from.len().max(1)];
        let t = &to[i % to.len().max(1)];
        let host_t = r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), t);
        let success = if id == FILE_LINK {
            match (
                r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), f),
                host_t,
            ) {
                (Some(host_f), Some(host_t)) => std::fs::hard_link(&host_f, &host_t).is_ok(),
                _ => false,
            }
        } else {
            #[cfg(unix)]
            {
                host_t
                    .map(|ht| std::os::unix::fs::symlink(f, &ht).is_ok())
                    .unwrap_or(false)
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

pub(super) fn sys_readlink_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // Non-links read back as the empty string exactly as GNU;
    // missing paths are NA.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let paths = string_vec(heap, interner, operands[0]);
    let interned: Vec<_> = paths
        .iter()
        .map(|p| {
            let host = r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), p);
            match host {
                None => interner.intern_string("\0NA"),
                Some(host) if !std::path::Path::new(&host).exists() => {
                    interner.intern_string("\0NA")
                }
                Some(host) => match std::fs::read_link(&host) {
                    Ok(target) => interner.intern_string(&target.to_string_lossy()),
                    Err(_) => interner.intern_string(""),
                },
            }
        })
        .collect();
    Ok(heap.alloc(RObject::String(interned)))
}

pub(super) fn file_size_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let paths = string_vec(heap, interner, operands[0]);
    let out: Vec<f64> = paths
        .iter()
        .map(|p| {
            match r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), p)
                .and_then(|host| std::fs::metadata(&host).ok())
            {
                Some(md) => md.len() as f64,
                None => f64::from_bits(r_core::object::NA_REAL_BITS),
            }
        })
        .collect();
    Ok(heap.alloc(RObject::Real(out)))
}

pub(super) fn file_mtime_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // POSIXct class pair exactly as GNU's file.mtime — seconds
    // since epoch, missing paths NA.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let paths = string_vec(heap, interner, operands[0]);
    let out: Vec<f64> = paths
        .iter()
        .map(|p| {
            match r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), p)
                .and_then(|host| std::fs::metadata(&host).and_then(|md| md.modified()).ok())
            {
                Some(mtime) => mtime
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs_f64())
                    .unwrap_or(0.0),
                None => f64::from_bits(r_core::object::NA_REAL_BITS),
            }
        })
        .collect();
    let result = heap.alloc(RObject::Real(out));
    let posix: Vec<_> = ["POSIXct", "POSIXt"]
        .iter()
        .map(|s| interner.intern_string(s))
        .collect();
    let class_obj = heap.alloc(RObject::String(posix));
    copy_with_attrib(heap, interner, result, "class", class_obj).map_err(RSignal::from)
}

pub(super) fn file_access_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's access matrix: mode 0 existence — 0 success, -1
    // failure exactly as the POSIX return convention.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let paths = string_vec(heap, interner, operands[0]);
    let out: Vec<i32> = paths
        .iter()
        .map(
            |p| match r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), p) {
                Some(host) if std::path::Path::new(&host).exists() => 0,
                _ => -1,
            },
        )
        .collect();
    Ok(heap.alloc(RObject::Integer(out)))
}

fn virtual_dir_exists(heap: &Heap, path: &str) -> bool {
    if r_core::vfile::browser_dir_exists(heap, path) {
        return true;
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

pub(super) fn dir_exists_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let paths = string_vec(heap, interner, operands[0]);
    let out: Vec<i32> = paths
        .iter()
        .map(|p| {
            if heap.io.browser_files_enabled {
                i32::from(virtual_dir_exists(heap, p))
            } else if r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), p)
                .is_some_and(|path| std::path::Path::new(&path).is_dir())
                || virtual_dir_exists(heap, p)
            {
                1
            } else {
                0
            }
        })
        .collect();
    Ok(heap.alloc(RObject::Logical(out)))
}

pub(super) fn file_create_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let paths = string_vec(heap, interner, operands[0]);
    let out: Vec<i32> = paths
        .iter()
        .map(|p| {
            // Existence and creation both ride the central contract
            // — virtual entries create in the store exactly as the
            // write path arranges, enabled mode never escapes.
            if heap.io.browser_files_enabled || heap.io.browser_files.contains_key(p) {
                if r_core::vfile::file_exists(heap, p) {
                    return 0;
                }
                return if r_core::vfile::write_file(heap, p, &[]).is_ok() {
                    1
                } else {
                    0
                };
            }
            let host = r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), p);
            if host
                .as_deref()
                .map(|h| std::path::Path::new(h).exists())
                .unwrap_or(true)
            {
                0
            } else {
                match std::fs::File::create(host.as_deref().unwrap_or(p)) {
                    Ok(_) => {
                        // GNU applies the process mask at creation —
                        // 0666 & ~umask — shadowed through the heap
                        // state Sys.umask mutates.
                        #[cfg(unix)]
                        {
                            use std::os::unix::fs::PermissionsExt;
                            let mode = 0o666 & !heap.io.umask_state & 0o7777;
                            let _ = std::fs::set_permissions(
                                p,
                                std::fs::Permissions::from_mode(mode as u32),
                            );
                        }
                        1
                    }
                    Err(_) => 0,
                }
            }
        })
        .collect();
    Ok(heap.alloc(RObject::Logical(out)))
}

pub(super) fn capabilities_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's 19-capability vector in canonical order — support
    // values reflecting this runtime honestly: Unicode string
    // handling and sockets yes, X11/aqua/Tcl no.
    let entries: [(&str, bool); 19] = [
        ("jpeg", false),
        ("png", false),
        ("tiff", false),
        ("tcltk", false),
        ("X11", false),
        ("aqua", false),
        ("http/ftp", true),
        ("sockets", true),
        ("libxml", true),
        ("fifo", true),
        ("cledit", false),
        ("iconv", true),
        ("NLS", true),
        ("Rprof", false),
        ("profmem", false),
        ("cairo", false),
        ("ICU", true),
        ("long.double", true),
        ("libcurl", true),
    ];
    let what = eval_args_up_to(heap, interner, args, caller_env, 1)?
        .first()
        .copied()
        .unwrap_or(ValueId::NIL);
    let selected = if what == ValueId::NIL {
        entries.to_vec()
    } else {
        let requested = string_vec(heap, interner, what);
        requested
            .iter()
            .filter_map(|name| entries.iter().find(|(entry, _)| name == entry).copied())
            .collect()
    };
    let values: Vec<i32> = selected.iter().map(|(_, v)| i32::from(*v)).collect();
    let result = heap.alloc(RObject::Logical(values));
    let names: Vec<_> = selected
        .iter()
        .map(|(n, _)| interner.intern_string(n))
        .collect();
    let names_obj = heap.alloc(RObject::String(names));
    copy_with_attrib(heap, interner, result, "names", names_obj).map_err(RSignal::from)
}

pub(super) fn bindtextdomain_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let domain = string_operand(heap, interner, operands[0]);
    let dir = string_operand(heap, interner, operands[1]);
    match (domain.as_deref(), dir) {
        // Querying one domain returns its registered directory.
        (Some(d), None) if !d.is_empty() => match heap.io.text_domains.get(d) {
            Some(registered) => {
                let text = registered.clone();
                Ok(heap.alloc(RObject::String(vec![interner.intern_string(&text)])))
            }
            None => Ok(ValueId::NIL),
        },
        // Registering returns the directory exactly as GNU.
        (Some(d), Some(dir_text)) if !d.is_empty() => {
            heap.io.text_domains.insert(d.to_string(), dir_text.clone());
            Ok(heap.alloc(RObject::String(vec![interner.intern_string(&dir_text)])))
        }
        // A NULL domain queries the state as a whole — truthy when
        // any registration exists, matching GNU's non-null answer.
        (None, None) => {
            if heap.io.text_domains.is_empty() {
                Ok(ValueId::NIL)
            } else {
                Ok(heap.alloc(RObject::Logical(vec![1])))
            }
        }
        _ => Ok(ValueId::NIL),
    }
}

pub(super) fn proc_time_builtin(heap: &mut Heap, interner: &mut SymbolInterner) -> EvalResult {
    proc_time_object(heap, interner, proc_time_values(heap))
}

pub(super) fn dirname_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // The parent path: everything before the final separator, with
    // trailing separators stripped first exactly as GNU's dirname.
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let texts: Vec<String> = match heap.object(operands[0]) {
        Some(RObject::String(vals)) => vals
            .iter()
            .map(|v| interner.string_text(*v).to_string())
            .collect(),
        _ => Vec::new(),
    };
    let out: Vec<r_core::intern::InternedStr> = texts
        .iter()
        .map(|path| {
            let trimmed = path.trim_end_matches('/');
            match trimmed.rfind('/') {
                Some(0) => "/".to_string(),
                Some(pos) => trimmed[..pos].to_string(),
                None => ".".to_string(),
            }
        })
        .map(|s| interner.intern_string(&s))
        .collect();
    Ok(heap.alloc(RObject::String(out)))
}

/// Resolve a host zone by the identifier of its zoneinfo file. Embedded
/// browser sessions use the runtime's UTC default in the absence of TZ.
pub(super) fn system_timezone_name(heap: &Heap) -> Option<String> {
    if heap.io.browser_files_enabled {
        return Some("UTC".to_owned());
    }
    for path in [
        "/etc/localtime",
        "/usr/local/etc/localtime",
        "/var/db/timezone/localtime",
    ] {
        let Ok(target) = std::fs::read_link(path) else {
            continue;
        };
        let text = target.to_string_lossy();
        if let Some((_, zone)) = text
            .split_once("/zoneinfo/")
            .or_else(|| text.split_once("/zoneinfo.default/"))
            && !zone.is_empty()
        {
            return Some(zone.to_owned());
        }
    }
    let timezone = std::fs::read_to_string("/etc/timezone").ok()?;
    let zone = timezone.trim();
    if zone.is_empty() || zone.contains(char::is_whitespace) {
        return None;
    }
    Some(zone.to_owned())
}
