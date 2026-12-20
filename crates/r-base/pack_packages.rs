//! Offline conversion of pinned lazy-load records. The original R index remains
//! authoritative: the lookup key is still the original (file offset, size).
#[path = "src/packages/compact/layout.rs"]
mod layout;

use flate2::bufread::ZlibDecoder;
use layout::{COLUMNS, Field, Frame, MAX_BYTES};
use lzma_rust2::{XzOptions, XzWriter};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::{fs, path::Path};

const BLOCK: usize = 128 * 1024;
type Columns = [Vec<u8>; COLUMNS];

struct Encoder<'a> {
    input: &'a [u8],
    columns: Columns,
    next: u32,
}

impl Frame for Encoder<'_> {
    fn tag(&mut self) -> Option<u8> {
        let tag = self.input.split_off_first()?;
        self.columns[Field::Tag as usize].push(*tag);
        Some(*tag)
    }

    fn raw(&mut self, len: usize) -> Option<()> {
        self.columns[Field::Raw as usize].extend_from_slice(self.input.split_off(..len)?);
        Some(())
    }

    fn word(&mut self, field: Field) -> Option<u32> {
        let word = u32::from_le_bytes(self.input.split_off(..4)?.try_into().ok()?);
        // Zero is nil. First references appear in order, so one token
        // represents a new node. Repeated references keep their identity.
        let mut value = if matches!(field, Field::Reference) && word != 0 {
            if word == self.next {
                self.next += 1;
                1
            } else {
                word.checked_add(1)?
            }
        } else {
            word
        };
        let column = &mut self.columns[field as usize];
        while value >= 128 {
            column.push(value as u8 | 128);
            value >>= 7;
        }
        column.push(value as u8);
        Some(word)
    }
}

fn number(value: usize) -> [u8; 4] {
    u32::try_from(value)
        .expect("package offset fits u32")
        .to_le_bytes()
}

// Put similar fields from adjacent frames together for XZ. The directory
// contains one row of absolute column starts per frame plus a final end row.
// A single lookup never has to traverse the other frames in its block.
fn write_block(frames: &[Columns], data: &mut Vec<u8>) {
    let mut block = vec![0; (frames.len() + 1) * COLUMNS * 4];
    for col in 0..COLUMNS {
        for row in 0..=frames.len() {
            let at = (row * COLUMNS + col) * 4;
            let offset = number(block.len());
            block[at..at + 4].copy_from_slice(&offset);
            if let Some(frame) = frames.get(row) {
                block.extend_from_slice(&frame[col]);
            }
        }
    }
    assert!(block.len() <= MAX_BYTES);
    let mut options = XzOptions::with_preset(6);
    options.lzma_options.dict_size = BLOCK as u32;
    // Variable-length integers have no fixed byte alignment.
    options.lzma_options.pb = 0;
    let mut writer = XzWriter::new(data, options).expect("create package encoder");
    writer.write_all(&block).expect("encode package block");
    writer.finish().expect("finish package block");
}

#[derive(Default)]
struct Block {
    frames: Vec<Columns>,
    used: usize,
    ranges: Vec<[usize; 2]>,
}

impl Block {
    fn flush(&mut self, data: &mut Vec<u8>) {
        if self.frames.is_empty() {
            return;
        }
        let start = data.len();
        write_block(&self.frames, data);
        self.ranges.push([start, data.len()]);
        self.frames.clear();
        self.used = 0;
    }
}

fn pack(source: &[u8]) -> Vec<u8> {
    let mut entries: Vec<[usize; 6]> = Vec::new();
    let mut seen = HashMap::<&[u8], usize>::new();
    let mut data = Vec::new();
    let mut rest = source;
    let mut groups = [Block::default(), Block::default()];
    while !rest.is_empty() {
        let length = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
        let mut decoder = ZlibDecoder::new(&rest[4..]);
        let mut frame = Vec::new();
        decoder
            .read_to_end(&mut frame)
            .expect("package zlib record");
        assert_eq!(frame.len(), length);
        assert!((30..=MAX_BYTES).contains(&length) && frame.starts_with(b"RBG1") && frame[8] == 0);
        let size = 4 + decoder.total_in() as usize;
        let offset = source.len() - rest.len();
        let record = &rest[..size];
        rest = &rest[size..];
        if let Some(&previous) = seen.get(record) {
            let mut entry = entries[previous];
            entry[0] = offset;
            entries.push(entry);
            continue;
        }
        seen.insert(record, entries.len());
        let mut encoder = Encoder {
            input: &frame,
            columns: Columns::default(),
            next: 2,
        };
        encoder.transfer().expect("unsupported pinned RBG1 frame");
        assert!(encoder.input.is_empty());
        // Namespace setup loads persistent references (50) and their short
        // vector records (9). Keep them out of the larger function blocks so
        // starting a session need not repeatedly inflate unrelated bytecode.
        let metadata = matches!(frame[29], 50 | 9) && length <= 8192;
        let group = usize::from(metadata);
        let block = &mut groups[group];
        let limit = if metadata { 16 * 1024 } else { BLOCK };
        let bytes = encoder.columns.iter().map(Vec::len).sum::<usize>() + COLUMNS * 4;
        if block.used + bytes > limit {
            block.flush(&mut data);
        }
        entries.push([
            offset,
            size,
            group,
            block.ranges.len(),
            block.frames.len(),
            length,
        ]);
        block.frames.push(encoder.columns);
        block.used += bytes;
    }
    for block in &mut groups {
        block.flush(&mut data);
    }
    let mut file = b"RPK2".to_vec();
    file.extend(number(entries.len()));
    for [offset, size, group, block, row, length] in entries {
        let [start, end] = groups[group].ranges[block];
        file.extend(
            [offset, size, start, end, row, length]
                .into_iter()
                .flat_map(number),
        );
    }
    file.extend(data);
    file
}

pub fn build(output: &Path, analysis_tools: bool) {
    for name in [
        "methods",
        "stats",
        "utils",
        "graphics",
        "grDevices",
        "stats4",
        "tools",
    ] {
        let path = match name {
            "methods" => Path::new("src/assets/methods/methods.rdb").to_owned(),
            "tools" if analysis_tools => output.join("tools-analysis.rdb"),
            _ => Path::new("src/assets/packages")
                .join(name)
                .join(format!("{name}.rdb")),
        };
        if !path.starts_with(output) {
            println!("cargo:rerun-if-changed={}", path.display());
        }
        let source = fs::read(path).expect("read package database");
        fs::write(output.join(format!("{name}.rpk")), pack(&source))
            .expect("write compact package");
    }
}
