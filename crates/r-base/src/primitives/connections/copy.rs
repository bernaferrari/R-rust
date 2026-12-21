use super::*;

#[derive(Clone, Copy)]
struct CopyOptions {
    overwrite: bool,
    recursive: bool,
    mode: bool,
    date: bool,
}

fn paths(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    slots: &[Option<ValueId>],
    env: ValueId,
    index: usize,
) -> Result<Vec<String>, RSignal> {
    let name = ["from", "to"][index];
    let Some(expr) = slots[index].filter(|&v| v != ValueId::MISSING) else {
        return Err(EvalError::Condition(format!(
            "argument \"{name}\" is missing, with no default"
        ))
        .into());
    };
    let value = evaluation::force_arg(heap, interner, expr, env)?;
    let value = r_core::prim::materialize_operand(heap, value)?;
    let copying = slots.len() == 6;
    if value == ValueId::NIL && copying {
        return Ok(Vec::new());
    }
    let error = match (copying, index) {
        (true, 0) => "invalid 'file' argument",
        (true, _) => "invalid filename argument",
        (false, 0) => "invalid 'from' argument",
        (false, _) => "invalid 'to' argument",
    };
    Ok(system::expanded_paths(heap, interner, value, error)?)
}

fn flag(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    env: ValueId,
    slot: Option<ValueId>,
    default: bool,
    invalid: &'static str,
) -> Result<bool, RSignal> {
    let Some(expr) = slot.filter(|&x| x != ValueId::MISSING) else {
        return Ok(default);
    };
    let value = evaluation::force_arg(heap, interner, expr, env)?;
    coerce_logical_scalar(heap, value)?.ok_or_else(|| EvalError::TypeError(invalid).into())
}

pub fn file_copy_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = r_core::prim::match_raw_args_with_warnings(
        heap,
        interner,
        args,
        caller_env,
        &[
            "from",
            "to",
            "overwrite",
            "recursive",
            "copy.mode",
            "copy.date",
        ],
    )?;
    let from = paths(heap, interner, &slots, caller_env, 0)?;
    if from.is_empty() {
        return Ok(heap.alloc(RObject::Logical(Vec::new())));
    }
    let to = paths(heap, interner, &slots, caller_env, 1)?;
    if to.is_empty() {
        return Err(EvalError::TypeError("no files to copy to").into());
    }
    let directory = to.len() == 1 && system::directory_exists(heap, &to[0]);
    if !directory && from.len() > to.len() {
        return Err(EvalError::TypeError("more 'from' files than 'to' files").into());
    }
    let missing = "missing value where TRUE/FALSE needed";
    let recursive = flag(heap, interner, caller_env, slots[3], false, missing)?;
    if directory && recursive && from.contains(&to[0]) {
        return Err(EvalError::TypeError("attempt to copy a directory to itself").into());
    }
    let overwrite = flag(
        heap,
        interner,
        caller_env,
        slots[2],
        recursive,
        if directory {
            "invalid 'overwrite' argument"
        } else {
            missing
        },
    )?;
    let active = if directory {
        vec![true; from.len()]
    } else {
        plan_files(heap, interner, caller_env, &from, &to, recursive, overwrite)?
    };
    if !active.contains(&true) {
        return Ok(heap.alloc(RObject::Logical(vec![0; active.len()])));
    }
    let mode = flag(
        heap,
        interner,
        caller_env,
        slots[4],
        true,
        if directory {
            "invalid 'copy.mode' argument"
        } else {
            missing
        },
    )?;
    let date = flag(
        heap,
        interner,
        caller_env,
        slots[5],
        false,
        if directory {
            "invalid 'copy.date' argument"
        } else {
            missing
        },
    )?;
    let options = CopyOptions {
        overwrite,
        recursive: directory && recursive,
        mode,
        date,
    };
    let mut results = Vec::with_capacity(active.len());
    for ((src, dst), ok) in from.iter().cycle().zip(to.iter().cycle()).zip(active) {
        heap.check_numerical_limits()?;
        let allowed = ok && (directory || !system::directory_exists(heap, dst));
        results.push(i32::from(allowed && copy_one(heap, src, dst, options)));
    }
    Ok(heap.alloc(RObject::Logical(results)))
}

