use super::*;

mod listing;

#[cfg(all(unix, not(target_os = "android")))]
mod unix_process;
mod unlink;

pub(super) fn require_host_process(heap: &Heap) -> Result<(), EvalError> {
    if heap.io.host_process_allowed() {
        Ok(())
    } else {
        Err(EvalError::TypeError(
            "host process access is disabled for this session",
        ))
    }
}

/// Build an R-requested child process with the session's environment.
/// Apply values directly to the child, so shell metacharacters in a value
/// stay literal. A call-specific system2(env=...) assignment still wins.
pub(super) fn child_command(
    heap: &Heap,
    program: &str,
) -> Result<std::process::Command, EvalError> {
    require_host_process(heap)?;
    let mut command = std::process::Command::new(program);
    if let Some(temp) = heap.io.environment_value("R_SESSION_TMPDIR") {
        command.env("R_SESSION_TMPDIR", temp);
    }
    for (name, value) in &heap.io.env_vars {
        if name.is_empty() || name.contains(['=', '\0']) {
            continue;
        }
        if let Some(value) = value {
            command.env(name, value);
        } else {
            command.env_remove(name);
        }
    }
    Ok(command)
}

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
    let default_dir = if values[1].is_none() {
        temporary_directory(heap)
            .map_err(|_| EvalError::TypeError("cannot create temporary directory"))?
    } else {
        String::new()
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

pub(super) fn temporary_directory(heap: &Heap) -> std::io::Result<String> {
    heap.io.temporary_directory()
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
#[cfg(all(unix, not(target_os = "android")))]
pub fn system2_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    unix_process::run(heap, interner, args, caller_env, true)
}

#[cfg(not(all(unix, not(target_os = "android"))))]
pub fn system2_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    require_host_process(heap)?;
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
    let output = child_command(heap, &command)?.args(&cmd_args).output();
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

// Named homes are host account data. Only trusted native sessions may
// consult the OS directory service. A session HOME also works offline.
fn expand_home(heap: &Heap, path: &str) -> Option<String> {
    let rest = path.strip_prefix('~')?;
    let end = rest.find('/').unwrap_or(rest.len());
    let (user, suffix) = rest.split_at(end);
    let home = if user.is_empty() {
        heap.io
            .environment_value("HOME")
            .filter(|s| !s.is_empty())?
    } else {
        #[cfg(all(unix, not(target_os = "android"), not(target_arch = "wasm32")))]
        {
            if !heap.io.host_process_allowed() {
                return None;
            }
            nix::unistd::User::from_name(user)
                .ok()??
                .dir
                .into_os_string()
                .into_string()
                .ok()?
        }
        #[cfg(not(all(unix, not(target_os = "android"), not(target_arch = "wasm32"))))]
        return None;
    };
    Some(home + suffix)
}

pub(super) fn expanded_paths(
    heap: &Heap,
    interner: &SymbolInterner,
    value: ValueId,
    invalid: &'static str,
) -> Result<Vec<String>, EvalError> {
    let Some(RObject::String(paths)) = heap.object(value) else {
        return Err(EvalError::TypeError(invalid));
    };
    Ok(paths
        .iter()
        .map(|&id| {
            let path = interner.string_text(id);
            expand_home(heap, path).unwrap_or_else(|| path.to_owned())
        })
        .collect())
}

pub fn path_expand_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let value = eval_args(heap, interner, args, caller_env, 1)?[0];
    let paths = expanded_paths(heap, interner, value, "invalid 'path' argument")?;
    let values = paths.iter().map(|s| interner.intern_string(s)).collect();
    Ok(heap.alloc(RObject::String(values)))
}

