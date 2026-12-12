//! Virtual-file interception — the browser store semantics exactly as
//! the legacy facade specified them. When the store is enabled it IS
//! the filesystem: reads hit virtual bytes or fail NotFound without
//! host fallthrough, writes land in virtual memory rather than escaping
//! to the host. When disabled the store is write-through only for paths
//! it already holds, and everything else reaches the host through the
//! path-policy gate. One helper pair means file primitives never
//! choose between three concerns at every call site.

use crate::heap::Heap;
use std::io;

/// The virtual store has no host clock or OS access bits. Keep explicitly
/// assigned times and modes with their entries, using the original zero
/// timestamp for new writes. Mode is descriptive and never grants access.
#[derive(Clone, Copy, Debug, Default)]
pub struct BrowserMetadata {
    pub mode: Option<u32>,
    pub modified: Option<f64>,
    pub accessed: Option<f64>,
}

pub fn browser_metadata(heap: &Heap, path: &str) -> BrowserMetadata {
    if !heap.io.browser_files_enabled {
        return BrowserMetadata::default();
    }
    browser_key(heap, path)
        .ok()
        .and_then(|key| heap.io.browser_metadata.get(&key).copied())
        .unwrap_or_default()
}

pub fn browser_metadata_mut<'a>(heap: &'a mut Heap, path: &str) -> Option<&'a mut BrowserMetadata> {
    if !heap.io.browser_files_enabled {
        return None;
    }
    let key = browser_key(heap, path).ok()?;
    if !is_directory(heap, &key) && !heap.io.browser_files.contains_key(&key) {
        return None;
    }
    Some(heap.io.browser_metadata.entry(key).or_default())
}

fn note_write(heap: &mut Heap, key: &str) {
    if let Some(meta) = heap.io.browser_metadata.get_mut(key) {
        meta.modified = None;
    }
}

/// Read one path exactly as the facade's contract: virtual bytes when
/// the store holds them, NotFound when the store is enabled but misses,
/// the gated host filesystem otherwise.
pub fn read_file(heap: &Heap, path: &str) -> io::Result<Vec<u8>> {
    if let Some(bytes) = browser_bytes(heap, path) {
        return Ok(bytes.to_vec());
    }
    if heap.io.browser_files_enabled {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "browser file not found",
        ));
    }
    match crate::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), path) {
        Some(host) => std::fs::read(&host),
        None => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "path refused",
        )),
    }
}

/// Read UTF-8 text through the same session filesystem as binary data.
pub fn read_to_string(heap: &Heap, path: &str) -> io::Result<String> {
    String::from_utf8(read_file(heap, path)?)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

/// Read one bounded byte range at an offset exactly as GNU's lazy database
/// seek/read arrangement. Browser stores slice their resident bytes; host
/// files use one positioned read through the same path-policy gate rather
/// than loading the database wholesale.
pub fn read_file_at(heap: &Heap, path: &str, offset: usize, len: usize) -> io::Result<Vec<u8>> {
    if let Some(bytes) = browser_bytes(heap, path) {
        let end = offset.checked_add(len).ok_or(io::ErrorKind::InvalidInput)?;
        return bytes
            .get(offset..end)
            .map(<[u8]>::to_vec)
            .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "short browser file"));
    }
    if heap.io.browser_files_enabled {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "browser file not found",
        ));
    }
    use std::io::{Read, Seek, SeekFrom};
    let host = crate::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), path)
        .ok_or(io::ErrorKind::PermissionDenied)?;
    let mut file = std::fs::File::open(host)?;
    file.seek(SeekFrom::Start(
        u64::try_from(offset).map_err(io::Error::other)?,
    ))?;
    let mut out = vec![0; len];
    file.read_exact(&mut out)?;
    Ok(out)
}

/// Write one path exactly as the facade's contract: the virtual store
/// whenever it holds the path or is enabled wholesale, the gated host
/// filesystem otherwise.
pub fn write_file(heap: &mut Heap, path: &str, bytes: &[u8]) -> io::Result<()> {
    if heap.io.browser_files_enabled {
        let key = browser_key(heap, path)?;
        if !is_directory(heap, parent(&key)) {
            return Err(io::ErrorKind::NotFound.into());
        }
        admit_file(heap, &key, bytes.len())?;
        heap.io.runtime_resource_keys.remove(&key);
        note_write(heap, &key);
        heap.io.browser_files.insert(key, bytes.to_vec());
        return Ok(());
    }
    if let Some(file) = heap.io.browser_files.get_mut(path) {
        heap.io.runtime_resource_keys.remove(path);
        *file = bytes.to_vec();
        return Ok(());
    }
    match crate::path_policy::resolve_host_write_path(heap.io.path_policy.as_ref(), path) {
        Some(host) => std::fs::write(&host, bytes),
        None => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "path refused",
        )),
    }
}