fn plan_files(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    caller_env: ValueId,
    from: &[String],
    to: &[String],
    recursive: bool,
    overwrite: bool,
) -> Result<Vec<bool>, RSignal> {
    if recursive {
        signal_warning(
            heap,
            interner,
            "'recursive' will be ignored as 'to' is not a single existing directory",
            caller_env,
        )?;
    }
    // Validate the whole plan before publishing the first file. In particular
    // an overwrite must never turn a later input into an earlier output.
    let mut active = Vec::with_capacity(to.len());
    let mut destinations = std::collections::HashSet::new();
    let mut omitted = false;
    let mut conflict = false;
    for (src, dst) in from.iter().cycle().zip(to) {
        let exists = r_core::vfile::file_exists(heap, dst);
        let mut ok = valid(src)
            && valid(dst)
            && r_core::vfile::file_exists(heap, src)
            && (overwrite || !exists);
        if ok && system::directory_exists(heap, src) {
            if exists && !system::directory_exists(heap, dst) {
                conflict = true;
            } else {
                omitted = true;
            }
            ok = false;
        }
        if ok {
            destinations.insert(dst);
        }
        active.push(ok);
    }
    if conflict {
        signal_warning(
            heap,
            interner,
            "cannot overwrite a non-directory with a directory",
            caller_env,
        )?;
    }
    if omitted {
        signal_warning(
            heap,
            interner,
            "directories are omitted unless 'recursive = TRUE'",
            caller_env,
        )?;
    }
    if from
        .iter()
        .cycle()
        .zip(&active)
        .any(|(src, &ok)| ok && destinations.contains(src))
    {
        return Err(EvalError::TypeError("file can not be copied both 'from' and 'to'").into());
    }
    Ok(active)
}

fn valid(path: &str) -> bool {
    !path.is_empty() && path != "\0NA"
}

fn copy_one(heap: &mut Heap, from: &str, to: &str, options: CopyOptions) -> bool {
    if !valid(from) || !valid(to) {
        return false;
    }
    if heap.io.browser_files_enabled {
        return r_core::vfile::browser_copy_with_metadata(
            heap,
            from,
            to,
            options.recursive,
            options.overwrite,
            options.mode,
            options.date,
        )
        .unwrap_or(false);
    }
    let policy = heap.io.path_policy.as_ref();
    let Some(target) = r_core::path_policy::resolve_host_write_path(policy, to) else {
        return false;
    };
    let mut target = std::path::PathBuf::from(target);
    if target.is_dir() {
        let Some(base) = std::path::Path::new(from).file_name() else {
            return false;
        };
        target.push(base);
    }
    if target.is_symlink() || (!options.overwrite && target.is_file()) {
        return false;
    }
    if let Some(bytes) = heap.io.browser_files.get(from) {
        return publish_bytes(bytes, &target, options.overwrite).is_ok();
    }
    let Some(source) = r_core::path_policy::resolve_host_path(policy, from) else {
        return false;
    };
    let source = std::path::Path::new(&source);
    if source.is_dir() {
        return options.recursive && copy_tree(heap, source, &target, options);
    }
    copy_host_file_atomically(source, &target, options).is_ok()
}

fn copy_tree(
    heap: &Heap,
    source: &std::path::Path,
    target: &std::path::Path,
    options: CopyOptions,
) -> bool {
    let (Ok(root), Some(parent)) = (
        source.canonicalize(),
        target.parent().and_then(|p| p.canonicalize().ok()),
    ) else {
        return false;
    };
    if parent.starts_with(&root) || target.canonicalize().is_ok_and(|p| p.starts_with(&root)) {
        return false;
    }
    let mut all_ok = true;
    let mut stack = vec![(source.to_owned(), target.to_owned(), false)];
    while let Some((src, dst, done)) = stack.pop() {
        if heap.check_numerical_limits().is_err() {
            return false;
        }
        if src.is_symlink() || dst.is_symlink() {
            all_ok = false;
            continue;
        }
        if done {
            if apply_directory_metadata(&src, &dst, options).is_err() {
                all_ok = false;
            }
            continue;
        }
        if !dst.is_dir() && std::fs::create_dir(&dst).is_err() {
            all_ok = false;
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&src) else {
            all_ok = false;
            continue;
        };
        stack.push((src, dst.clone(), true));
        for entry in entries {
            let Ok(entry) = entry else {
                all_ok = false;
                continue;
            };
            let child = entry.path();
            let out = dst.join(entry.file_name());
            if child.is_symlink() || out.is_symlink() {
                all_ok = false;
            } else if child.is_dir() {
                stack.push((child, out, false));
            } else if copy_host_file_atomically(&child, &out, options).is_err() {
                all_ok = false;
            }
        }
    }
    all_ok
}