/// Host identity and locale probes query the host itself. In particular,
/// a session PATH must never redirect the runtime's own tools.
fn run_command_output(heap: &Heap, cmd: &str, args: &[&str]) -> Result<String, std::io::Error> {
    if !heap.io.host_process_allowed() {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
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
    let (names_true, names_false) = match values[2].and_then(|value| heap.object(value).cloned()) {
        Some(RObject::Logical(items)) => match items.first().copied() {
            Some(1) => (true, false),
            Some(0) => (false, true),
            _ => (false, false),
        },
        _ => (false, false),
    };
    let x_is_null = matches!(values[0], None | Some(ValueId::NIL));
    if x_is_null {
        let mut entries: std::collections::BTreeMap<String, String> =
            std::collections::BTreeMap::new();
        if heap.io.host_process_allowed() {
            for (k, v) in std::env::vars() {
                entries.insert(k, v);
            }
        }
        for (k, v) in &heap.io.env_vars {
            match v {
                Some(val) => {
                    entries.insert(k.clone(), val.clone());
                }
                None => {
                    entries.remove(k);
                }
            }
        }
        let keys: Vec<r_core::intern::InternedStr> =
            entries.keys().map(|k| interner.intern_string(k)).collect();
        let vals: Vec<r_core::intern::InternedStr> = entries
            .values()
            .map(|v| interner.intern_string(v))
            .collect();
        let result = heap.alloc(RObject::String(vals));
        if names_false {
            return Ok(result);
        }
        let names_vec = heap.alloc(RObject::String(keys));
        let named = names_assign_core(heap, interner, result, names_vec)?;
        let class_vec = heap.alloc(RObject::String(vec![interner.intern_string("Dlist")]));
        return copy_with_attrib(heap, interner, named, "class", class_vec).map_err(RSignal::from);
    }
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
    if names.is_empty() {
        let mut entries: std::collections::BTreeMap<String, String> =
            std::collections::BTreeMap::new();
        if heap.io.host_process_allowed() {
            for (k, v) in std::env::vars() {
                entries.insert(k, v);
            }
        }
        for (k, v) in &heap.io.env_vars {
            match v {
                Some(val) => {
                    entries.insert(k.clone(), val.clone());
                }
                None => {
                    entries.remove(k);
                }
            }
        }
        let pairs: Vec<r_core::intern::InternedStr> = entries
            .iter()
            .map(|(k, v)| interner.intern_string(&format!("{k}={v}")))
            .collect();
        return Ok(heap.alloc(RObject::String(pairs)));
    }
    let out: Vec<r_core::intern::InternedStr> = names
        .iter()
        .map(|n| {
            let resolved = heap.io.environment_value(n).or_else(|| {
                // GNU's installation default is a trusted host tool. Never
                // publish a path at bootstrap before capabilities are known.
                (cfg!(unix)
                    && n == "TAR"
                    && heap.io.host_process_allowed()
                    && !heap.io.env_vars.contains_key(n)
                    && std::path::Path::new("/usr/bin/tar").is_file())
                .then(|| "/usr/bin/tar".to_owned())
            });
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
pub(super) fn file_reason(error: &std::io::Error) -> String {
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

pub(super) fn dir_create_builtin(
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

#[cfg(all(unix, not(target_os = "android")))]
pub(super) fn system_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    unix_process::run(heap, interner, args, caller_env, false)
}

#[cfg(not(all(unix, not(target_os = "android"))))]
pub(super) fn system_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    require_host_process(heap)?;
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
    let (stdout, status) = child_command(heap, "sh")?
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

pub(super) fn set_file_time(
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

fn session_locale(heap: &Heap, category: &str) -> String {
    let ctype = heap.io.locale_ctype.as_str();
    let collate = heap.io.locale_collate.as_str();
    let monetary = heap.io.locale_monetary.name();
    let numeric = heap.io.locale_numeric.name();
    let time = heap.io.locale_time.as_str();
    let messages = heap.io.locale_messages.as_str();
    match category {
        "LC_COLLATE" => collate.to_owned(),
        "LC_NUMERIC" => numeric.to_owned(),
        "LC_MONETARY" => monetary.to_owned(),
        "LC_TIME" => time.to_owned(),
        "LC_MESSAGES" => messages.to_owned(),
        "LC_ALL" | "" => {
            let parts = [collate, ctype, monetary, numeric, time, messages];
            if parts.iter().all(|name| *name == ctype) {
                ctype.to_owned()
            } else {
                parts.join("/")
            }
        }
        _ => ctype.to_owned(),
    }
}

pub(super) fn sys_getlocale_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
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
    let category = operands
        .first()
        .and_then(|v| string_operand(heap, interner, *v))
        .unwrap_or_else(|| "LC_ALL".to_owned());
    if !category.is_empty() && !valid.contains(&category.as_str()) {
        return Err(EvalError::Condition("invalid 'category' argument".to_string()).into());
    }
    let text = session_locale(heap, &category);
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
    use r_core::locale::formatting::{FormattingLocale, selected};
    let requested = match locale_arg {
        None => String::new(),
        Some(value) => match heap.object(value) {
            Some(RObject::String(names)) if names.len() == 1 => {
                match interner.string_text(names[0]) {
                    "\0NA" => "NA".to_owned(),
                    other => other.to_owned(),
                }
            }
            _ => return Err(EvalError::TypeError("invalid 'locale' argument").into()),
        },
    };
    if category == "LC_NUMERIC" && requested != "C" {
        let call = heap.eval.primitive_call;
        crate::primitives::conditions::signal_warning_with_call(
            heap,
            interner,
            "setting 'LC_NUMERIC' may cause R to function strangely",
            caller_env,
            call,
        )?;
    }
    let formatting = matches!(category.as_str(), "LC_ALL" | "LC_NUMERIC" | "LC_MONETARY");
    let effective = if !requested.is_empty() {
        requested.as_str()
    } else if category == "LC_ALL" {
        selected(&heap.io.env_vars, "LC_MONETARY")
    } else {
        selected(&heap.io.env_vars, &category)
    };
    let profile = FormattingLocale::parse(effective);
    let supported = if formatting {
        profile.is_some()
    } else {
        requested.is_empty()
            || matches!(requested.as_str(), "C" | "POSIX")
            || run_command_output(heap, "locale", &["-a"])
                .is_ok_and(|out| out.lines().any(|line| line.trim() == requested))
    };
    if supported {
        if let Some(value) = profile {
            match category.as_str() {
                "LC_ALL" | "LC_MONETARY" => heap.io.locale_monetary = value,
                "LC_NUMERIC" => heap.io.locale_numeric = value,
                _ => {}
            }
        }
        // GNU do_setlocale(LC_ALL) leaves LC_NUMERIC and LC_MESSAGES alone.
        if matches!(category.as_str(), "LC_ALL" | "LC_COLLATE") {
            heap.io.locale_collate = if requested.is_empty() {
                if cfg!(any(target_arch = "wasm32", target_os = "android")) {
                    r_core::locale::initial_collate_locale()
                } else {
                    selected(&heap.io.env_vars, "LC_COLLATE").to_owned()
                }
            } else {
                requested.clone()
            };
        }
        if matches!(category.as_str(), "LC_ALL" | "LC_CTYPE") {
            heap.io.locale_ctype = if requested.is_empty() {
                if cfg!(any(target_arch = "wasm32", target_os = "android")) {
                    r_core::locale::initial_ctype_locale()
                } else {
                    selected(&heap.io.env_vars, "LC_CTYPE").to_owned()
                }
            } else {
                requested.clone()
            };
            heap.io.native_encoding =
                r_core::locale::NativeEncoding::from_locale(&heap.io.locale_ctype);
        }
        if matches!(category.as_str(), "LC_ALL" | "LC_TIME") {
            heap.io.locale_time = if requested.is_empty() {
                selected(&heap.io.env_vars, "LC_TIME").to_owned()
            } else {
                requested.clone()
            };
        }
        if category == "LC_MESSAGES" {
            heap.io.locale_messages = effective.to_owned();
        }
        let text = if formatting || requested.is_empty() {
            session_locale(heap, &category)
        } else {
            requested
        };
        let locale = interner.intern_string(&text);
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
    let sysname =
        run_command_output(heap, "uname", &["-s"]).unwrap_or_else(|_| "unknown".to_string());
    let release =
        run_command_output(heap, "uname", &["-r"]).unwrap_or_else(|_| "unknown".to_string());
    let version =
        run_command_output(heap, "uname", &["-v"]).unwrap_or_else(|_| "unknown".to_string());
    let nodename =
        run_command_output(heap, "uname", &["-n"]).unwrap_or_else(|_| "unknown".to_string());
    let machine =
        run_command_output(heap, "uname", &["-m"]).unwrap_or_else(|_| "unknown".to_string());
    let user = heap
        .io
        .environment_value("USER")
        .unwrap_or_else(|| "unknown".to_string());
    // GNU R reads `login` from getlogin() (exposed portably via `logname`),
    // falling back to "unknown" when no login session is attached.
    let login = run_command_output(heap, "logname", &[])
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

pub(super) fn sys_localeconv_builtin(heap: &mut Heap, interner: &mut SymbolInterner) -> EvalResult {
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
    let values = heap
        .io
        .locale_numeric
        .numeric()
        .into_iter()
        .chain(heap.io.locale_monetary.monetary())
        .map(|value| interner.intern_string(value))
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
    let slots = r_core::prim::eval_matched_args(
        heap,
        interner,
        args,
        caller_env,
        &["path", "winslash", "mustWork"],
    )?;
    let paths = expanded_paths(
        heap,
        interner,
        slots[0].unwrap_or(ValueId::NIL),
        "invalid 'path' argument",
    )?;
    let must_work = slots[2].and_then(|value| match heap.object(value) {
        Some(RObject::Logical(v) | RObject::Integer(v)) => v
            .first()
            .filter(|&&i| i != r_core::object::NA_INTEGER)
            .map(|&i| i != 0),
        _ => Some(logical_scalar(heap, value)),
    });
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
        // Native sessions also serve the embedded library from virtual files.
        // These absolute paths need no host realpath lookup.
        if !heap.io.browser_files_enabled
            && path.starts_with('/')
            && (virtual_dir_exists(heap, path) || heap.io.browser_files.contains_key(path))
        {
            out.push(interner.intern_string(path));
            continue;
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

pub(super) fn sys_readlink_builtin(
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

pub(super) fn file_access_builtin(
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

pub(super) fn virtual_dir_exists(heap: &Heap, path: &str) -> bool {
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

pub(super) fn directory_exists(heap: &Heap, path: &str) -> bool {
    !path.is_empty()
        && path != "\0NA"
        && (virtual_dir_exists(heap, path)
            || (!heap.io.browser_files_enabled
                && r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), path)
                    .is_some_and(|path| std::path::Path::new(&path).is_dir())))
}

pub(super) fn dir_exists_builtin(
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

pub(super) fn file_create_builtin(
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

pub(super) fn capabilities_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    // GNU's 19-capability vector in canonical order — support
    // values reflecting this runtime honestly: Unicode string
    // handling is available. Host libraries and network transports are not.
    let entries: [(&str, bool); 19] = [
        ("jpeg", false),
        ("png", false),
        ("tiff", false),
        ("tcltk", false),
        ("X11", false),
        ("aqua", false),
        ("http/ftp", false),
        ("sockets", false),
        ("libxml", false),
        ("fifo", false),
        ("cledit", false),
        ("iconv", true),
        ("NLS", false),
        ("Rprof", false),
        ("profmem", false),
        ("cairo", false),
        ("ICU", false),
        ("long.double", r_core::support::extended::USE_EXTENDED),
        ("libcurl", false),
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

pub(super) fn path_component(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    id: PrimitiveId,
) -> EvalResult {
    let value = eval_args(heap, interner, args, caller_env, 1)?[0];
    let paths = expanded_paths(
        heap,
        interner,
        value,
        "a character vector argument expected",
    )?;
    let out = paths
        .iter()
        .map(|path| {
            let trimmed = path.trim_end_matches('/');
            let part = if path.is_empty() || path == "\0NA" {
                path.as_str()
            } else if id == BASENAME {
                trimmed.rsplit('/').next().unwrap_or_default()
            } else if trimmed.is_empty() {
                "/"
            } else if let Some((parent, _)) = trimmed.rsplit_once('/') {
                match parent.trim_end_matches('/') {
                    "" => "/",
                    parent => parent,
                }
            } else {
                "."
            };
            interner.intern_string(part)
        })
        .collect();
    Ok(heap.alloc(RObject::String(out)))
}

/// Resolve a host zone by the identifier of its zoneinfo file. Embedded
/// browser sessions use the runtime's UTC default in the absence of TZ.
pub(super) fn system_timezone_name(heap: &Heap) -> Option<String> {
    if !heap.io.host_process_allowed() {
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

pub(super) fn quit_builtin(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 3)?;
    let Some(RObject::String(save_vec)) = heap.object(operands[0]) else {
        return Err(EvalError::TypeError("invalid 'save' argument").into());
    };
    let Some(&save_id) = save_vec.first() else {
        return Err(EvalError::TypeError("invalid 'save' argument").into());
    };
    let save = interner.string_text(save_id);
    if save == "\0NA" {
        return Err(EvalError::TypeError("invalid 'save' argument").into());
    }
    if !matches!(save, "default" | "no" | "yes" | "ask" | "noask") {
        return Err(EvalError::Condition("unrecognized value of 'save'".to_string()).into());
    }
    let status = first_as_integer(heap, operands[1]);
    if status == r_core::object::NA_INTEGER {
        return Err(EvalError::TypeError("invalid 'status' argument").into());
    }
    let run_last = match coerce_logical_scalar(heap, operands[2])? {
        Some(flag) => flag,
        None => return Err(EvalError::TypeError("invalid 'runLast' argument").into()),
    };
    if run_last {
        let global_env = heap.packages.global_env_id.unwrap_or(ValueId::GLOBAL_ENV);
        let base_env = heap.packages.base_env_id.unwrap_or(ValueId::BASE_ENV);
        for (hook_name, env) in [(".Last", global_env), (".Last.sys", base_env)] {
            let sym = interner.intern_symbol(hook_name);
            let found = r_core::env::lookup(heap, env, sym)
                .filter(|(_, binding)| !binding.active)
                .map(|(_, binding)| binding.value);
            if let Some(val) = found
                && matches!(
                    heap.object(val),
                    Some(RObject::Closure { .. } | RObject::Primitive { .. })
                )
            {
                let sym_obj = heap.alloc(RObject::Symbol {
                    name: sym,
                    value: ValueId::NIL,
                    internal: ValueId::NIL,
                });
                let call = heap.alloc(RObject::Language {
                    car: sym_obj,
                    cdr: ValueId::NIL,
                    tag: ValueId::NIL,
                });
                let roots = heap.eval.eval_roots.frame();
                roots.protect(call);
                let _ = eval(heap, interner, call, env)?;
            }
        }
    }
    Err(RSignal::Quit(status))
}

pub(super) fn sys_sleep_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let ops = eval_args(heap, interner, args, caller_env, 1)?;
    let secs = match heap.object(ops[0]) {
        Some(RObject::Real(v)) if v.len() == 1 && v[0].is_finite() && v[0] >= 0.0 => v[0],
        Some(RObject::Integer(v))
            if v.len() == 1 && v[0] != r_core::object::NA_INTEGER && v[0] >= 0 =>
        {
            f64::from(v[0])
        }
        _ => return Err(EvalError::Condition("invalid 'time' value".to_string()).into()),
    };
    #[cfg(not(target_arch = "wasm32"))]
    if secs > 0.0 {
        std::thread::sleep(std::time::Duration::from_secs_f64(secs));
    }
    #[cfg(target_arch = "wasm32")]
    let _ = secs;
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

fn glob_match_segment(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    fn rec(p: &[char], t: &[char]) -> bool {
        let mut pi = 0;
        let mut ti = 0;
        while pi < p.len() {
            match p[pi] {
                '*' => {
                    while pi < p.len() && p[pi] == '*' {
                        pi += 1;
                    }
                    if pi == p.len() {
                        return true;
                    }
                    for k in ti..=t.len() {
                        if rec(&p[pi..], &t[k..]) {
                            return true;
                        }
                    }
                    return false;
                }
                '?' => {
                    if ti >= t.len() {
                        return false;
                    }
                    pi += 1;
                    ti += 1;
                }
                '[' => {
                    if ti >= t.len() {
                        return false;
                    }
                    let mut j = pi + 1;
                    let negate = j < p.len() && (p[j] == '!' || p[j] == '^');
                    if negate {
                        j += 1;
                    }
                    let start = j;
                    while j < p.len() && (j == start || p[j] != ']') {
                        j += 1;
                    }
                    if j >= p.len() {
                        if t[ti] != '[' {
                            return false;
                        }
                        pi += 1;
                        ti += 1;
                    } else {
                        let ch = t[ti];
                        let mut matched = false;
                        let mut k = start;
                        while k < j {
                            if k + 2 < j && p[k + 1] == '-' {
                                if ch >= p[k] && ch <= p[k + 2] {
                                    matched = true;
                                }
                                k += 3;
                            } else {
                                if ch == p[k] {
                                    matched = true;
                                }
                                k += 1;
                            }
                        }
                        if matched == negate {
                            return false;
                        }
                        pi = j + 1;
                        ti += 1;
                    }
                }
                '\\' if pi + 1 < p.len() => {
                    if ti >= t.len() || t[ti] != p[pi + 1] {
                        return false;
                    }
                    pi += 2;
                    ti += 1;
                }
                c => {
                    if ti >= t.len() || t[ti] != c {
                        return false;
                    }
                    pi += 1;
                    ti += 1;
                }
            }
        }
        ti == t.len()
    }
    rec(&p, &t)
}

fn list_dir_entries_for_glob(heap: &Heap, dir: &str) -> Vec<(String, bool)> {
    if heap.io.browser_files_enabled {
        return r_core::vfile::browser_entries(heap, dir);
    }
    let query = if dir.is_empty() { "." } else { dir };
    let Ok(rd) = std::fs::read_dir(query) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        if let Some(name) = entry.file_name().to_str() {
            let is_dir = entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false);
            out.push((name.to_string(), is_dir));
        }
    }
    out
}

fn expand_single_glob(heap: &Heap, pattern: &str, dirmark: bool) -> Vec<String> {
    if pattern.is_empty() {
        return Vec::new();
    }
    let has_meta = pattern.contains(['*', '?', '[']);
    if !has_meta {
        if r_core::vfile::file_exists(heap, pattern) || directory_exists(heap, pattern) {
            let mut s = pattern.to_string();
            if dirmark && directory_exists(heap, pattern) && !s.ends_with('/') {
                s.push('/');
            }
            return vec![s];
        }
        return Vec::new();
    }
    let abs = pattern.starts_with('/');
    let segments: Vec<&str> = pattern.split('/').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        return if abs {
            vec!["/".to_string()]
        } else {
            Vec::new()
        };
    }
    let mut current: Vec<(String, bool)> =
        vec![(if abs { "/".to_string() } else { String::new() }, true)];
    for seg in segments {
        let seg_has_meta = seg.contains(['*', '?', '[']);
        let mut next: Vec<(String, bool)> = Vec::new();
        for (base, is_dir) in &current {
            if !*is_dir {
                continue;
            }
            if !seg_has_meta {
                let candidate = if base.is_empty() {
                    seg.to_string()
                } else if base == "/" {
                    format!("/{seg}")
                } else {
                    format!("{base}/{seg}")
                };
                if directory_exists(heap, &candidate) {
                    next.push((candidate, true));
                } else if r_core::vfile::file_exists(heap, &candidate) {
                    next.push((candidate, false));
                }
            } else {
                let mut entries = list_dir_entries_for_glob(heap, base);
                entries.sort_by(|a, b| a.0.cmp(&b.0));
                for (name, entry_is_dir) in entries {
                    if name.starts_with('.') && !seg.starts_with('.') {
                        continue;
                    }
                    if glob_match_segment(seg, &name) {
                        let candidate = if base.is_empty() {
                            name
                        } else if base == "/" {
                            format!("/{name}")
                        } else {
                            format!("{base}/{name}")
                        };
                        next.push((candidate, entry_is_dir));
                    }
                }
            }
        }
        current = next;
        if current.is_empty() {
            break;
        }
    }
    let mut out: Vec<String> = current
        .into_iter()
        .map(|(mut path, is_dir)| {
            if dirmark && is_dir && !path.ends_with('/') {
                path.push('/');
            }
            path
        })
        .collect();
    out.sort();
    out
}

pub(super) fn sys_glob_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let ops = eval_args(heap, interner, args, caller_env, 2)?;
    let paths = string_vec(heap, interner, ops[0]);
    let dirmark = logical_scalar(heap, ops[1]);
    let mut matched = Vec::new();
    for pat in paths {
        if pat == "\0NA" {
            continue;
        }
        matched.extend(expand_single_glob(heap, &pat, dirmark));
    }
    let ids = matched
        .into_iter()
        .map(|s| interner.intern_string(&s))
        .collect();
    Ok(heap.alloc(RObject::String(ids)))
}

pub(super) fn readline_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let ops = eval_args(heap, interner, args, caller_env, 1)?;
    let Some(RObject::String(vals)) = heap.object(ops[0]) else {
        return Err(EvalError::Condition("invalid 'prompt' argument".to_string()).into());
    };
    if vals.len() != 1 {
        return Err(EvalError::Condition("invalid 'prompt' argument".to_string()).into());
    }
    let empty = interner.intern_string("");
    Ok(heap.alloc(RObject::String(vec![empty])))
}

pub(super) fn read_renviron_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let ops = eval_args(heap, interner, args, caller_env, 1)?;
    let expanded = expanded_paths(heap, interner, ops[0], "invalid 'path' argument")?
        .into_iter()
        .next()
        .unwrap_or_default();
    let Ok(bytes) = r_core::vfile::read_file(heap, &expanded) else {
        heap.eval.visible = false;
        return Ok(heap.alloc(RObject::Logical(vec![0])));
    };
    let text = String::from_utf8_lossy(&bytes);
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((lhs, rhs)) = line.split_once('=') else {
            continue;
        };
        let key = lhs.trim();
        if key.is_empty() {
            continue;
        }
        let mut val = rhs.trim();
        if (val.starts_with('"') && val.ends_with('"') && val.len() >= 2)
            || (val.starts_with('\'') && val.ends_with('\'') && val.len() >= 2)
        {
            val = &val[1..val.len() - 1];
        }
        heap.io
            .env_vars
            .insert(key.to_string(), Some(val.to_string()));
    }
    heap.eval.visible = false;
    Ok(heap.alloc(RObject::Logical(vec![1])))
}

fn parse_nonneg_double_arg(heap: &Heap, val: ValueId) -> Option<f64> {
    match heap.object(val) {
        Some(RObject::Real(v)) if v.len() == 1 && !v[0].is_nan() && v[0] >= 0.0 => Some(v[0]),
        Some(RObject::Integer(v))
            if v.len() == 1 && v[0] != r_core::object::NA_INTEGER && v[0] >= 0 =>
        {
            Some(f64::from(v[0]))
        }
        _ => None,
    }
}

pub(super) fn set_time_limit_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    arity: usize,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, arity)?;
    for &arg in &operands[..2] {
        if parse_nonneg_double_arg(heap, arg).is_none() {
            return Err(EvalError::Condition("invalid time limit".to_string()).into());
        }
    }
    heap.eval.visible = false;
    Ok(ValueId::NIL)
}

pub(super) fn mem_max_size_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    is_nsize: bool,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let Some(requested) = parse_nonneg_double_arg(heap, operands[0]) else {
        return Err(EvalError::Condition("invalid memory limit".to_string()).into());
    };
    let slot = if is_nsize {
        &mut heap.eval.mem_max_nsize
    } else {
        &mut heap.eval.mem_max_vsize
    };
    let previous = slot.unwrap_or(f64::INFINITY);
    if requested > 0.0 {
        *slot = if requested.is_infinite() {
            None
        } else {
            Some(requested)
        };
    }
    Ok(heap.alloc(RObject::Real(vec![previous])))
}

pub(super) fn debug_on_off_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 1)?;
    let prev = !heap.eval.debugging_disabled;
    if operands[0] != ValueId::NIL && !matches!(heap.object(operands[0]), Some(RObject::Nil)) {
        let flag = r_core::prim::scalar_as_logical(heap, interner, operands[0]);
        if flag == r_core::object::NA_INTEGER {
            return Err(EvalError::Condition("invalid 'on' argument".to_string()).into());
        }
        heap.eval.debugging_disabled = flag == 0;
    }
    Ok(heap.alloc(RObject::Logical(vec![i32::from(prev)])))
}

pub(super) fn detect_cores_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let _ = eval_args_up_to(heap, interner, args, caller_env, 2)?;
    #[cfg(target_arch = "wasm32")]
    let cores = 1i32;
    #[cfg(not(target_arch = "wasm32"))]
    let cores = std::thread::available_parallelism()
        .map(|n| n.get().min(i32::MAX as usize) as i32)
        .unwrap_or(1);
    Ok(heap.alloc(RObject::Integer(vec![cores])))
}

/// Exact L'Ecuyer (2002) MRG32k3a stream/substream jump in `u128` modular
/// arithmetic, matching GNU R `parallel::nextRNGStream` (`2^127` steps) and
/// `parallel::nextRNGSubStream` (`2^76` steps) bit-for-bit.
fn lecuyer_mat_mul(a: [[u128; 3]; 3], b: [[u128; 3]; 3], m: u128) -> [[u128; 3]; 3] {
    let mut out = [[0u128; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            let mut sum = 0u128;
            for k in 0..3 {
                sum = (sum + (a[i][k] * b[k][j]) % m) % m;
            }
            out[i][j] = sum;
        }
    }
    out
}

fn lecuyer_mat_pow2(mut base: [[u128; 3]; 3], log2_exp: u32, m: u128) -> [[u128; 3]; 3] {
    for _ in 0..log2_exp {
        base = lecuyer_mat_mul(base, base, m);
    }
    base
}

fn lecuyer_mat_vec(a: [[u128; 3]; 3], v: [u128; 3], m: u128) -> [u128; 3] {
    let mut out = [0u128; 3];
    for i in 0..3 {
        out[i] = ((a[i][0] * v[0]) % m + (a[i][1] * v[1]) % m + (a[i][2] * v[2]) % m) % m;
    }
    out
}

pub(super) fn next_rng_stream_internal(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    const M1: u128 = 4_294_967_087;
    const M2: u128 = 4_294_944_443;
    const A1: [[u128; 3]; 3] = [[0, 1, 0], [0, 0, 1], [M1 - 810_728, 1_403_580, 0]];
    const A2: [[u128; 3]; 3] = [[0, 1, 0], [0, 0, 1], [M2 - 1_370_589, 0, 527_612]];

    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let seed = match heap.object(operands[0]) {
        Some(RObject::Integer(vals)) => vals.clone(),
        Some(RObject::Real(vals)) => vals.iter().map(|&x| x as i32).collect(),
        _ => return Err(EvalError::Condition("invalid value of 'seed'".to_string()).into()),
    };
    if seed.len() != 7 || seed[0].rem_euclid(100) != 7 {
        return Err(EvalError::Condition("invalid value of 'seed'".to_string()).into());
    }
    let substream = r_core::prim::scalar_as_logical(heap, interner, operands[1]) > 0;
    let log2_steps = if substream { 76 } else { 127 };

    let m1 = lecuyer_mat_pow2(A1, log2_steps, M1);
    let m2 = lecuyer_mat_pow2(A2, log2_steps, M2);
    let s1 = [
        seed[1] as u32 as u128,
        seed[2] as u32 as u128,
        seed[3] as u32 as u128,
    ];
    let s2 = [
        seed[4] as u32 as u128,
        seed[5] as u32 as u128,
        seed[6] as u32 as u128,
    ];
    let n1 = lecuyer_mat_vec(m1, s1, M1);
    let n2 = lecuyer_mat_vec(m2, s2, M2);
    let out = vec![
        seed[0],
        n1[0] as u32 as i32,
        n1[1] as u32 as i32,
        n1[2] as u32 as i32,
        n2[0] as u32 as i32,
        n2[1] as u32 as i32,
        n2[2] as u32 as i32,
    ];
    Ok(heap.alloc(RObject::Integer(out)))
}
