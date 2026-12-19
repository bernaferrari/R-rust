use super::state::FilePositions;
use super::*;

/// Encode one complete compressed member exactly as GNU's connection
/// codecs emit it: gzip carries mtime zero and the Unix OS byte, bzip2
/// uses the requested block level, and xz uses liblzma's CRC32 check —
/// the header shape GNU R's connections produce.
pub(in crate::primitives) fn compress_connection_bytes(
    heap: &Heap,
    bytes: &[u8],
    codec: CompressionCodec,
    level: i32,
) -> Result<Vec<u8>, EvalError> {
    use std::io::Write;
    match codec {
        CompressionCodec::Gzip => {
            let level = level.clamp(0, 9) as u32;
            let mut encoder = flate2::GzBuilder::new()
                .mtime(0)
                .operating_system(3)
                .write(Vec::new(), flate2::Compression::new(level));
            encoder
                .write_all(bytes)
                .and_then(|()| encoder.finish())
                .map_err(|e| EvalError::Condition(format!("gzip compression failed: {e}")))
        }
        CompressionCodec::Bzip2 => {
            let level = level.clamp(1, 9) as u32;
            let mut encoder =
                bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::new(level));
            encoder
                .write_all(bytes)
                .and_then(|()| encoder.finish())
                .map_err(|e| EvalError::Condition(format!("bzip2 compression failed: {e}")))
        }
        CompressionCodec::Xz => {
            let preset = level.unsigned_abs().min(9);
            let mut options = lzma_rust2::XzOptions::with_preset(preset);
            options.set_check_sum_type(lzma_rust2::CheckType::Crc32);
            super::super::serialization::encode_xz(heap, bytes, options)
        }
    }
}

/// Compress bytes exactly as GNU memCompress's codec switch arranges.
/// gzip here is zlib's RFC1950 stream (not the gzip file container) at
/// level 6; bzip2 uses block level 9; xz uses liblzma's 9|EXTREME filter
/// settings with a CRC32 stream check. The zlib deflater is the vendored
/// pure-Rust stock-zlib port so the emitted bytes are canonical zlib's,
/// not merely another valid deflate stream.
fn compress_mem_bytes(heap: &Heap, bytes: &[u8], codec: i32) -> Result<Vec<u8>, EvalError> {
    use std::io::Write;
    match codec {
        1 => Ok(bytes.to_vec()),
        2 => Ok(zlib_bitexact_rs::zlib_compress_level6(bytes)),
        3 => {
            let mut encoder = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::new(9));
            encoder
                .write_all(bytes)
                .and_then(|()| encoder.finish())
                .map_err(|e| EvalError::Condition(format!("internal error in memCompress: {e}")))
        }
        4 => {
            // lzma_lzma_preset(9 | LZMA_PRESET_EXTREME): dict 64MiB,
            // lc=3 lp=0 pb=2, normal/bt4, nice_len=273, depth=512.
            let lzma_options = lzma_rust2::LzmaOptions::new(
                1 << 26,
                3,
                0,
                2,
                lzma_rust2::EncodeMode::Normal,
                273,
                lzma_rust2::MfType::Bt4,
                512,
            );
            let mut options = lzma_rust2::XzOptions::with_preset(9);
            options.lzma_options = lzma_options;
            options.set_check_sum_type(lzma_rust2::CheckType::Crc32);
            super::super::serialization::encode_xz(heap, bytes, options)
        }
        5 => Err(EvalError::Condition(
            "Zstd compression support was not included in this R binary.".to_string(),
        )),
        _ => Ok(bytes.to_vec()),
    }
}

