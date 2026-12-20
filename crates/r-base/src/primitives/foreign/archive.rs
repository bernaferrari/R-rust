use super::countfields::caller_env_global;
use super::*;

/// One central-directory entry of a zip archive exactly as minizip's
/// unz_file_info64 arranges.
struct ZipEntry {
    name: String,
    method: u16,
    compressed_size: u64,
    uncompressed_size: u64,
    local_offset: u64,
    year: u32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
}

/// Parse the end-of-central-directory and central directory exactly as
/// minizip's unzOpen64 arranges — the record located by scanning the
/// archive's tail for the 0x06054b50 signature.
fn zip_central_directory(bytes: &[u8]) -> Result<Vec<ZipEntry>, ()> {
    let le16 = |at: usize| -> u16 { u16::from_le_bytes([bytes[at], bytes[at + 1]]) };
    let le32 = |at: usize| -> u32 {
        u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    };
    let tail_start = bytes.len().saturating_sub(65557 + 22);
    let mut eocd = None;
    let mut at = bytes.len().saturating_sub(22);
    loop {
        if bytes.len() >= at + 22 && le32(at) == 0x0605_4b50 {
            eocd = Some(at);
            break;
        }
        if at == tail_start || at == 0 {
            break;
        }
        at -= 1;
    }
    let Some(eocd) = eocd else {
        return Err(());
    };
    let count = le16(eocd + 10) as usize;
    let mut offset = le32(eocd + 16) as usize;
    let mut entries = Vec::new();
    for _ in 0..count {
        if offset.saturating_add(46) > bytes.len() || le32(offset) != 0x0201_4b50 {
            return Err(());
        }
        let method = le16(offset + 10);
        let dos_time = le16(offset + 12) as u32;
        let dos_date = le16(offset + 14) as u32;
        let compressed_size = le32(offset + 20) as u64;
        let uncompressed_size = le32(offset + 24) as u64;
        let name_len = le16(offset + 28) as usize;
        let extra_len = le16(offset + 30) as usize;
        let comment_len = le16(offset + 32) as usize;
        let local_offset = le32(offset + 42) as u64;
        if offset.saturating_add(46 + name_len + extra_len + comment_len) > bytes.len() {
            return Err(());
        }
        let name = String::from_utf8_lossy(&bytes[offset + 46..offset + 46 + name_len]).to_string();
        entries.push(ZipEntry {
            name,
            method,
            compressed_size,
            uncompressed_size,
            local_offset,
            year: (dos_date >> 9) + 1980,
            month: (dos_date >> 5) & 0xF,
            day: dos_date & 0x1F,
            hour: dos_time >> 11,
            minute: (dos_time >> 5) & 0x3F,
        });
        offset += 46 + name_len + extra_len + comment_len;
    }
    Ok(entries)
}

/// Read a single stored or deflate member from a zip archive for `unz()`.
pub(crate) fn read_zip_member(
    heap: &Heap,
    zipfile: &str,
    member: &str,
) -> Result<Vec<u8>, RSignal> {
    let bytes = r_core::vfile::read_file(heap, zipfile).map_err(|_| {
        RSignal::error(EvalError::Condition(format!(
            "cannot open zip file '{zipfile}'"
        )))
    })?;
    let entries = zip_central_directory(&bytes).map_err(|_| {
        RSignal::error(EvalError::Condition(format!(
            "cannot open zip file '{zipfile}'"
        )))
    })?;
    let Some(entry) = entries.iter().find(|e| e.name == member) else {
        return Err(EvalError::Condition(format!(
            "cannot open the connection: '{member}' not found in '{zipfile}'"
        ))
        .into());
    };
    let local = entry.local_offset as usize;
    if local.saturating_add(30) > bytes.len() {
        return Err(EvalError::Condition("corrupt zip entry".to_string()).into());
    }
    let le16 = |at: usize| -> u16 { u16::from_le_bytes([bytes[at], bytes[at + 1]]) };
    let le32 = |at: usize| -> u32 {
        u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    };
    if le32(local) != 0x0403_4b50 {
        return Err(EvalError::Condition("corrupt zip entry".to_string()).into());
    }
    let name_len = le16(local + 26) as usize;
    let extra_len = le16(local + 28) as usize;
    let data_start = local.saturating_add(30 + name_len + extra_len);
    let data_end = data_start.saturating_add(entry.compressed_size as usize);
    if data_end > bytes.len() {
        return Err(EvalError::Condition("corrupt zip entry".to_string()).into());
    }
    heap.check_allocation(entry.uncompressed_size as usize, 1)?;
    match entry.method {
        0 if entry.compressed_size == entry.uncompressed_size => {
            Ok(bytes[data_start..data_end].to_vec())
        }
        8 => {
            use flate2::read::DeflateDecoder;
            use std::io::Read;
            let mut decoder =
                DeflateDecoder::new(&bytes[data_start..data_end]).take(entry.uncompressed_size + 1);
            let mut out = Vec::new();
            decoder
                .read_to_end(&mut out)
                .map_err(|_| EvalError::Condition("corrupt deflate stream in zip".to_string()))?;
            if out.len() as u64 != entry.uncompressed_size {
                return Err(
                    EvalError::Condition("corrupt deflate stream in zip".to_string()).into(),
                );
            }
            Ok(out)
        }
        _ => Err(EvalError::Condition("unsupported zip compression method".to_string()).into()),
    }
}