/// Current length of the virtual or policy-resolved host file.
pub fn file_len(heap: &Heap, path: &str) -> io::Result<usize> {
    if let Some(bytes) = browser_bytes(heap, path) {
        return Ok(bytes.len());
    }
    if heap.io.browser_files_enabled {
        return Err(io::ErrorKind::NotFound.into());
    }
    let host = crate::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), path)
        .ok_or(io::ErrorKind::PermissionDenied)?;
    usize::try_from(std::fs::metadata(host)?.len()).map_err(io::Error::other)
}

/// Open the destination before reading the source, including when the source
/// is missing. Snapshot the original length so aliases cannot grow the input
/// indefinitely when a file is appended to itself.
pub fn append_file(heap: &mut Heap, target: &str, source: &str) -> io::Result<()> {
    use std::io::{Read, Write};
    if heap.io.browser_files_enabled || heap.io.browser_files.contains_key(target) {
        if browser_bytes(heap, target).is_none() {
            write_file(heap, target, &[])?;
        }
        let length = file_len(heap, source)?;
        let _charge = heap
            .reserve_workspace(length)
            .map_err(|_| io::Error::other("memory limit exceeded"))?;
        let snapshot = read_file_at(heap, source, 0, length)?;
        return write_file_at(heap, target, 0, true, &snapshot).map(|_| ());
    }
    let policy = heap.io.path_policy.as_ref();
    let dest = crate::path_policy::resolve_host_write_path(policy, target)
        .ok_or(io::ErrorKind::PermissionDenied)?;
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(dest)?;
    if let Some(bytes) = browser_bytes(heap, source) {
        return file.write_all(bytes);
    }
    let path = crate::path_policy::resolve_host_path(policy, source)
        .ok_or(io::ErrorKind::PermissionDenied)?;
    let input = std::fs::File::open(path)?;
    let meta = input.metadata()?;
    if !meta.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut reader = input.take(meta.len());
    let mut buffer = [0u8; 8192];
    while reader.limit() != 0 {
        heap.check_numerical_limits()
            .map_err(|_| io::Error::new(io::ErrorKind::Interrupted, "file append interrupted"))?;
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        file.write_all(&buffer[..count])?;
    }
    Ok(())
}

/// Overwrite at an offset, or append to the current end of the backing file.
/// Return the position immediately after the write, including any zero-filled gap.
pub fn write_file_at(
    heap: &mut Heap,
    path: &str,
    offset: usize,
    append: bool,
    bytes: &[u8],
) -> io::Result<usize> {
    if heap.io.browser_files_enabled || heap.io.browser_files.contains_key(path) {
        let key = if heap.io.browser_files_enabled {
            browser_key(heap, path)?
        } else {
            path.to_owned()
        };
        let length = file_len(heap, path)?;
        let offset = if append { length } else { offset };
        let end = offset
            .checked_add(bytes.len())
            .ok_or(io::ErrorKind::InvalidInput)?;
        if heap.io.browser_files_enabled
            && (end > length || heap.io.runtime_resource_keys.contains(&key))
        {
            admit_file(heap, &key, length.max(end))?;
        }
        if end > length {
            heap.check_allocation(end - length, 1)
                .map_err(|_| io::Error::other("memory limit exceeded"))?;
        }
        let buffer = heap
            .io
            .browser_files
            .get_mut(&key)
            .ok_or(io::ErrorKind::NotFound)?;
        if end > length {
            buffer.try_reserve(end - length).map_err(io::Error::other)?;
            buffer.resize(end, 0);
        }
        buffer[offset..end].copy_from_slice(bytes);
        heap.io.runtime_resource_keys.remove(&key);
        note_write(heap, &key);
        return Ok(end);
    }
    use std::io::{Seek, SeekFrom, Write};
    let host = crate::path_policy::resolve_host_write_path(heap.io.path_policy.as_ref(), path)
        .ok_or(io::ErrorKind::PermissionDenied)?;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .append(append)
        .open(host)?;
    if !append {
        file.seek(SeekFrom::Start(offset as u64))?;
    }
    file.write_all(bytes)?;
    usize::try_from(file.stream_position()?).map_err(io::Error::other)
}