/// GNU internal memCompress(from, type): raw input in, compressed raw out.
/// The base closure performs character conversion and codec-name matching;
/// this entry receives the positional integer codec exactly as do_memCompress.
pub fn mem_compress_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let input = match heap.object(operands[0]) {
        Some(RObject::Raw(bytes)) => bytes.clone(),
        _ => {
            return Err(EvalError::Condition("'from' must be raw or character".to_string()).into());
        }
    };
    let codec = match heap.object(operands[1]) {
        Some(RObject::Integer(vals)) => vals.first().copied().unwrap_or(0),
        Some(RObject::Real(vals)) => vals.first().copied().unwrap_or(0.0) as i32,
        Some(RObject::Logical(vals)) => vals.first().copied().unwrap_or(0),
        _ => 0,
    };
    let compressed = compress_mem_bytes(heap, &input, codec)?;
    heap.eval.visible = true;
    Ok(heap.alloc(RObject::Raw(compressed)))
}

fn inflate_zlib_or_gzip(heap: &Heap, input: &[u8]) -> Result<Vec<u8>, EvalError> {
    let result = if input.starts_with(&[0x1f, 0x8b]) {
        super::super::serialization::read_payload(Some(heap), || {
            flate2::read::GzDecoder::new(input)
        })
    } else {
        super::super::serialization::read_payload(Some(heap), || {
            flate2::read::ZlibDecoder::new(input)
        })
    };
    result.map_err(|_| {
        EvalError::Condition(r#"internal error -3 in memDecompress(type = "gzip")"#.into())
    })
}

fn inflate_bzip2_mem(heap: &Heap, input: &[u8]) -> Result<Vec<u8>, EvalError> {
    super::super::serialization::read_payload(Some(heap), || bzip2::read::BzDecoder::new(input))
        .map_err(|_| {
            EvalError::Condition(r#"internal error -5 in memDecompress(type = "bzip2")"#.into())
        })
}

fn inflate_xz_mem(heap: &Heap, input: &[u8]) -> Result<Vec<u8>, EvalError> {
    super::super::serialization::read_xz(Some(heap), input).map_err(|_| {
        EvalError::Condition(r#"internal error 7 in memDecompress(type = "xz") at 1"#.into())
    })
}

/// GNU internal memDecompress(from, type). The unknown codec sniffs the
/// same magic family as comp_type_from_memory — gzip files and zlib's
/// default 78 9c header, bzip2's block magic, xz and zstd — warning and
/// passing input through when nothing is recognized.
pub fn mem_decompress_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 2)?;
    let input = match heap.object(operands[0]) {
        Some(RObject::Raw(bytes)) => bytes.clone(),
        _ => {
            return Err(EvalError::Condition("'from' must be raw or character".to_string()).into());
        }
    };
    let mut codec = match heap.object(operands[1]) {
        Some(RObject::Integer(vals)) => vals.first().copied().unwrap_or(0),
        Some(RObject::Real(vals)) => vals.first().copied().unwrap_or(0.0) as i32,
        Some(RObject::Logical(vals)) => vals.first().copied().unwrap_or(0),
        _ => 0,
    };
    if codec == 5 {
        if input.len() >= 2 && input[0] == 0x1f && input[1] == 0x8b
            || input.len() >= 2 && input[0] == 0x78 && input[1] == 0x9c
        {
            codec = 2;
        } else if input.len() >= 10
            && input.starts_with(b"BZh")
            && (b'1'..=b'9').contains(&input[3])
            && (input[4..10] == [0x31, 0x41, 0x59, 0x26, 0x53, 0x59]
                || input[4..10] == [0x17, 0x72, 0x45, 0x38, 0x50, 0x90])
        {
            codec = 3;
        } else if input.len() >= 5 && input[0] == 0xfd && input[1..5] == *b"7zXZ" {
            codec = 4;
        } else if input.len() >= 4 && input[..4] == [0x28, 0xb5, 0x2f, 0xfd] {
            codec = 6;
        } else {
            signal_warning(
                heap,
                interner,
                "unknown compression, assuming none",
                caller_env,
            )?;
            codec = 1;
        }
    }
    let plain = match codec {
        1 => input,
        2 => inflate_zlib_or_gzip(heap, &input)?,
        3 => inflate_bzip2_mem(heap, &input)?,
        4 => inflate_xz_mem(heap, &input)?,
        6 => {
            return Err(EvalError::Condition(
                "Zstd compression support was not included in this R binary.".to_string(),
            )
            .into());
        }
        _ => input,
    };
    heap.eval.visible = true;
    Ok(heap.alloc(RObject::Raw(plain)))
}

/// Materialize a compressed write stream into its backing file. Returns
/// true when the connection is a compressed write stream, whether or not
/// payload bytes were accepted; closing an opened empty compressed stream
/// still emits that codec's empty member exactly as GNU.
pub(super) fn finish_compressed_write(heap: &mut Heap, con: ValueId) -> Result<bool, EvalError> {
    let pending = with_conn(heap, con, |state| {
        let (codec, level) = state.compression?;
        if state.readable || !state.open {
            return None;
        }
        let payload = std::mem::take(&mut state.compression_buf);
        let path = state.path.clone();
        let append = state.mode.starts_with('a');
        Some((codec, level, payload, path, append))
    })
    .flatten();
    let Some((codec, level, payload, path, append)) = pending else {
        return Ok(with_conn(heap, con, |state| state.compression.is_some()).unwrap_or(false));
    };
    let compressed = match compress_connection_bytes(heap, &payload, codec, level) {
        Ok(bytes) => bytes,
        Err(error) => {
            with_conn(heap, con, |state| state.compression_buf = payload);
            return Err(error);
        }
    };
    if let Some(path) = path {
        let pos = if append {
            r_core::vfile::file_len(heap, &path).unwrap_or(0)
        } else {
            0
        };
        r_core::vfile::write_file_at(heap, &path, pos, append, &compressed)
            .map_err(|e| EvalError::Condition(e.to_string()))?;
    }
    let _ = with_conn(heap, con, |state| {
        state.cursor = compressed.len();
    });
    Ok(true)
}

/// gzfile/bzfile/xzfile(description, open, encoding, compression) — the
/// compressed file constructors. GNU's base closures supply their codec's
/// default compression level; the empty open mode stays a closed read
/// connection until the first use exactly as file() does, and a write use
/// reopens in the temporary write direction.
pub fn compressed_file_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
    codec: CompressionCodec,
) -> EvalResult {
    let operands = eval_args_up_to(heap, interner, args, caller_env, 4)?;
    let path = string_operand(heap, interner, operands[0]).ok_or(EvalError::TypeError(
        "'description' must be a character string",
    ))?;
    let mode = operands
        .get(1)
        .and_then(|v| string_operand(heap, interner, *v))
        .unwrap_or_default();
    let default_level = match codec {
        CompressionCodec::Gzip | CompressionCodec::Xz => 6,
        CompressionCodec::Bzip2 => 9,
    };
    let level = operands
        .get(3)
        .and_then(|v| match heap.object(*v) {
            Some(RObject::Integer(vals)) | Some(RObject::Logical(vals)) => vals.first().copied(),
            Some(RObject::Real(vals)) => vals.first().copied().map(|x| x as i32),
            _ => None,
        })
        .unwrap_or(default_level);
    let flavor = match codec {
        CompressionCodec::Gzip => "gzfile",
        CompressionCodec::Bzip2 => "bzfile",
        CompressionCodec::Xz => "xzfile",
    };
    let con = open_file_connection(heap, interner, path, mode, flavor, caller_env)?;
    let registered = with_conn(heap, con, |state| {
        state.compression = Some((codec, level));
    });
    if registered.is_none() {
        return Err(EvalError::TypeError("invalid connection").into());
    }
    heap.eval.visible = true;
    Ok(con)
}