pub fn file_rename_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let slots = r_core::prim::match_raw_args_with_warnings(
        heap,
        interner,
        args,
        caller_env,
        &["from", "to"],
    )?;
    let from = paths(heap, interner, &slots, caller_env, 0)?;
    let to = paths(heap, interner, &slots, caller_env, 1)?;
    if from.len() != to.len() {
        return Err(EvalError::TypeError("'from' and 'to' are of different lengths").into());
    }
    let mut results = Vec::with_capacity(from.len());
    for (src, dst) in from.iter().zip(&to) {
        heap.check_numerical_limits()?;
        let ok = valid(src) && valid(dst) && rename_one(heap, src, dst);
        results.push(i32::from(ok));
    }
    Ok(heap.alloc(RObject::Logical(results)))
}

fn rename_one(heap: &mut Heap, from: &str, to: &str) -> bool {
    if heap.io.browser_files_enabled {
        return r_core::vfile::browser_rename_file(heap, from, to).is_ok();
    }
    if heap.io.browser_files.contains_key(from) || heap.io.browser_files.contains_key(to) {
        return from == to && heap.io.browser_files.contains_key(from);
    }
    let policy = heap.io.path_policy.as_ref();
    match (
        r_core::path_policy::resolve_host_write_path(policy, from),
        r_core::path_policy::resolve_host_write_path(policy, to),
    ) {
        (Some(source), Some(target)) => std::fs::rename(source, target).is_ok(),
        _ => false,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn host_copy_create_staged(
    parent: &std::path::Path,
    open: &std::fs::OpenOptions,
) -> std::io::Result<(std::fs::File, std::path::PathBuf)> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    for _ in 0..100 {
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!(".rport-copy-{}-{serial}", std::process::id()));
        match open.open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "cannot create temporary copy file",
    ))
}

/// Publish a complete staged file without replacing a concurrently created
/// destination. Hard links are the portable exclusive publication, but some
/// otherwise-valid volumes reject them; use the platform's exclusive rename
/// operation as the fallback where one exists.
#[cfg(not(target_arch = "wasm32"))]
fn publish_staged_exclusive_with(
    staged: &std::path::Path,
    destination: &std::path::Path,
    hard_link: impl FnOnce(&std::path::Path, &std::path::Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    match hard_link(staged, destination) {
        Ok(()) => {
            std::fs::remove_file(staged)?;
            Ok(())
        }
        Err(link_error) => exclusive_rename(staged, destination).map_err(|rename_error| {
            if rename_error.kind() == std::io::ErrorKind::Unsupported {
                link_error
            } else {
                rename_error
            }
        }),
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "redox"))]
fn exclusive_rename(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    rustix::fs::renameat_with(
        rustix::fs::CWD,
        from,
        rustix::fs::CWD,
        to,
        rustix::fs::RenameFlags::NOREPLACE,
    )
    .map_err(|error| std::io::Error::from_raw_os_error(error.raw_os_error()))
}

#[cfg(all(
    not(target_arch = "wasm32"),
    not(any(target_os = "macos", target_os = "linux", target_os = "redox"))
))]
fn exclusive_rename(_from: &std::path::Path, _to: &std::path::Path) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "exclusive rename is unavailable on this platform",
    ))
}