/// Native sessions see installed virtual directories at absolute paths only.
/// Relative paths continue to resolve against the native working directory.
pub fn installed_directory(heap: &Heap, path: &str) -> bool {
    !heap.io.browser_files_enabled
        && path
            .trim_end_matches('/')
            .strip_prefix('/')
            .is_some_and(|key| heap.io.browser_directories.contains(key))
}

/// Existence exactly as the read contract — virtual hits exist, and
/// enabled-mode misses do not regardless of what the host holds.
pub fn file_exists(heap: &Heap, path: &str) -> bool {
    if heap.io.browser_files_enabled {
        return browser_bytes(heap, path).is_some() || browser_dir_exists(heap, path);
    }
    if heap.io.browser_files.contains_key(path) || installed_directory(heap, path) {
        return true;
    }
    match crate::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), path) {
        Some(host) => std::path::Path::new(&host).exists(),
        None => false,
    }
}

/// Move a virtual file without duplicating its payload or temporarily
/// consuming another file slot. Validate both paths before removing anything.
pub fn browser_rename_file(heap: &mut Heap, from: &str, to: &str) -> io::Result<()> {
    let source = browser_key(heap, from)?;
    let target = browser_key(heap, to)?;
    if !is_directory(heap, parent(&target)) || is_directory(heap, &target) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let bytes = heap
        .io
        .browser_files
        .get(&source)
        .ok_or(io::ErrorKind::NotFound)?;
    if source == target {
        return Ok(());
    }
    // A moved user file already occupies one slot. A moved runtime
    // resource becomes a new user file and needs admission first.
    if heap.io.runtime_resource_keys.contains(&source) {
        admit_file(heap, &target, bytes.len())?;
    }
    let files = &mut heap.io.browser_files;
    let bytes = files.remove(&source).ok_or(io::ErrorKind::NotFound)?;
    heap.io.runtime_resource_keys.remove(&source);
    heap.io.runtime_resource_keys.remove(&target);
    heap.io.browser_metadata.remove(&target);
    if let Some(meta) = heap.io.browser_metadata.remove(&source) {
        heap.io.browser_metadata.insert(target.clone(), meta);
    }
    files.insert(target, bytes);
    Ok(())
}

/// Removal exactly as the write contract — virtual entries drop, and
/// enabled mode never reaches the host.
pub fn remove_file(heap: &mut Heap, path: &str) -> io::Result<()> {
    if heap.io.browser_files_enabled {
        let key = browser_key(heap, path)?;
        heap.io.runtime_resource_keys.remove(&key);
        if heap.io.browser_files.contains_key(&key) {
            heap.io.browser_metadata.remove(&key);
        }
        return heap
            .io
            .browser_files
            .remove(&key)
            .map(|_| ())
            .ok_or_else(|| io::ErrorKind::NotFound.into());
    }
    if heap.io.browser_files.remove(path).is_some() {
        heap.io.runtime_resource_keys.remove(path);
        return Ok(());
    }
    match crate::path_policy::resolve_host_write_path(heap.io.path_policy.as_ref(), path) {
        Some(host) => std::fs::remove_file(&host),
        None => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "path refused",
        )),
    }
}

const MAX_BROWSER_FILES: usize = 128;
const MAX_BROWSER_DIRECTORIES: usize = 512;
const MAX_BROWSER_BYTES: usize = 8 * 1024 * 1024;

fn parent(key: &str) -> &str {
    key.rsplit_once('/').map_or("", |(parent, _)| parent)
}

fn relative_to<'a>(name: &'a str, directory: &str) -> Option<&'a str> {
    let relative = if directory.is_empty() {
        name
    } else {
        name.strip_prefix(directory)?.strip_prefix('/')?
    };
    (!relative.is_empty()).then_some(relative)
}

