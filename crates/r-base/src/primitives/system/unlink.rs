use super::{EvalError, Heap, RObject, SymbolInterner, ValueId, first_real, temporary_directory};
use r_core::{
    path_policy::{gate_host_path, gate_host_write_path},
    vfile,
};
use std::{
    fs, io,
    path::{Component, Path, PathBuf},
};

// GNU do_unlink uses asLogical, which consults only the first element
// of an atomic vector. Invalid, missing and length-zero flags are errors.
pub(super) fn flag(
    heap: &Heap,
    interner: &SymbolInterner,
    value: Option<ValueId>,
    name: &str,
    default: bool,
) -> Result<bool, EvalError> {
    let Some(value) = value else {
        return Ok(default);
    };
    let flag = match heap.object(value) {
        Some(RObject::String(v)) => v.first().and_then(|s| match interner.string_text(*s) {
            "T" | "TRUE" | "True" | "true" => Some(true),
            "F" | "FALSE" | "False" | "false" => Some(false),
            _ => None,
        }),
        Some(RObject::Complex(v)) => v
            .first()
            .filter(|z| !z.r.is_nan() && !z.i.is_nan())
            .map(|z| z.r != 0. || z.i != 0.),
        Some(RObject::Raw(v)) => v.first().map(|&b| b != 0),
        Some(RObject::Real(v)) => v.first().filter(|x| !x.is_nan()).map(|&x| x != 0.),
        Some(RObject::Logical(v) | RObject::Integer(v)) => v
            .first()
            .filter(|&&n| n != r_core::object::NA_INTEGER)
            .map(|&n| n != 0),
        Some(RObject::Altrep(_)) => first_real(heap, value)
            .ok()
            .filter(|x| !x.is_nan() && *x != r_core::object::NA_INTEGER as f64)
            .map(|x| x != 0.),
        _ => None,
    };
    flag.ok_or_else(|| EvalError::Condition(format!("invalid '{name}' argument")))
}

fn denied<T>() -> io::Result<T> {
    Err(io::ErrorKind::PermissionDenied.into())
}

fn path_str(path: &Path) -> io::Result<&str> {
    path.to_str().ok_or(io::ErrorKind::InvalidInput.into())
}

// Compile one component only. Encode literals (including class members) as
// codepoints so a filename can never introduce a regular expression operator.
fn component(pattern: &str) -> io::Result<fancy_regex::Regex> {
    use std::fmt::Write;
    let mut regex = String::from(r"(?s)\A");
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '*' => {
                regex.push_str(".*");
                while chars.next_if_eq(&'*').is_some() {}
            }
            '?' => regex.push('.'),
            '[' => {
                regex.push('[');
                if chars.next_if_eq(&'!').is_some() {
                    regex.push('^');
                }
                let mut first = true;
                loop {
                    let c = chars.next().ok_or(io::ErrorKind::InvalidInput)?;
                    if c == ']' && !first {
                        break;
                    }
                    if c == '-' && !first && chars.peek() != Some(&']') {
                        regex.push('-');
                    } else {
                        let _ = write!(regex, r"\x{{{:x}}}", c as u32);
                    }
                    first = false;
                }
                regex.push(']');
            }
            _ => {
                let _ = write!(regex, r"\x{{{:x}}}", c as u32);
            }
        }
    }
    regex.push_str(r"\z");
    fancy_regex::Regex::new(&regex).map_err(|_| io::ErrorKind::InvalidInput.into())
}

// A native policy already checks all components below its trusted roots.
// Outside a sandbox, allow unlinking a link itself, never walking through it.
fn check_parent(heap: &Heap, parent: &Path) -> io::Result<()> {
    let temp = temporary_directory(heap).ok();
    for dir in parent.ancestors() {
        if dir.as_os_str().is_empty() {
            break;
        }
        if fs::symlink_metadata(dir)?.is_symlink() {
            return denied();
        }
        if temp.as_deref().is_some_and(|root| dir == Path::new(root))
            || heap.io.path_policy.is_some()
        {
            break;
        }
    }
    Ok(())
}

