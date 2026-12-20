//! Random access to the build-time package blocks (see pack_packages.rs).
mod layout;

use layout::{COLUMNS, Field, Frame, MAX_BYTES};
use std::io::Read;

const ENTRY: usize = 6 * 4;

fn word(bytes: &[u8], offset: usize) -> usize {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize
}

struct Decoder<'a> {
    columns: [&'a [u8]; COLUMNS],
    output: &'a mut [u8],
    next: u32,
}

impl Frame for Decoder<'_> {
    fn tag(&mut self) -> Option<u8> {
        let tag = *self.columns[Field::Tag as usize].split_off_first()?;
        *self.output.split_off_first_mut()? = tag;
        Some(tag)
    }

    fn raw(&mut self, len: usize) -> Option<()> {
        let bytes = self.columns[Field::Raw as usize].split_off(..len)?;
        self.output.split_off_mut(..len)?.copy_from_slice(bytes);
        Some(())
    }

    fn word(&mut self, field: Field) -> Option<u32> {
        let is_reference = matches!(field, Field::Reference);
        let column = &mut self.columns[field as usize];
        let mut word = 0u32;
        for shift in (0..32).step_by(7) {
            let byte = *column.split_off_first()?;
            if shift == 28 && byte > 15 {
                return None;
            }
            word |= u32::from(byte & 127) << shift;
            if byte < 128 {
                break;
            }
        }
        if is_reference && word != 0 {
            if word == 1 {
                word = self.next;
                self.next += 1;
            } else {
                word -= 1;
            }
        }
        self.output
            .split_off_mut(..4)?
            .copy_from_slice(&word.to_le_bytes());
        Some(word)
    }
}

fn restore(block: &[u8], row: usize, length: usize) -> Option<Vec<u8>> {
    const ROW: usize = COLUMNS * 4;
    let directory = block.get(row.checked_mul(ROW)?..)?.get(..2 * ROW)?;
    let mut columns: [&[u8]; COLUMNS] = [&[]; COLUMNS];
    for (i, column) in columns.iter_mut().enumerate() {
        *column = block.get(word(directory, i * 4)..word(directory, ROW + i * 4))?;
    }
    if length > MAX_BYTES || !columns[Field::Raw as usize].starts_with(b"RBG1") {
        return None;
    }
    let mut out = vec![0; length];
    let mut decoder = Decoder {
        columns,
        output: &mut out,
        next: 2,
    };
    decoder.transfer()?;
    if !decoder.output.is_empty() || decoder.columns.iter().any(|col| !col.is_empty()) {
        return None;
    }
    Some(out)
}

pub(super) fn record(file: &[u8], offset: u32, size: u32) -> Option<Vec<u8>> {
    // The sorted directory maps each original offset/size pair to an XZ
    // stream, directory row and exact output size.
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
    lzma_rust2::XzReader::new_mem_limit(compressed, false, 512)
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut block)
        .ok()?;
    if block.len() > MAX_BYTES {
        return None;
    }
    restore(&block, word(entry, 16), word(entry, 20))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packages::asset_for_package;

    #[test]
    fn rejects_truncated_and_overflowing_words() {
        for bytes in [&[128][..], &[255, 255, 255, 255, 16], &[128; 5]] {
            let mut output = [0; 4];
            let mut decoder = Decoder {
                columns: [bytes; COLUMNS],
                output: &mut output,
                next: 2,
            };
            assert_eq!(decoder.word(Field::Length), None);
        }
    }

    #[test]
    fn rejects_invalid_ranges_and_truncated_blocks() {
        let file = asset_for_package("stats").unwrap().database;
        assert!(record(file, 1, 1489).is_none());
        assert!(record(file, 0, 1488).is_none());
        assert!(record(&file[..7], 0, 1489).is_none());
        let header_len = 8 + word(file, 4) * ENTRY;
        assert!(record(&file[..header_len + 1], 0, 1489).is_none());
        assert!(restore(&[], usize::MAX, 25).is_none());
        assert!(restore(&[0; 2 * COLUMNS * 4], 0, 25).is_none());
    }
}
