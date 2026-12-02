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

/// Read one path exactly as the facade's contract: virtual bytes when
/// the store holds them, NotFound when the store is enabled but misses,
/// the gated host filesystem otherwise.
pub fn read_file(heap: &Heap, path: &str) -> io::Result<Vec<u8>> {
    if let Some(bytes) = heap.io.browser_files.get(path) {
        return Ok(bytes.clone());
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

/// Write one path exactly as the facade's contract: the virtual store
/// whenever it holds the path or is enabled wholesale, the gated host
/// filesystem otherwise.
pub fn write_file(heap: &mut Heap, path: &str, bytes: &[u8]) -> io::Result<()> {
    if heap.io.browser_files.contains_key(path) || heap.io.browser_files_enabled {
        heap.io
            .browser_files
            .insert(path.to_string(), bytes.to_vec());
        return Ok(());
    }
    match crate::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), path) {
        Some(host) => std::fs::write(&host, bytes),
        None => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "path refused",
        )),
    }
}

/// Current length of the virtual or policy-resolved host file.
pub fn file_len(heap: &Heap, path: &str) -> io::Result<usize> {
    if let Some(bytes) = heap.io.browser_files.get(path) {
        return Ok(bytes.len());
    }
    if heap.io.browser_files_enabled {
        return Err(io::ErrorKind::NotFound.into());
    }
    let host = crate::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), path)
        .ok_or(io::ErrorKind::PermissionDenied)?;
    usize::try_from(std::fs::metadata(host)?.len()).map_err(io::Error::other)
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
        let length = file_len(heap, path)?;
        let offset = if append { length } else { offset };
        let end = offset
            .checked_add(bytes.len())
            .ok_or(io::ErrorKind::InvalidInput)?;
        if end > length {
            heap.check_allocation(end - length, 1)
                .map_err(|_| io::Error::other("memory limit exceeded"))?;
        }
        let buffer = heap
            .io
            .browser_files
            .get_mut(path)
            .ok_or(io::ErrorKind::NotFound)?;
        if end > length {
            buffer.try_reserve(end - length).map_err(io::Error::other)?;
            buffer.resize(end, 0);
        }
        buffer[offset..end].copy_from_slice(bytes);
        return Ok(end);
    }
    use std::io::{Seek, SeekFrom, Write};
    let host = crate::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), path)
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

/// Existence exactly as the read contract — virtual hits exist, and
/// enabled-mode misses do not regardless of what the host holds.
pub fn file_exists(heap: &Heap, path: &str) -> bool {
    if heap.io.browser_files.contains_key(path) {
        return true;
    }
    if heap.io.browser_files_enabled {
        return false;
    }
    match crate::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), path) {
        Some(host) => std::path::Path::new(&host).exists(),
        None => false,
    }
}

/// Removal exactly as the write contract — virtual entries drop, and
/// enabled mode never reaches the host.
pub fn remove_file(heap: &mut Heap, path: &str) -> io::Result<()> {
    if heap.io.browser_files.remove(path).is_some() {
        return Ok(());
    }
    if heap.io.browser_files_enabled {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "browser file not found",
        ));
    }
    match crate::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), path) {
        Some(host) => std::fs::remove_file(&host),
        None => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "path refused",
        )),
    }
}