fn expand_paths(heap: &Heap, path: &Path) -> io::Result<Vec<PathBuf>> {
    let mut parts = path.components().peekable();
    let mut base = PathBuf::new();
    while let Some(part) = parts.peek() {
        if part
            .as_os_str()
            .to_str()
            .is_some_and(|s| s.contains(['*', '?', '[']))
        {
            break;
        }
        base.push(part);
        parts.next();
    }
    let mut paths = vec![base];
    while let Some(part) = parts.next() {
        let Component::Normal(part) = part else {
            return denied();
        };
        let pattern = part.to_str().ok_or(io::ErrorKind::InvalidInput)?;
        let matcher = component(pattern)?;
        let mut matches = Vec::new();
        for parent in paths {
            let mut append = |name: &str, dir: bool| -> io::Result<()> {
                heap.check_numerical_limits()
                    .map_err(|_| io::ErrorKind::Interrupted)?;
                if Path::new(name).file_name() == Some(std::ffi::OsStr::new(name))
                    && (dir || parts.peek().is_none())
                    && (!name.starts_with('.') || pattern.starts_with('.'))
                    && matcher
                        .is_match(name)
                        .map_err(|_| io::ErrorKind::InvalidInput)?
                {
                    matches.push(parent.join(name));
                }
                Ok(())
            };
            let dir = if parent.as_os_str().is_empty() {
                "."
            } else {
                path_str(&parent)?
            };
            if heap.io.browser_files_enabled {
                vfile::browser_absolute(heap, dir)?;
                for (name, directory) in vfile::browser_entries(heap, dir) {
                    if !name.contains('/') {
                        append(&name, directory)?;
                    }
                }
            } else {
                let host = gate_host_path(heap.io.path_policy.as_ref(), dir)?;
                let host = Path::new(&host);
                if host.canonicalize()?.parent().is_none() {
                    return denied();
                }
                check_parent(heap, host)?;
                for entry in fs::read_dir(host)? {
                    let entry = entry?;
                    if let Some(name) = entry.file_name().to_str() {
                        append(name, entry.file_type()?.is_dir())?;
                    }
                }
            }
        }
        paths = matches;
    }
    Ok(paths)
}

fn remove_one(heap: &mut Heap, path: &str, recursive: bool, dir_only: bool) -> io::Result<()> {
    if heap.io.browser_files_enabled {
        if dir_only && !vfile::browser_dir_exists(heap, path) {
            return Ok(());
        }
        return vfile::browser_unlink(heap, path, recursive);
    }
    if heap.io.browser_files.contains_key(path) {
        return if dir_only {
            Ok(())
        } else {
            vfile::remove_file(heap, path)
        };
    }
    let policy = heap.io.path_policy.as_ref();
    let host = gate_host_write_path(policy, path)?;
    let target = Path::new(&host);
    let Some(parent) = target.parent() else {
        return denied();
    };
    if policy.is_some_and(|p| {
        Path::new(&p.virtual_root).starts_with(target)
            || Path::new(p.working_directory()).starts_with(target)
            || p.allowed_roots
                .iter()
                .any(|root| Path::new(root).starts_with(target))
    }) {
        return denied();
    }
    check_parent(heap, parent)?;
    let meta = fs::symlink_metadata(target)?;
    if !meta.is_dir() {
        if dir_only {
            return Ok(());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::FileTypeExt;
            if meta.file_type().is_symlink_dir() {
                return fs::remove_dir(target);
            }
        }
        return fs::remove_file(target);
    }
    if !recursive {
        return denied();
    }
    let absolute = target.canonicalize()?;
    // browser_files_enabled returned early above. Under a path_policy, guard
    // the session's virtual working directory instead of probing the host cwd.
    let cwd = if let Some(policy) = policy {
        let wd = Path::new(policy.working_directory());
        wd.canonicalize().unwrap_or_else(|_| wd.to_path_buf())
    } else {
        std::env::current_dir()?
    };
    if absolute.parent().is_none()
        || cwd.starts_with(&absolute)
        || Path::new(&temporary_directory(heap)?)
            .canonicalize()
            .is_ok_and(|temp| temp.starts_with(&absolute))
    {
        return denied();
    }
    // remove_dir_all does not follow links nested inside a directory.
    fs::remove_dir_all(target)
}

fn failed(result: io::Result<()>) -> bool {
    result.is_err_and(|e| e.kind() != io::ErrorKind::NotFound)
}

pub(super) fn remove(heap: &mut Heap, path: &str, recursive: bool, expand: bool) -> bool {
    if path.is_empty() {
        return false;
    }
    let trimmed = path.trim_end_matches(std::path::is_separator);
    if trimmed
        .rsplit(std::path::is_separator)
        .next()
        .is_some_and(|s| matches!(s, "" | "." | ".."))
    {
        return true;
    }
    let dir_only = trimmed.len() != path.len();
    if !expand || !trimmed.contains(['*', '?', '[']) {
        return failed(remove_one(heap, trimmed, recursive, dir_only));
    }
    // Do not silently expand an escaped wildcard into a broader deletion.
    #[cfg(not(windows))]
    if trimmed.contains('\\') {
        return true;
    }
    let paths = match expand_paths(heap, Path::new(trimmed)) {
        Ok(paths) => paths,
        Err(err) => return failed(Err(err)),
    };
    let mut failure = false;
    for candidate in paths {
        if heap.check_numerical_limits().is_err() {
            return true;
        }
        failure |=
            failed(path_str(&candidate).and_then(|s| remove_one(heap, s, recursive, dir_only)));
    }
    failure
}