fn browser_key(heap: &Heap, path: &str) -> io::Result<String> {
    if path.is_empty()
        || path.strip_prefix('/').unwrap_or(path).len()
            > crate::support::MAX_BROWSER_FILE_PATH_BYTES
        || path
            .bytes()
            .any(|b| b.is_ascii_control() || b == b'\\' || b == b':')
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut parts = Vec::new();
    if !path.starts_with('/') && !heap.io.browser_cwd.is_empty() {
        parts.extend(heap.io.browser_cwd.split('/'));
    }
    for part in path.split('/') {
        match part {
            "" | "." => (),
            ".." => {
                if !is_directory(heap, &parts.join("/")) || parts.pop().is_none() {
                    return Err(io::ErrorKind::NotFound.into());
                }
            }
            _ => parts.push(part),
        }
    }
    let key = parts.join("/");
    if key.len() > crate::support::MAX_BROWSER_FILE_PATH_BYTES {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(key)
}

pub fn browser_bytes<'a>(heap: &'a Heap, path: &str) -> Option<&'a [u8]> {
    let canonical;
    let key = if heap.io.browser_files_enabled {
        canonical = browser_key(heap, path).ok()?;
        &canonical
    } else {
        path
    };
    heap.io.browser_files.get(key).map(Vec::as_slice)
}

fn is_directory(heap: &Heap, key: &str) -> bool {
    key.is_empty() || key == "tmp" || heap.io.browser_directories.contains(key)
}

pub fn browser_dir_exists(heap: &Heap, path: &str) -> bool {
    browser_key(heap, path).is_ok_and(|key| is_directory(heap, &key))
}

pub fn browser_absolute(heap: &Heap, path: &str) -> io::Result<String> {
    browser_key(heap, path).map(|key| format!("/{key}"))
}

pub fn browser_getwd(heap: &Heap) -> String {
    format!("/{}", heap.io.browser_cwd)
}

pub fn browser_setwd(heap: &mut Heap, path: &str) -> io::Result<String> {
    let key = browser_key(heap, path)?;
    if !is_directory(heap, &key) {
        return Err(io::ErrorKind::NotFound.into());
    }
    let old = browser_getwd(heap);
    heap.io.browser_cwd = key;
    Ok(old)
}

fn missing_directories(heap: &Heap, mut key: &str) -> io::Result<Vec<String>> {
    let mut missing = Vec::new();
    while !is_directory(heap, key) {
        if heap.io.browser_files.contains_key(key) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        missing.push(key.to_owned());
        key = parent(key);
    }
    if missing.len() + heap.io.browser_directories.len() > MAX_BROWSER_DIRECTORIES {
        return Err(io::Error::other("browser directory limit exceeded"));
    }
    Ok(missing)
}

pub fn browser_create_dir(heap: &mut Heap, path: &str, recursive: bool) -> io::Result<()> {
    let key = browser_key(heap, path)?;
    let missing = missing_directories(heap, &key)?;
    if missing.is_empty() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    if !recursive && missing.len() != 1 {
        return Err(io::ErrorKind::NotFound.into());
    }
    heap.io.browser_directories.extend(missing);
    Ok(())
}

pub fn browser_entries(heap: &Heap, path: &str) -> Vec<(String, bool)> {
    let Ok(key) = browser_key(heap, path) else {
        return Vec::new();
    };
    heap.io
        .browser_directories
        .iter()
        .map(|name| (name.as_str(), true))
        .chain(std::iter::once(("tmp", true)))
        .chain(
            heap.io
                .browser_files
                .keys()
                .map(|name| (name.as_str(), false)),
        )
        .filter_map(|(name, directory)| {
            relative_to(name, &key).map(|rel| (rel.to_owned(), directory))
        })
        .collect()
}

pub fn browser_unlink(heap: &mut Heap, path: &str, recursive: bool) -> io::Result<()> {
    let key = browser_key(heap, path)?;
    if !is_directory(heap, &key) {
        heap.io.browser_metadata.remove(&key);
        heap.io.browser_files.remove(&key);
        heap.io.runtime_resource_keys.remove(&key);
        return Ok(());
    }
    if !recursive
        || key.is_empty()
        || key == "tmp"
        || key == heap.io.browser_cwd
        || relative_to(&heap.io.browser_cwd, &key).is_some()
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    heap.io
        .runtime_resource_keys
        .retain(|name| relative_to(name, &key).is_none());
    heap.io
        .browser_files
        .retain(|name, _| relative_to(name, &key).is_none());
    heap.io
        .browser_metadata
        .retain(|name, _| name != &key && relative_to(name, &key).is_none());
    heap.io
        .browser_directories
        .retain(|name| name != &key && relative_to(name, &key).is_none());
    Ok(())
}