/// Publish one complete file. For exclusive copies the publication operation
/// itself must reject a target created while the bytes were being written.
#[cfg(not(target_arch = "wasm32"))]
fn staged_copy(
    to: &std::path::Path,
    overwrite: bool,
    permissions: Option<std::fs::Permissions>,
    write: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> std::io::Result<()> {
    use std::io::Write;
    let existing = match std::fs::symlink_metadata(to) {
        Ok(meta) if !overwrite || !meta.is_file() => {
            return Err(std::io::ErrorKind::AlreadyExists.into());
        }
        Ok(meta) => Some(meta.permissions()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let parent = to
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    // Apply the process umask at creation. Never copy set-id bits.
    #[cfg(unix)]
    if let Some(mode) = permissions.as_ref().or(existing.as_ref()) {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        open.mode(mode.mode() & 0o777);
    }
    let (mut output, staged) = host_copy_create_staged(parent, &open)?;
    let mut cleanup = CopyCleanup(Some(staged.clone()));
    write(&mut output)?;
    output.flush()?;
    #[cfg(not(unix))]
    if let Some(mode) = permissions.or(existing) {
        output.set_permissions(mode)?;
    }
    output.sync_all()?;
    drop(output);
    if overwrite {
        std::fs::rename(&staged, to)?;
    } else {
        publish_staged_exclusive_with(&staged, to, |from, to| std::fs::hard_link(from, to))?;
    }
    cleanup.0 = None;
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
struct CopyCleanup(Option<std::path::PathBuf>);

#[cfg(not(target_arch = "wasm32"))]
impl Drop for CopyCleanup {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn publish_bytes(bytes: &[u8], to: &std::path::Path, overwrite: bool) -> std::io::Result<()> {
    use std::io::Write;
    staged_copy(to, overwrite, None, |out| out.write_all(bytes))
}

#[cfg(not(target_arch = "wasm32"))]
fn copy_host_file_atomically(
    from: &std::path::Path,
    to: &std::path::Path,
    options: CopyOptions,
) -> std::io::Result<()> {
    if !std::fs::metadata(from)?.is_file() {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let mut input = std::fs::File::open(from)?;
    let meta = input.metadata()?;
    if !meta.is_file() {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    staged_copy(
        to,
        options.overwrite,
        options.mode.then(|| meta.permissions()),
        |output| {
            if std::io::copy(&mut input, output)? < meta.len() {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
            if options.date {
                output.set_modified(meta.modified()?)?;
            }
            Ok(())
        },
    )
}

fn apply_directory_metadata(
    src: &std::path::Path,
    dst: &std::path::Path,
    options: CopyOptions,
) -> std::io::Result<()> {
    if !options.mode && !options.date {
        return Ok(());
    }
    let meta = std::fs::metadata(src)?;
    if options.date {
        std::fs::File::open(dst)?.set_modified(meta.modified()?)?;
    }
    if options.mode {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let allowed = std::fs::metadata(dst)?.permissions().mode();
            std::fs::set_permissions(
                dst,
                std::fs::Permissions::from_mode(allowed & meta.permissions().mode() & 0o777),
            )?;
        }
        #[cfg(not(unix))]
        std::fs::set_permissions(dst, meta.permissions())?;
    }
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn publish_bytes(_: &[u8], _: &std::path::Path, _: bool) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(target_arch = "wasm32")]
fn copy_host_file_atomically(
    _: &std::path::Path,
    _: &std::path::Path,
    _: CopyOptions,
) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod atomic_copy_tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn sandbox() -> std::path::PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "rport-atomic-copy-test-{}-{serial}",
            std::process::id()
        ));
        assert!(std::fs::create_dir(&path).is_ok(), "create sandbox dir");
        path
    }

    #[test]
    fn exclusive_publication_falls_back_when_hard_links_are_rejected() {
        let root = sandbox();
        let staged = root.join("staged");
        let destination = root.join("destination");
        std::fs::write(&staged, b"new").unwrap();
        publish_staged_exclusive_with(&staged, &destination, |_, _| {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "injected hard-link rejection",
            ))
        })
        .unwrap();
        assert_eq!(std::fs::read(&destination).unwrap(), b"new");
        assert!(!staged.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn exclusive_publication_preserves_a_concurrent_destination() {
        let root = sandbox();
        let staged = root.join("staged");
        let destination = root.join("destination");
        std::fs::write(&staged, b"new").unwrap();
        std::fs::write(&destination, b"old").unwrap();
        let error = publish_staged_exclusive_with(&staged, &destination, |_, _| {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "injected hard-link rejection",
            ))
        })
        .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&destination).unwrap(), b"old");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn atomic_copy_replaces_bytes_and_cleans_staging() {
        let root = sandbox();
        let source = root.join("source");
        let destination = root.join("destination");
        std::fs::write(&source, b"new").unwrap();
        std::fs::write(&destination, b"old").unwrap();
        copy_host_file_atomically(
            &source,
            &destination,
            CopyOptions {
                overwrite: true,
                recursive: false,
                mode: true,
                date: false,
            },
        )
        .unwrap();
        assert_eq!(std::fs::read(&destination).unwrap(), b"new");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(&root);
    }
}
