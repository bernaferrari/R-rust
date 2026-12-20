//! Offline conversion of pinned lazy-load records. The original R index remains
//! authoritative: the lookup key is still the original (file offset, size).
use flate2::bufread::ZlibDecoder;
use lzma_rust2::{XzOptions, XzWriter};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::{fs, path::Path};

const BLOCK: usize = 128 * 1024;

// RBG1 assigns new nodes sequential little-endian IDs. Replace each first
// occurrence with a token so repeated object layouts compress together.
// This is a byte filter: even a match inside a string is exactly reversible.
fn filter(frame: &[u8], out: &mut Vec<u8>) {
    let mut next = 2u32;
    let mut rest = frame;
    while let Some((&byte, tail)) = rest.split_first() {
        if rest.starts_with(&next.to_le_bytes()) {
            out.push(254);
            next += 1;
            rest = &rest[4..];
        } else {
            if matches!(byte, 253 | 254) {
                out.push(253);
            }
            out.push(byte);
            rest = tail;
        }
    }
}

fn number(value: usize) -> [u8; 4] {
    u32::try_from(value)
        .expect("package offset fits u32")
        .to_le_bytes()
}

fn pack(source: &[u8]) -> Vec<u8> {
    let mut entries: Vec<[usize; 6]> = Vec::new();
    let mut seen = HashMap::<&[u8], usize>::new();
    let mut data = Vec::new();
    let mut rest = source;
    while !rest.is_empty() {
        let mut block = Vec::new();
        let start = data.len();
        let first = entries.len();
        while !rest.is_empty() {
            let length = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
            if !block.is_empty() && block.len() + length > BLOCK {
                break;
            }
            let mut decoder = ZlibDecoder::new(&rest[4..]);
            let mut frame = Vec::new();
            decoder
                .read_to_end(&mut frame)
                .expect("package zlib record");
            assert_eq!(frame.len(), length);
            assert!(frame.starts_with(b"RBG1"));
            let size = 4 + decoder.total_in() as usize;
            // Identical pinned records can occur under different names. Share
            // only their storage, never their decoded R objects or environments.
            let record = &rest[..size];
            if let Some(&previous) = seen.get(record) {
                let mut entry = entries[previous];
                entry[0] = source.len() - rest.len();
                entries.push(entry);
                rest = &rest[size..];
                continue;
            }
            seen.insert(record, entries.len());
            let inner = block.len();
            filter(&frame, &mut block);
            entries.push([
                source.len() - rest.len(),
                size,
                start,
                0,
                inner,
                block.len(),
            ]);
            rest = &rest[size..];
        }
        if block.is_empty() {
            break;
        }
        // Match the browser decoder bound, including a single oversized frame.
        assert!(block.len() <= 4 * 1024 * 1024);
        let mut options = XzOptions::with_preset(6);
        options.lzma_options.dict_size = BLOCK as u32;
        let mut writer = XzWriter::new(&mut data, options).expect("create package encoder");
        writer.write_all(&block).expect("encode package block");
        writer.finish().expect("finish package block");
        for entry in &mut entries[first..] {
            if entry[3] == 0 {
                entry[3] = data.len();
            }
        }
    }
    let mut file = b"RPK1".to_vec();
    file.extend(number(entries.len()));
    for entry in entries {
        file.extend(entry.into_iter().flat_map(number));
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