fn admit_file(heap: &Heap, key: &str, length: usize) -> io::Result<()> {
    if is_directory(heap, key) {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    // Compute the retained user files after replacement. A previously
    // provisioned path counts like any other upload once the user writes it.
    let mut count = 0;
    let mut retained = 0usize;
    for (path, bytes) in &heap.io.browser_files {
        if path != key && !heap.io.runtime_resource_keys.contains(path) {
            count += 1;
            retained = retained.saturating_add(bytes.len());
        }
    }
    if count >= MAX_BROWSER_FILES || length > MAX_BROWSER_BYTES.saturating_sub(retained) {
        return Err(io::Error::other("browser file store limit exceeded"));
    }
    Ok(())
}

/// Preserve uploaded files when an embedder switches to the browser filesystem.
pub fn enable_browser_files(heap: &mut Heap) {
    if heap.io.browser_files_enabled {
        return;
    }
    heap.io.browser_files_enabled = true;
    let mut existing: Vec<_> = std::mem::take(&mut heap.io.browser_files)
        .into_iter()
        .collect();
    existing.sort_unstable_by(|(left, _), (right, _)| left.cmp(right));
    // Runtime-resource provenance rides the same re-keying exactly as the
    // bytes — the host file-management contract must still distinguish the
    // runtime's own resources after normalization.
    let resource_keys = std::mem::take(&mut heap.io.runtime_resource_keys);
    let mut remapped_resources = std::collections::HashSet::new();
    for (path, bytes) in existing {
        let Ok(key) = browser_key(heap, &format!("/{path}")) else {
            continue;
        };
        if let Ok(missing) = missing_directories(heap, parent(&key))
            && !is_directory(heap, &key)
        {
            heap.io.browser_directories.extend(missing);
            if resource_keys.contains(&path) {
                remapped_resources.insert(key.clone());
            }
            heap.io.browser_files.insert(key, bytes);
        }
    }
    heap.io.runtime_resource_keys = remapped_resources;
}

/// Host uploads use root-relative names and provision their parent directories.
pub fn import_browser_file(heap: &mut Heap, path: &str, bytes: Vec<u8>) -> io::Result<()> {
    if !heap.io.browser_files_enabled {
        heap.io.runtime_resource_keys.remove(path);
        heap.io.browser_files.insert(path.to_owned(), bytes);
        return Ok(());
    }
    if bytes.len() > crate::support::MAX_BROWSER_FILE_BYTES {
        return Err(io::Error::other("browser file exceeds upload size limit"));
    }
    let key = browser_key(heap, &format!("/{path}"))?;
    let missing = missing_directories(heap, parent(&key))?;
    admit_file(heap, &key, bytes.len())?;
    heap.io.browser_directories.extend(missing);
    heap.io.runtime_resource_keys.remove(&key);
    heap.io.browser_metadata.remove(&key);
    heap.io.browser_files.insert(key, bytes);
    Ok(())
}

pub fn browser_copy(
    heap: &mut Heap,
    from: &str,
    to: &str,
    recursive: bool,
    overwrite: bool,
) -> io::Result<bool> {
    browser_copy_with_metadata(heap, from, to, recursive, overwrite, true, false)
}

pub fn browser_copy_with_metadata(
    heap: &mut Heap,
    from: &str,
    to: &str,
    recursive: bool,
    overwrite: bool,
    copy_mode: bool,
    copy_date: bool,
) -> io::Result<bool> {
    let transfer = |heap: &mut Heap, source: &str, target: &str| {
        let src = heap
            .io
            .browser_metadata
            .get(source)
            .copied()
            .unwrap_or_default();
        let mut dst = heap.io.browser_metadata.remove(target).unwrap_or_default();
        if copy_mode {
            dst.mode = src.mode;
        }
        dst.modified = if copy_date { src.modified } else { None };
        if dst.mode.is_some() || dst.modified.is_some() || dst.accessed.is_some() {
            heap.io.browser_metadata.insert(target.to_owned(), dst);
        }
    };
    let source = browser_key(heap, from)?;
    let mut target = browser_key(heap, to)?;
    let source_is_dir = is_directory(heap, &source);
    if is_directory(heap, &target) {
        if source.is_empty() {
            return Ok(false);
        }
        let basename = source.rsplit('/').next().unwrap_or(&source);
        target = if target.is_empty() {
            basename.to_owned()
        } else {
            format!("{target}/{basename}")
        };
    } else if source_is_dir {
        return Ok(false);
    }
    if target == source
        || relative_to(&target, &source).is_some()
        || !is_directory(heap, parent(&target))
    {
        return Ok(false);
    }
    if !source_is_dir {
        let Some(bytes) = heap.io.browser_files.get(&source) else {
            return Ok(false);
        };
        if !overwrite && heap.io.browser_files.contains_key(&target) {
            return Ok(false);
        }
        admit_file(heap, &target, bytes.len())?;
        heap.io.runtime_resource_keys.remove(&target);
        heap.io.browser_files.insert(target.clone(), bytes.clone());
        transfer(heap, &source, &target);
        return Ok(true);
    }
    if !recursive {
        return Ok(false);
    }
    let mut entries = browser_entries(heap, from);
    entries.sort_unstable();
    let mut success = true;
    let mut parts = vec![(String::new(), true)];
    parts.extend(entries);
    for (relative, directory) in parts {
        let destination = if relative.is_empty() {
            target.clone()
        } else {
            format!("{target}/{relative}")
        };
        if destination.len() > crate::support::MAX_BROWSER_FILE_PATH_BYTES
            || !is_directory(heap, parent(&destination))
        {
            success = false;
            continue;
        }
        if directory {
            if !is_directory(heap, &destination) {
                if let Ok(missing) = missing_directories(heap, &destination) {
                    heap.io.browser_directories.extend(missing);
                } else {
                    success = false;
                }
            }
            if is_directory(heap, &destination) {
                let key = if relative.is_empty() {
                    source.clone()
                } else {
                    format!("{source}/{relative}")
                };
                transfer(heap, &key, &destination);
            }
        } else {
            let key = format!("{source}/{relative}");
            let bytes = &heap.io.browser_files[&key];
            if (!overwrite && heap.io.browser_files.contains_key(&destination))
                || admit_file(heap, &destination, bytes.len()).is_err()
            {
                success = false;
                continue;
            }
            heap.io.runtime_resource_keys.remove(&destination);
            heap.io
                .browser_files
                .insert(destination.clone(), bytes.clone());
            transfer(heap, &key, &destination);
        }
    }
    Ok(success)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn browser_with_resource() -> Heap {
        let mut heap = Heap::new();
        heap.io
            .browser_files
            .insert("lib/data".into(), b"stock".to_vec());
        heap.io.runtime_resource_keys.insert("lib/data".into());
        enable_browser_files(&mut heap);
        heap
    }

    #[test]
    fn browser_quota_counts_only_user_files_and_enforces_resource_transitions() {
        let mut heap = browser_with_resource();
        for i in 0..MAX_BROWSER_FILES {
            import_browser_file(&mut heap, &i.to_string(), vec![0]).unwrap();
        }
        assert!(import_browser_file(&mut heap, "extra", vec![]).is_err());
        assert!(write_file_at(&mut heap, "lib/data", 0, false, b"x").is_err());
        assert!(browser_rename_file(&mut heap, "lib/data", "moved").is_err());
        assert!(browser_copy(&mut heap, "lib/data", "copy", false, false).is_err());
        assert_eq!(read_file(&heap, "lib/data").unwrap(), b"stock");
        assert!(heap.io.runtime_resource_keys.contains("lib/data"));
        browser_rename_file(&mut heap, "0", "moved").unwrap();
        remove_file(&mut heap, "moved").unwrap();
        write_file_at(&mut heap, "lib/data", 0, false, b"x").unwrap();
        assert_eq!(read_file(&heap, "lib/data").unwrap(), b"xtock");
        assert!(heap.io.runtime_resource_keys.is_empty());
        assert!(write_file(&mut heap, "extra", b"").is_err());
    }

    #[test]
    fn browser_byte_limit_survives_replacement_and_rename() {
        let mut heap = browser_with_resource();
        write_file(&mut heap, "large", &vec![0; MAX_BROWSER_BYTES]).unwrap();
        assert!(import_browser_file(&mut heap, "lib/data", vec![1]).is_err());
        browser_rename_file(&mut heap, "large", "lib/data").unwrap();
        assert!(heap.io.runtime_resource_keys.is_empty());
        assert!(write_file(&mut heap, "extra", b"x").is_err());
        browser_unlink(&mut heap, "lib", true).unwrap();
        write_file(&mut heap, "extra", b"x").unwrap();
    }
}