/// GNU dounzip.c's Runzip exactly — the internal unzip adapter validating
/// its arguments in GNU's order, listing the archive exactly as ziplist
/// arranges, and extracting stored/deflate members exactly as zipunzip
/// arranges.
pub(super) fn unzip_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    let string_scalar = |value: ValueId, what: &str| -> Result<String, RSignal> {
        match heap.object(value) {
            Some(RObject::String(vals)) if vals.len() == 1 => {
                Ok(interner.string_text(vals[0]).to_string())
            }
            _ => Err(EvalError::Condition(format!("invalid '{what}' argument")).into()),
        }
    };
    let logical_scalar = |value: ValueId, what: &str| -> Result<bool, RSignal> {
        let v = match heap.object(value) {
            Some(RObject::Logical(vals)) if vals.len() == 1 => vals[0],
            _ => {
                return Err(EvalError::Condition(format!("invalid '{what}' argument")).into());
            }
        };
        if v == r_core::object::NA_INTEGER {
            return Err(EvalError::Condition(format!("invalid '{what}' argument")).into());
        }
        Ok(v != 0)
    };
    if values.len() != 7 {
        return Err(incorrect_foreign_count("unzip", values.len(), 7));
    }
    let zipfile = match heap.object(values[0]) {
        Some(RObject::String(vals)) if vals.len() == 1 => interner.string_text(vals[0]).to_string(),
        _ => return Err(EvalError::Condition("invalid zip name argument".to_string()).into()),
    };
    let wanted: Vec<String> = match heap.object(values[1]) {
        Some(RObject::Nil) | None => Vec::new(),
        Some(RObject::String(vals)) => vals
            .iter()
            .map(|s| interner.string_text(*s).to_string())
            .collect(),
        _ => return Err(EvalError::Condition("invalid 'files' argument".to_string()).into()),
    };
    let exdir = string_scalar(values[2], "exdir")?;
    let directory_exists = if heap.io.browser_files_enabled {
        r_core::vfile::browser_dir_exists(heap, &exdir)
    } else {
        r_core::path_policy::resolve_host_path(heap.io.path_policy.as_ref(), &exdir)
            .is_some_and(|dir| std::path::Path::new(&dir).is_dir())
    };
    if !directory_exists {
        return Err(EvalError::Condition("'exdir' does not exist".to_string()).into());
    }
    let list = logical_scalar(values[3], "list")?;
    let overwrite = logical_scalar(values[4], "overwrite")?;
    let junkpaths = logical_scalar(values[5], "junkpaths")?;
    let _set_times = logical_scalar(values[6], "setTimes")?;
    let bytes = r_core::vfile::read_file(heap, &zipfile).map_err(|_| {
        RSignal::error(EvalError::Condition(format!(
            "zip file '{zipfile}' cannot be opened"
        )))
    })?;
    let entries = zip_central_directory(&bytes).map_err(|_| {
        RSignal::error(EvalError::Condition(format!(
            "zip file '{zipfile}' cannot be opened"
        )))
    })?;
    if list {
        // ziplist exactly — names, uncompressed lengths, and the
        // "%Y-%m-%d %H:%M" date strings the R-level wrapper parses.
        let names: Vec<String> = entries.iter().map(|e| e.name.clone()).collect();
        let lengths: Vec<f64> = entries.iter().map(|e| e.uncompressed_size as f64).collect();
        let dates: Vec<String> = entries
            .iter()
            .map(|e| {
                format!(
                    "{}-{:02}-{:02} {:02}:{:02}",
                    e.year, e.month, e.day, e.hour, e.minute
                )
            })
            .collect();
        let name_ids: Vec<_> = names.iter().map(|n| interner.intern_string(n)).collect();
        let date_ids: Vec<_> = dates.iter().map(|d| interner.intern_string(d)).collect();
        let items = vec![
            heap.alloc(RObject::String(name_ids)),
            heap.alloc(RObject::Real(lengths)),
            heap.alloc(RObject::String(date_ids)),
        ];
        return Ok(heap.alloc(RObject::List(items)));
    }
    // zipunzip exactly — stored and deflate members extracted under exdir,
    // junkpaths flattening the member's directory portion exactly as
    // minizip arranges.
    let mut extracted: Vec<String> = Vec::new();
    let mut missing = false;
    for want in if wanted.is_empty() {
        entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>()
    } else {
        wanted.clone()
    } {
        let Some(entry) = entries.iter().find(|e| e.name == want) else {
            missing = true;
            continue;
        };
        let local = entry.local_offset as usize;
        if local.saturating_add(30) > bytes.len() {
            continue;
        }
        let le16 = |at: usize| -> u16 { u16::from_le_bytes([bytes[at], bytes[at + 1]]) };
        let le32 = |at: usize| -> u32 {
            u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        if le32(local) != 0x0403_4b50 {
            continue;
        }
        let name_len = le16(local + 26) as usize;
        let extra_len = le16(local + 28) as usize;
        let data_start = local.saturating_add(30 + name_len + extra_len);
        let data_end = data_start.saturating_add(entry.compressed_size as usize);
        if data_end > bytes.len() {
            continue;
        }
        heap.check_allocation(entry.uncompressed_size as usize, 1)?;
        let payload: Vec<u8> = match entry.method {
            0 if entry.compressed_size == entry.uncompressed_size => {
                bytes[data_start..data_end].to_vec()
            }
            8 => {
                use flate2::read::DeflateDecoder;
                use std::io::Read;
                let mut decoder = DeflateDecoder::new(&bytes[data_start..data_end])
                    .take(entry.uncompressed_size + 1);
                let mut out = Vec::new();
                if decoder.read_to_end(&mut out).is_err()
                    || out.len() as u64 != entry.uncompressed_size
                {
                    continue;
                }
                out
            }
            _ => continue,
        };
        let relative = if junkpaths {
            entry
                .name
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(&entry.name)
                .to_string()
        } else {
            entry.name.clone()
        };
        if entry.name.ends_with('/') {
            continue;
        }
        // Archive members are relative to the extraction directory.
        let member = std::path::Path::new(&relative);
        if member.components().any(|c| {
            !matches!(
                c,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        }) {
            return Err(EvalError::TypeError("invalid archive member path").into());
        }
        let target = std::path::Path::new(&exdir).join(member);
        let Some(path) = target.to_str() else {
            continue;
        };
        if !overwrite && r_core::vfile::file_exists(heap, path) {
            continue;
        }
        if heap.io.browser_files_enabled {
            if let Some(parent) = target.parent().and_then(|p| p.to_str())
                && !r_core::vfile::browser_dir_exists(heap, parent)
            {
                let _ = r_core::vfile::browser_create_dir(heap, parent, true);
            }
        } else if let Some(host) =
            r_core::path_policy::resolve_host_write_path(heap.io.path_policy.as_ref(), path)
            && let Some(parent) = std::path::Path::new(&host).parent()
        {
            let _ = std::fs::create_dir_all(parent);
        }
        if r_core::vfile::write_file(heap, path, &payload).is_ok() {
            extracted.push(relative);
        }
    }
    if missing {
        super::super::conditions::signal_warning(
            heap,
            interner,
            "requested file not found in the zip file",
            caller_env_global(heap),
        )?;
    }
    let name_ids: Vec<_> = extracted
        .iter()
        .map(|n| interner.intern_string(n))
        .collect();
    Ok(heap.alloc(RObject::String(name_ids)))
}
