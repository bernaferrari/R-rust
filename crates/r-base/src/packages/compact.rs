//! Random access to the build-time package blocks (see pack_packages.rs).
use std::io::Read;

const ENTRY: usize = 6 * 4;

fn word(bytes: &[u8], offset: usize) -> usize {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize
}

fn restore(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut next = 2u32;
    let mut iter = bytes.iter().copied();
    while let Some(byte) = iter.next() {
        match byte {
            253 => match iter.next()? {
                literal @ (253 | 254) => out.push(literal),
                _ => return None,
            },
            254 => {
                out.extend(next.to_le_bytes());
                next += 1;
            }
            _ => out.push(byte),
        }
    }
    out.starts_with(b"RBG1").then_some(out)
}

pub(super) fn record(file: &[u8], offset: u32, size: u32) -> Option<Vec<u8>> {
    // The sorted directory maps each original offset/size pair to an XZ
    // stream and a range in that stream. Outsize frames get their own block.
    let header = file.get(..8)?;
    let len = word(header, 4).checked_mul(ENTRY)?;
    let (entries, data) = file[8..].split_at_checked(len)?;
    let (entries, _) = entries.as_chunks::<ENTRY>();
    let i = entries
        .binary_search_by_key(&(offset as usize), |e| word(e, 0))
        .ok()?;
    let entry = &entries[i];
    if word(entry, 4) != size as usize {
        return None;
    }
    let compressed = data.get(word(entry, 8)..word(entry, 12))?;
    let mut block = Vec::new();
    // Bound both the decoder's dictionary and the largest single record.
    const MAX_BLOCK: usize = 4 * 1024 * 1024;
    lzma_rust2::XzReader::new_mem_limit(compressed, false, 512)
        .take(MAX_BLOCK as u64 + 1)
        .read_to_end(&mut block)
        .ok()?;
    if block.len() > MAX_BLOCK {
        return None;
    }
    restore(block.get(word(entry, 16)..word(entry, 20))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packages::asset_for_package;

    #[test]
    fn rejects_invalid_ranges_and_truncated_blocks() {
        let file = asset_for_package("stats").unwrap().database;
        assert!(record(file, 1, 1489).is_none());
        assert!(record(file, 0, 1488).is_none());
        assert!(record(&file[..7], 0, 1489).is_none());
        let header_len = 8 + word(file, 4) * ENTRY;
        assert!(record(&file[..header_len + 1], 0, 1489).is_none());
        assert!(restore(b"RBG1\xfd").is_none());
    }
}