/// Inflate one gzip stream into a temporary vector before publishing it to
/// the connection. The chunk loop checks the session allocation budget
/// before growth so compressed input cannot bypass admission merely because
/// connection payloads live outside object slots. Failure leaves the source
/// connection untouched and therefore closeable/reusable.
fn inflate_gzcon_bytes(heap: &Heap, compressed: &[u8]) -> Result<(Vec<u8>, bool), EvalError> {
    use std::io::Read;
    if compressed.len() < 2 || compressed[0] != 0x1f || compressed[1] != 0x8b {
        heap.check_allocation(compressed.len(), 1)?;
        return Ok((compressed.to_vec(), false));
    }
    let mut decoder = flate2::read::MultiGzDecoder::new(compressed);
    let mut out = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let count = decoder
            .read(&mut chunk)
            .map_err(|_| EvalError::Condition("invalid compressed data".to_owned()))?;
        if count == 0 {
            break;
        }
        let end = out
            .len()
            .checked_add(count)
            .ok_or(EvalError::TypeError("allocation is too large"))?;
        heap.check_allocation(end, 1)?;
        out.try_reserve_exact(count)
            .map_err(|_| EvalError::TypeError("allocation is too large"))?;
        out.extend_from_slice(&chunk[..count]);
    }
    Ok((out, true))
}

