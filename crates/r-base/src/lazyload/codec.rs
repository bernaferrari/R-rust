use r_core::gnuser;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use std::io::{Read, Write};

fn zlib_compress(payload: &[u8]) -> Result<Vec<u8>, String> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(6));
    encoder
        .write_all(payload)
        .map_err(|error| format!("zlib lazy-load compression failed: {error}"))?;
    encoder
        .finish()
        .map_err(|error| format!("zlib lazy-load compression finish failed: {error}"))
}

fn bzip2_compress(payload: &[u8]) -> Result<Vec<u8>, String> {
    let mut encoder = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::new(9));
    encoder
        .write_all(payload)
        .map_err(|error| format!("bzip2 lazy-load compression failed: {error}"))?;
    encoder
        .finish()
        .map_err(|error| format!("bzip2 lazy-load compression finish failed: {error}"))
}

fn lzma2_compress(payload: &[u8]) -> Result<Vec<u8>, String> {
    let mut encoder =
        lzma_rust2::Lzma2Writer::new(Vec::new(), lzma_rust2::Lzma2Options::with_preset(6));
    encoder
        .write_all(payload)
        .map_err(|error| format!("xz lazy-load compression failed: {error}"))?;
    encoder
        .finish()
        .map_err(|error| format!("xz lazy-load compression finish failed: {error}"))
}

/// Apply exactly the compression envelope GNU's R_compress1/2/3 write: a
/// system-independent big-endian uncompressed length, then generation one
/// zlib bytes directly or the generation two/three codec marker. The bzip2
/// and xz generations retain GNU's plaintext fallback for expansions.
pub(super) fn compress_database_record(payload: &[u8], compressed: i32) -> Result<Vec<u8>, String> {
    let length = u32::try_from(payload.len())
        .map_err(|_| "lazy-load record exceeds GNU's 32-bit compression envelope".to_string())?;
    if compressed == 0 {
        return Ok(payload.to_vec());
    }
    let mut out = length.to_be_bytes().to_vec();
    match compressed {
        1 => out.extend_from_slice(&zlib_compress(payload)?),
        2 => {
            let compressed_bytes = bzip2_compress(payload)?;
            if compressed_bytes.len() > payload.len() {
                out.push(b'0');
                out.extend_from_slice(payload);
            } else {
                out.push(b'2');
                out.extend_from_slice(&compressed_bytes);
            }
        }
        3 => {
            let compressed_bytes = lzma2_compress(payload)?;
            if compressed_bytes.len() > payload.len() + 5 {
                out.push(b'0');
                out.extend_from_slice(payload);
            } else {
                out.push(b'Z');
                out.extend_from_slice(&compressed_bytes);
            }
        }
        _ => {
            return Err(format!(
                "unsupported lazy-load compression integer {compressed}"
            ));
        }
    }
    Ok(out)
}

/// GNU mode 1 implies zlib, modes 2 and 3 have an explicit codec tag.
/// Stored records are borrowed directly, including mode 0 without a header.
pub(super) enum Record<'a> {
    Stored(&'a [u8]),
    Compressed(Compressed<'a>),
}

pub(super) struct Compressed<'a> {
    codec: Codec,
    bytes: &'a [u8],
    pub(super) expected: u32,
}

enum Codec {
    Zlib,
    Bzip2,
    Lzma2,
}

impl Compressed<'_> {
    pub(super) fn window_bytes(&self) -> usize {
        match self.codec {
            Codec::Zlib | Codec::Bzip2 => 0,
            Codec::Lzma2 => self
                .expected
                .clamp(4096, lzma_rust2::LzmaOptions::DICT_SIZE_DEFAULT)
                .next_power_of_two() as usize,
        }
    }

    fn open(&self) -> Box<dyn Read + '_> {
        match self.codec {
            Codec::Zlib => Box::new(flate2::bufread::ZlibDecoder::new(self.bytes)),
            Codec::Bzip2 => Box::new(bzip2::bufread::BzDecoder::new(self.bytes)),
            Codec::Lzma2 => {
                let window = self.window_bytes() as u32;
                Box::new(lzma_rust2::Lzma2Reader::new(self.bytes, window, None))
            }
        }
    }
}

pub(super) fn record_envelope(record: &[u8], compressed: i32) -> Option<Record<'_>> {
    if compressed == 0 {
        return Some(Record::Stored(record));
    }
    let (header, body) = record.split_first_chunk::<4>()?;
    let expected = u32::from_be_bytes(*header);
    let (tag, bytes) = match compressed {
        1 => (b'1', body),
        2 | 3 => {
            let (&tag, bytes) = body.split_first()?;
            (tag, bytes)
        }
        _ => return None,
    };
    let codec = match tag {
        b'0' => return (bytes.len() == expected as usize).then_some(Record::Stored(bytes)),
        b'1' => Codec::Zlib,
        b'2' => Codec::Bzip2,
        b'Z' if compressed == 3 => Codec::Lzma2,
        _ => return None,
    };
    Some(Record::Compressed(Compressed {
        codec,
        bytes,
        expected,
    }))
}

impl Record<'_> {
    pub(super) fn decode(
        &self,
        heap: &mut r_core::heap::Heap,
        interner: &mut SymbolInterner,
        default_env: ValueId,
        resolver: Option<gnuser::PersistentRestore<'_>>,
    ) -> std::io::Result<Option<(ValueId, usize)>> {
        let lookup = &crate::primitives::primitive_id_for_name;
        match self {
            Self::Stored(bytes) => Ok(gnuser::decode_rds_with_restore(
                heap,
                interner,
                bytes,
                default_env,
                lookup,
                resolver,
            )),
            Self::Compressed(record) => gnuser::decode_rds_stream_with_restore(
                heap,
                interner,
                || record.open(),
                Some(record.expected as usize),
                default_env,
                lookup,
                resolver,
            ),
        }
    }
}

/// Only baked RBG1 datasets use a slice-only decoder. GNU databases use
/// Record::decode and never materialize an intermediate plaintext frame.
pub(crate) fn decompress_record(record: &[u8], compressed: i32) -> Option<Vec<u8>> {
    match record_envelope(record, compressed)? {
        Record::Stored(bytes) => Some(bytes.to_vec()),
        Record::Compressed(record) => {
            let mut out = Vec::new();
            record
                .open()
                .take(u64::from(record.expected) + 1)
                .read_to_end(&mut out)
                .ok()?;
            (out.len() == record.expected as usize).then_some(out)
        }
    }
}

pub(super) fn bytecode_error(
    path: &str,
    offset: usize,
    length: usize,
    issue: gnuser::BytecodeIssue,
) -> String {
    format!(
        "lazy-load database '{path}' record at offset {offset} length {length} contains {issue}"
    )
}
