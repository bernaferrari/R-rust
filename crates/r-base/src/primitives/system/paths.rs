//! Path expansion, normalization, basename/dirname, tempfiles, and globbing.

use super::super::*;
use super::fs_ops::{directory_exists, virtual_dir_exists};
use super::process::process_id;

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

pub(in crate::primitives) fn temporary_directory(heap: &Heap) -> std::io::Result<String> {
    heap.io.temporary_directory()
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

pub(in crate::primitives) fn expanded_paths(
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

pub(in crate::primitives) fn normalize_path_builtin(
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

pub(in crate::primitives) fn path_component(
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

pub(in crate::primitives) fn sys_glob_internal(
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