/// gzcon(con, level, allowNonCompressed, text) — wrap the active binary
/// connection stream. The compressed bytes come from the connection's own
/// admitted snapshot/cursor, never by re-reading the description through the
/// host filesystem; browser files therefore decode exactly as uploaded while
/// their stored source bytes remain unchanged.
pub fn gzcon_primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    caller_env: ValueId,
) -> EvalResult {
    let operands = eval_args(heap, interner, args, caller_env, 4)?;
    let con = operands[0];
    let allow_noncompressed = coerce_logical_scalar(heap, operands[2])
        .map_err(RSignal::from)?
        .unwrap_or(true);
    let _text = coerce_logical_scalar(heap, operands[3])
        .map_err(RSignal::from)?
        .unwrap_or(false);
    if !is_connection(heap, con) {
        return Err(EvalError::TypeError("invalid connection").into());
    }
    let window = read_window(heap, con, Request::All)?;
    let compressed = with_conn(heap, con, |state| {
        if !state.open {
            return Err(EvalError::Condition("connection is not open".to_owned()));
        }
        // GNU's PR#14237 lattice exactly — a writable text connection
        // fails with its specific guidance ahead of the generic binary
        // mode check exactly as do_gzcon arranges.
        if state.kind == ConnKind::Text && state.mode.starts_with('w') {
            return Err(EvalError::Condition(
                "cannot create a 'gzcon' connection from a writable textConnection; maybe use rawConnection"
                    .to_owned(),
            ));
        }
        if !state.binary() {
            return Err(EvalError::Condition(
                "can only use read- or write- binary connections".to_owned(),
            ));
        }
        if !state.readable {
            return Err(EvalError::Condition(
                "'read' not enabled for this connection".to_owned(),
            ));
        }
        state.begin_read();
        let bytes=state.remaining(&window);heap.check_allocation(bytes.len(),1)?;Ok(bytes.to_vec())
    })
    .ok_or(EvalError::TypeError("invalid connection"))??;
    drop(window);
    let _compressed = heap.reserve_workspace(compressed.capacity())?;
    let (inflated, compressed_input) = inflate_gzcon_bytes(heap, &compressed)?;
    let input = FileInput::retained(heap, inflated.capacity())?;
    if !compressed_input && !allow_noncompressed {
        signal_warning(
            heap,
            interner,
            "file stream does not have gzip magic number",
            caller_env,
        )?;
    }
    let published = with_conn(heap, con, |state| {
        state.input = input;
        state.read_buf = inflated;
        state.cursor = 0;
        state.positions = FilePositions::default();
        state.description = format!("gzcon({})", state.description);
    });
    if published.is_none() {
        return Err(EvalError::TypeError("invalid connection").into());
    }
    let index = connection_index(heap, con).ok_or(EvalError::TypeError("invalid connection"))?;
    let external =
        connection_external(heap, con).ok_or(EvalError::TypeError("invalid connection"))?;
    let alias = heap.alloc(RObject::Integer(vec![index as i32]));
    let class = heap.alloc(RObject::String(vec![
        interner.intern_string("gzcon"),
        interner.intern_string("connection"),
    ]));
    let alias = copy_with_attrib(heap, interner, alias, "class", class).map_err(RSignal::from)?;
    let alias =
        copy_with_attrib(heap, interner, alias, "conn_id", external).map_err(RSignal::from)?;
    heap.eval.visible = true;
    Ok(alias)
}
