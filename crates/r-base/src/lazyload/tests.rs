use super::codec::{compress_database_record, record_envelope};
use super::reader::{attach_database, decode_database_record};
use super::writer::primitive_print_name;
use super::*;
use r_core::eval::force_if_promise;
use r_core::heap::{LazyDatabaseBacking, LazyReferenceKey};
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::{env, gnuser, vfile};
use std::io::Write;

fn enveloped(payload: &[u8], codec: u8, compressed: &[u8]) -> Vec<u8> {
    let mut out = (payload.len() as u32).to_be_bytes().to_vec();
    out.push(codec);
    out.extend_from_slice(compressed);
    out
}

#[test]
fn bytecode_version_validation_reports_the_database_record_location() {
    use r_core::object::BytecodeChunk;
    let mut heap = r_core::heap::Heap::new();
    let mut names = SymbolInterner::new();
    heap.io.browser_files_enabled = true;
    let path = "pkg.rdb";
    for (words, problem) in [
        (vec![], "malformed bytecode without a version word"),
        (vec![8, 17, 1], "bytecode version 8"),
        (vec![43, 17, 1], "bytecode version 43"),
    ] {
        let bad = heap.alloc(RObject::Bytecode(std::rc::Rc::new(BytecodeChunk {
            code: words.into_iter().flat_map(i32::to_le_bytes).collect(),
            constants: vec![ValueId::NIL],
        })));
        let nested = heap.alloc(RObject::Bytecode(std::rc::Rc::new(BytecodeChunk {
            code: [12_i32, 17, 1]
                .into_iter()
                .flat_map(i32::to_le_bytes)
                .collect(),
            constants: vec![ValueId::NIL, bad],
        })));
        let promise = heap.alloc(RObject::Promise {
            expr: bad,
            env: ValueId::GLOBAL_ENV,
            value: ValueId::UNBOUND,
        });
        for value in [bad, nested, promise] {
            let raw = gnuser::encode_rds(
                &heap,
                &names,
                value,
                gnuser::WireFormat::Xdr,
                3,
                &primitive_print_name,
            );
            let mut file = vec![0; 128];
            file.extend_from_slice(&raw);
            vfile::write_file(&mut heap, path, &file).unwrap();
            let error = decode_database_record(
                &mut heap,
                &mut names,
                &LazyDatabaseBacking::SessionFile(path.to_owned()),
                0,
                (128, raw.len() as u32),
                ValueId::GLOBAL_ENV,
                &Default::default(),
            )
            .unwrap_err();
            assert!(
                error.contains(&format!(
                    "'pkg.rdb' record at offset 128 length {}",
                    raw.len()
                )),
                "{error}"
            );
            assert!(error.contains(problem), "{error}");
            if !error.contains("malformed") {
                assert!(error.contains("9..12"), "{error}");
            }
        }
    }
}

#[test]
fn lazy_fetch_reads_one_browser_extent_and_restores_each_persistent_name() {
    let mut session = crate::session::Session::try_new().expect("initialize session");
    session.heap.io.browser_files_enabled = true;
    let marker = env::new_environment(&mut session.heap, ValueId::EMPTY_ENV);
    let data = session.heap.alloc(RObject::Raw(vec![0; 16385]));
    let value = session
        .heap
        .alloc(RObject::List(vec![marker, marker, data]));
    let namer = |v| (v == marker).then(|| vec!["env".to_owned(), "key".to_owned()]);
    let wire = gnuser::encode_rds_with_persistent_namer(
        &session.heap,
        &session.interner,
        value,
        gnuser::WireFormat::Xdr,
        LAZY_DATABASE_SERIALIZE_VERSION,
        &primitive_print_name,
        Some(&namer),
    );
    for mode in 0..=3 {
        let record = compress_database_record(&wire, mode).unwrap();
        let mut database = vec![0; 7];
        database.extend_from_slice(&record);
        database.push(0);
        vfile::write_file(&mut session.heap, "fetch.rdb", &database).unwrap();
        let script = format!(
            r#"
            key <- c(7L, {}L)
            n <- 0L
            restore <- function(k) {{
                stopifnot(identical(k,c("env","key")))
                invisible(gc())
                n <<- n+1L
                n
            }}
            fetch <- function(h) lazyLoadDBfetch(key, "fetch.rdb", {mode}L, h)
            msg <- function(x) tryCatch(x,error=function(e)conditionMessage(e))
            stopifnot(identical(msg(fetch(NULL)), "no restore method available"))
            stopifnot(identical(msg(fetch(function(k)stop("hook failed"))),"hook failed"))
            result <- fetch(restore)
            stopifnot(identical(result,list(1L,2L,raw(16385))),identical(n,2L))
            stopifnot(identical(msg(lazyLoadDBfetch(c(7L,2147483647L),"fetch.rdb",{mode}L,restore)),
                                "bad offset/length argument"), identical(n,2L))
        "#,
            record.len()
        );
        session.eval_script(&script).unwrap();
    }
}

#[test]
fn lazy_fetch_reactivates_only_predecoded_bundled_namespaces() {
    let mut session = crate::session::Session::try_new().expect("initialize session");
    session.heap.io.browser_files_enabled = true;
    let mut writer = crate::session::Session::try_new().expect("initialize session");
    for name in ["stats4", "outside"] {
        let ns = if name == "stats4" {
            writer.heap.packages.namespace_runtime[name]
                .namespace_env
                .unwrap()
        } else {
            env::new_environment(&mut writer.heap, ValueId::EMPTY_ENV)
        };
        writer.heap.register_loaded_namespace(name, ns);
        let wire = gnuser::encode_rds_with_persistent_namer(
            &writer.heap,
            &writer.interner,
            ns,
            gnuser::WireFormat::Xdr,
            LAZY_DATABASE_SERIALIZE_VERSION,
            &primitive_print_name,
            None,
        );
        vfile::write_file(&mut session.heap, "namespace.rdb", &wire).unwrap();
        let fetch = format!(
            "lazyLoadDBfetch(c(0L, {}L), 'namespace.rdb', 0L, NULL)",
            wire.len()
        );
        assert!(!session.heap.packages.package_registry.contains_key(name));
        if name == "stats4" {
            session
                .eval_script(&format!(
                    "ns <- {fetch}
               stopifnot('stats4' %in% loadedNamespaces(), !'package:stats4' %in% search(),
                         identical(ns, asNamespace('stats4')))"
                ))
                .unwrap();
        } else {
            vfile::browser_create_dir(&mut session.heap, "/lib/outside/R", true).unwrap();
            vfile::write_file(
                &mut session.heap,
                "/lib/outside/DESCRIPTION",
                b"Package: outside\nVersion: 1.0\n",
            )
            .unwrap();
            vfile::write_file(&mut session.heap, "/lib/outside/NAMESPACE", b"export(x)\n").unwrap();
            vfile::write_file(&mut session.heap, "/lib/outside/R/a.R", b"x <- 1\n").unwrap();
            session
                .eval_script(&format!(
                    r#"
                .libPaths('/lib')
                stopifnot('/lib' %in% .libPaths())
                msg <- tryCatch({fetch}, error=conditionMessage)
                stopifnot(identical(msg, "lazy-load database 'namespace.rdb' is corrupt"),
                          !'outside' %in% loadedNamespaces())
                # Explicit loading follows ordinary package policy. Only
                # now may the same serialized reference resolve.
                stopifnot(outside::x == 1, identical({fetch}, asNamespace('outside')))
            "#
                ))
                .unwrap();
        }
    }
}

#[test]
fn lazy_fetch_admits_encoded_bytes_before_reading_a_record() {
    let mut heap = r_core::heap::Heap::new();
    let mut interner = SymbolInterner::new();
    heap.io.browser_files_enabled = true;
    vfile::write_file(&mut heap, "record.rdb", &[0; 128]).unwrap();
    let before = heap.payload_bytes();
    heap.limits.memory_cap_bytes = Some(before + 127);
    let result = fetch_record(
        &mut heap,
        &mut interner,
        "record.rdb",
        (0, 128),
        1,
        ValueId::NIL,
        ValueId::EMPTY_ENV,
    );
    assert!(matches!(
        result,
        Err(r_core::eval::RSignal::Error(err))
            if matches!(
                err.as_ref(),
                r_core::eval::EvalError::TypeError("memory limit exceeded")
            )
    ));
    assert_eq!(heap.payload_bytes(), before);
}

#[test]
fn gnu_codec_footers_and_extents_are_verified_before_persistent_restore() {
    // Pinned GNU .Internal(lazyLoadDBinsertValue(x,file,0L,mode,hook)),
    // x=list(new.env(parent=emptyenv()),raw(16385)), hook=function(e) "marker".
    let mut heap = r_core::heap::Heap::new();
    let mut names = SymbolInterner::new();
    let marker = env::new_environment(&mut heap, ValueId::EMPTY_ENV);
    let calls = std::cell::Cell::new(0);
    let resolver = |keys: &[String]| {
        assert_eq!(keys, ["marker"]);
        calls.set(calls.get() + 1);
        Some(marker)
    };
    for (mode, hex) in [
        (
            1,
            concat!(
                "00004045789cedc63b0e82001045d187e08fd6c64db8078d153521b1a5a022366cded649",
                "5c84cd39c99bb9af3e499bee58775f99d334de1ee37318aa2fb55ded939f265dcef50fef",
                "795b97adea9adc9b00000000000000000000000000000000fff705698e06ba"
            ),
        ),
        (
            2,
            concat!(
                "0000404532425a68393141592653596ee853cf0000a07f80fff008400002000268200a40",
                "220a10000088200054254d101a00d1b287a824926803d2000657fc260011778bb713860c",
                "9004991a321017bc0932101494482249064150ea39ab32b3bd3d77d60007e2ee48a70a12",
                "0ddd0a79e0"
            ),
        ),
        (
            3,
            concat!(
                "000040455ae0404400695d002c027c19f9aff41d536a456d2f8642f74c1419546b8b0d99",
                "b20220db5a620c62ffbb07883571b5ede2336fb862cde6378e623eda12c6ade18b449516",
                "e2c269d8016cc7ad805bf7879b48b43b59835f6b34ea3739b946c340b536f2d36ac79911",
                "21acf7bc0c8a07fb0000"
            ),
        ),
    ] {
        let mut bytes: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let decode = |heap: &mut r_core::heap::Heap, names: &mut SymbolInterner, bytes: &[u8]| {
            record_envelope(bytes, mode).unwrap().decode(
                heap,
                names,
                ValueId::EMPTY_ENV,
                Some(gnuser::PersistentRestore::Lookup(&resolver)),
            )
        };
        calls.set(0);
        let before = heap.live_count();
        for cut in [1, bytes.len() / 2] {
            assert!(
                decode(&mut heap, &mut names, &bytes[..bytes.len() - cut]).is_err(),
                "mode {mode}, cut {cut}"
            );
        }
        let size = u32::from_be_bytes(bytes[..4].try_into().unwrap());
        for bad in [0, size - 1, size + 1, u32::MAX] {
            bytes[..4].copy_from_slice(&bad.to_be_bytes());
            assert!(decode(&mut heap, &mut names, &bytes).is_err());
        }
        assert_eq!(calls.get(), 0);
        assert_eq!(heap.live_count(), before);
        bytes[..4].copy_from_slice(&size.to_be_bytes());
        let (root, n) = decode(&mut heap, &mut names, &bytes).unwrap().unwrap();
        assert_eq!(n, size as usize);
        assert_eq!(calls.get(), 1);
        let Some(RObject::List(items)) = heap.object(root) else {
            panic!("expected a list")
        };
        assert_eq!(items[0], marker);
        assert!(
            matches!(heap.object(items[1]),Some(RObject::Raw(bytes)) if bytes.len()==16_385 && bytes.iter().all(|&b|b==0))
        );
    }
    assert!(record_envelope(&[0, 0, 0, 1, b'Z', 0], 2).is_none());
    assert!(record_envelope(&[0, 0, 0, 1, b'?', 0], 3).is_none());
    assert!(record_envelope(&[0, 0, 0, 1, b'0'], 3).is_none());
}

#[test]
fn written_records_use_the_reader_compression_envelopes() {
    let payload = b"X\nwriter-payload-with-repetition repetition repetition";
    for compressed in 0..=3 {
        let record = compress_database_record(payload, compressed).expect("compress record");
        assert_eq!(
            decompress_record(&record, compressed).as_deref(),
            Some(payload.as_slice()),
            "compression generation {compressed}"
        );
    }
    assert!(compress_database_record(payload, 4).is_err());
}

fn global_binding(session: &mut crate::session::Session, name: &str) -> ValueId {
    let sym = session.interner.intern_symbol(name);
    env::lookup_in_frame(&session.heap, session.global_env, sym)
        .unwrap_or_else(|| panic!("missing global binding '{name}'"))
        .value
}

#[test]
fn written_database_roundtrips_persistent_cycles_promises_and_srcrefs_through_reader() {
    let mut session = crate::session::Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
shared_env <- new.env(parent=globalenv())
shared_env$mul <- 21L
make_pair <- function(x) x * mul
environment(make_pair) <- shared_env
cycle_a <- new.env(parent=emptyenv())
cycle_b <- new.env(parent=emptyenv())
cycle_a$peer <- cycle_b
cycle_b$peer <- cycle_a
attr_carrier <- structure(1, meta=shared_env)
answer <- 42L
delayedAssign("later", 40 + 2)
parsed <- parse(text="a <- 1\na", keep.source=TRUE)
"#,
        )
        .expect("writer fixture evaluates");
    let names = [
        "answer",
        "make_pair",
        "shared_env",
        "cycle_a",
        "attr_carrier",
        "later",
        "parsed",
    ];
    let mut variables: Vec<(String, ValueId)> = Vec::new();
    for name in names {
        let value = global_binding(&mut session, name);
        variables.push((name.to_string(), value));
    }
    let archive = write_database(&mut session.heap, &mut session.interner, &variables, 1)
        .expect("write lazy database");
    assert_eq!(archive.variables.len(), variables.len());
    assert!(archive.references.len() >= 4, "{:?}", archive.references);
    assert!(
        archive
            .references
            .iter()
            .any(|(_, reference)| matches!(reference, LazyReferenceKey::Split { lazy, .. } if lazy.contains_key("lines"))),
        "srcfile lines must split into lazyKeys: {:?}",
        archive.references
    );
    for (_, (offset, length)) in &archive.variables {
        assert!(
            usize::try_from(*offset + *length).expect("range") <= archive.rdb.len(),
            "variable range inside rdb"
        );
    }

    let root = std::env::temp_dir().join(format!(
        "rport-lazyload-writer-unit-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).expect("temporary directory");
    let filebase = root.join("probe").to_string_lossy().to_string();
    store_database(&mut session.heap, &filebase, &archive).expect("store archive");
    let namespace = env::new_environment(&mut session.heap, ValueId::EMPTY_ENV);
    attach_database(
        &mut session.heap,
        &mut session.interner,
        "writeprobe",
        namespace,
        &filebase,
    )
    .expect("attach written database");

    let loaded_closure = load_database_variable_result(
        &mut session.heap,
        &mut session.interner,
        "writeprobe",
        "make_pair",
    )
    .expect("load closure");
    let loaded_shared = load_database_variable_result(
        &mut session.heap,
        &mut session.interner,
        "writeprobe",
        "shared_env",
    )
    .expect("load shared environment");
    let Some(RObject::Closure {
        env: closure_env, ..
    }) = session.heap.object(loaded_closure)
    else {
        panic!("make_pair did not decode as a closure");
    };
    assert_eq!(
        *closure_env, loaded_shared,
        "cross-record environment identity"
    );

    let cycle = load_database_variable_result(
        &mut session.heap,
        &mut session.interner,
        "writeprobe",
        "cycle_a",
    )
    .expect("load cyclic environment");
    let peer_sym = session.interner.intern_symbol("peer");
    let peer = env::lookup_in_frame(&session.heap, cycle, peer_sym)
        .expect("cycle peer")
        .value;
    let peer_peer = env::lookup_in_frame(&session.heap, peer, peer_sym)
        .expect("cycle peer inverse")
        .value;
    assert_eq!(peer_peer, cycle, "cyclic environment identity closes");

    let carrier = load_database_variable_result(
        &mut session.heap,
        &mut session.interner,
        "writeprobe",
        "attr_carrier",
    )
    .expect("load attribute carrier");
    assert_eq!(
        r_core::attrib::get_attrib(&session.heap, &session.interner, carrier, "meta"),
        Some(loaded_shared),
        "environment attributes use the same persistent identity"
    );

    let later = load_database_variable_result(
        &mut session.heap,
        &mut session.interner,
        "writeprobe",
        "later",
    )
    .expect("load serialized promise");
    assert!(
        matches!(session.heap.object(later), Some(RObject::Real(values)) if values == &vec![42.0]),
        "serialized promise force result"
    );

    let parsed = load_database_variable_result(
        &mut session.heap,
        &mut session.interner,
        "writeprobe",
        "parsed",
    )
    .expect("load parsed expression");
    let srcfile = r_core::attrib::get_attrib(&session.heap, &session.interner, parsed, "srcfile")
        .expect("srcfile attribute");
    assert!(matches!(
        session.heap.object(srcfile),
        Some(RObject::Environment { .. })
    ));
    let lines_sym = session.interner.intern_symbol("lines");
    let lines = env::lookup_in_frame(&session.heap, srcfile, lines_sym)
        .expect("split lines binding")
        .value;
    assert!(
        matches!(session.heap.object(lines), Some(RObject::Promise { .. })),
        "split srcfile lines stay lazy"
    );
    let lines = force_if_promise(&mut session.heap, &mut session.interner, lines)
        .expect("force split lines");
    assert!(matches!(
        session.heap.object(lines),
        Some(RObject::String(items)) if items.len() == 2
    ));

    let loaded_sym = session.interner.intern_symbol("loaded_make_pair");
    env::define(
        &mut session.heap,
        session.global_env,
        loaded_sym,
        loaded_closure,
    )
    .expect("install loaded closure");
    session
        .eval_script("invisible(gc()); stopifnot(loaded_make_pair(2) == 42)")
        .expect("loaded closure evaluates");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn lazy_record_compression_lattice_covers_zlib_bzip2_lzma2_and_stored_fallbacks() {
    let payload = b"X\nserialized-payload-with-repetition repetition repetition";
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(payload).expect("zlib write");
    let zlib = encoder.finish().expect("zlib finish");
    let mut zrecord = (payload.len() as u32).to_be_bytes().to_vec();
    zrecord.extend_from_slice(&zlib);
    assert_eq!(
        decompress_record(&zrecord, 1).as_deref(),
        Some(payload.as_slice())
    );
    // Type 2/3 share the five-byte length+codec envelope.
    let mut bz = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::new(9));
    bz.write_all(payload).expect("bzip2 write");
    let bz = bz.finish().expect("bzip2 finish");
    assert_eq!(
        decompress_record(&enveloped(payload, b'2', &bz), 2).as_deref(),
        Some(payload.as_slice())
    );

    let mut lzma =
        lzma_rust2::Lzma2Writer::new(Vec::new(), lzma_rust2::Lzma2Options::with_preset(6));
    lzma.write_all(payload).expect("lzma2 write");
    let lzma = lzma.finish().expect("lzma2 finish");
    assert_eq!(
        decompress_record(&enveloped(payload, b'Z', &lzma), 3).as_deref(),
        Some(payload.as_slice())
    );

    for (tag, bytes) in [
        (b'1', &zlib[..]),
        (b'2', &bz),
        (b'Z', &lzma),
        (b'0', payload),
    ] {
        let mut record = enveloped(payload, tag, bytes);
        for size in [0, payload.len() as u32 - 1, u32::MAX] {
            record[..4].copy_from_slice(&size.to_be_bytes());
            assert!(decompress_record(&record, 3).is_none());
        }
    }

    // Compression writers may decline expansion and store plaintext after
    // a type-zero marker in both the bzip2 and xz compression generations.
    for compressed in [2, 3] {
        assert_eq!(
            decompress_record(&enveloped(payload, b'0', payload), compressed).as_deref(),
            Some(payload.as_slice())
        );
    }
}

#[test]
fn installed_package_reader_admits_compressed_records_before_allocation_and_recovers() {
    let mut session = crate::session::Session::try_new().expect("initialize session");
    vfile::enable_browser_files(&mut session.heap);
    vfile::browser_create_dir(&mut session.heap, "/pkg/R", true).expect("create /pkg/R");
    // Build an incompressible raw payload so the compressed .rdb record
    // itself is large enough to exceed a tight session memory cap.
    let mut raw = Vec::with_capacity(64 * 1024);
    let mut state: u32 = 0x1234_5678;
    for _ in 0..(64 * 1024) {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        raw.push((state >> 24) as u8);
    }
    let big = session.heap.alloc(RObject::Raw(raw));
    let archive = write_database(
        &mut session.heap,
        &mut session.interner,
        &[("big_blob".to_string(), big)],
        3,
    )
    .expect("write db");
    assert!(
        archive.rdb.len() > 32 * 1024,
        "compressed record must be large enough to test pre-read admission"
    );
    store_database(&mut session.heap, "/pkg/R/budgetpkg", &archive).expect("store db");

    let namespace = env::new_environment(&mut session.heap, ValueId::EMPTY_ENV);
    attach_database(
        &mut session.heap,
        &mut session.interner,
        "budgetpkg",
        namespace,
        "/pkg/R/budgetpkg",
    )
    .expect("attach db");

    let baseline = session.heap.payload_bytes();
    session.heap.limits.memory_cap_bytes = Some(baseline + 4096);
    let err = load_database_variable_result(
        &mut session.heap,
        &mut session.interner,
        "budgetpkg",
        "big_blob",
    )
    .expect_err("oversize compressed record must be rejected before allocation");
    assert!(
        err.contains("memory limit exceeded"),
        "unexpected err: {err}"
    );
    assert!(
        !session.heap.limits.memory_cap_tripped,
        "pre-read budget denial must not trip sticky allocation flag"
    );

    session.heap.limits.memory_cap_bytes = Some(baseline + 8 * 1024 * 1024);
    let loaded = load_database_variable_result(
        &mut session.heap,
        &mut session.interner,
        "budgetpkg",
        "big_blob",
    )
    .expect("same database recovers once budget is raised");
    assert!(matches!(
        session.heap.object(loaded),
        Some(RObject::Raw(bytes)) if bytes.len() == 64 * 1024
    ));
}

#[test]
fn failed_shared_environment_decode_does_not_mark_reference_materialized() {
    let mut session = crate::session::Session::try_new().expect("initialize session");
    vfile::enable_browser_files(&mut session.heap);
    vfile::browser_create_dir(&mut session.heap, "/pkg/R", true).expect("create /pkg/R");
    session
        .eval_script(
            r#"
            src <- new.env(parent = emptyenv())
            shared <- new.env(parent = emptyenv())
            # Put a large incompressible vector inside the shared env so
            # decoding the reference itself exceeds a tight memory cap.
            shared$secret <- 42L
            shared$payload <- as.raw(((seq_len(40000L) * 1103515245L + 12345L) %% 256L))
            src$holder <- shared
            src$reader <- local({
                e <- shared
                function() e$secret
            })
            "#,
        )
        .expect("prepare shared-env source");
    let holder_sym = session.interner.intern_symbol("holder");
    let reader_sym = session.interner.intern_symbol("reader");
    let src_sym = session.interner.intern_symbol("src");
    let src = env::lookup_in_frame(&session.heap, session.global_env, src_sym)
        .expect("src env")
        .value;
    let holder_val = env::lookup_in_frame(&session.heap, src, holder_sym)
        .expect("holder")
        .value;
    let reader_val = env::lookup_in_frame(&session.heap, src, reader_sym)
        .expect("reader")
        .value;
    let archive = write_database(
        &mut session.heap,
        &mut session.interner,
        &[
            ("holder".to_string(), holder_val),
            ("reader".to_string(), reader_val),
        ],
        3,
    )
    .expect("write db");
    assert!(
        !archive.references.is_empty(),
        "database must emit at least one persistent shared environment reference"
    );
    store_database(&mut session.heap, "/pkg/R/refpkg", &archive).expect("store db");

    let namespace = env::new_environment(&mut session.heap, ValueId::EMPTY_ENV);
    attach_database(
        &mut session.heap,
        &mut session.interner,
        "refpkg",
        namespace,
        "/pkg/R/refpkg",
    )
    .expect("attach db");

    // Reject while decoding the shared environment reference record: the
    // small holder record decodes, then ensure_database_reference_materialized
    // hits the cap while decoding the large shared environment record.
    let baseline = session.heap.payload_bytes();
    session.heap.limits.memory_cap_bytes = Some(baseline + 1024);
    let err =
        load_database_variable_result(&mut session.heap, &mut session.interner, "refpkg", "holder")
            .expect_err("shared env decode must fail under tight budget");
    assert!(
        err.contains("memory limit exceeded"),
        "unexpected err: {err}"
    );

    let materialized_after_fail = session
        .heap
        .packages
        .namespace_runtime
        .get("refpkg")
        .and_then(|rt| rt.lazy_databases.first())
        .map(|db| db.materialized_references.len())
        .unwrap_or(usize::MAX);
    assert_eq!(
        materialized_after_fail, 0,
        "failed decode must not mark shared environment as materialized"
    );

    // Raise budget and retry: the shared environment must now materialize
    // with its bindings intact.
    session.heap.limits.memory_cap_bytes = Some(baseline + 8 * 1024 * 1024);
    let holder =
        load_database_variable_result(&mut session.heap, &mut session.interner, "refpkg", "holder")
            .expect("retry succeeds once budget allows decoding shared env");
    let secret_sym = session.interner.intern_symbol("secret");
    let secret = env::lookup_in_frame(&session.heap, holder, secret_sym)
        .expect("shared environment binding must be populated on retry")
        .value;
    assert!(matches!(
        session.heap.object(secret),
        Some(RObject::Integer(vals)) if vals == &vec![42]
    ));
}

#[test]
fn install_namespace_database_retains_freshly_created_lazydata_environment() {
    let mut session = crate::session::Session::try_new().expect("initialize session");
    vfile::enable_browser_files(&mut session.heap);
    vfile::browser_create_dir(&mut session.heap, "/lib/freshld/R", true).expect("create R dir");
    vfile::browser_create_dir(&mut session.heap, "/lib/freshld/data", true)
        .expect("create data dir");
    session
        .eval_script(
            r#"
            code_src <- new.env(parent = emptyenv())
            meta <- new.env(parent = emptyenv())
            exps <- new.env(parent = emptyenv())
            exps$greet <- "greet"
            meta$exports <- exps
            # Deliberately omit meta$lazydata so install_namespace_database
            # must create a fresh lazydata environment when data/Rdata exists.
            code_src$.__NAMESPACE__. <- meta
            code_src$greet <- function() "hi"

            data_src <- new.env(parent = emptyenv())
            data_src$fresh_dataset <- c(7L, 8L, 9L)
            "#,
        )
        .expect("prepare code and lazydata envs");
    let code_sym = session.interner.intern_symbol("code_src");
    let code_src = env::lookup_in_frame(&session.heap, session.global_env, code_sym)
        .expect("code_src")
        .value;
    let meta_sym = session.interner.intern_symbol(".__NAMESPACE__.");
    let greet_sym = session.interner.intern_symbol("greet");
    let meta_val = env::lookup_in_frame(&session.heap, code_src, meta_sym)
        .expect(".__NAMESPACE__.")
        .value;
    let greet_val = env::lookup_in_frame(&session.heap, code_src, greet_sym)
        .expect("greet")
        .value;
    let data_sym = session.interner.intern_symbol("data_src");
    let data_src = env::lookup_in_frame(&session.heap, session.global_env, data_sym)
        .expect("data_src")
        .value;
    let ds_sym = session.interner.intern_symbol("fresh_dataset");
    let ds_val = env::lookup_in_frame(&session.heap, data_src, ds_sym)
        .expect("fresh_dataset")
        .value;

    let code_db = write_database(
        &mut session.heap,
        &mut session.interner,
        &[
            (".__NAMESPACE__.".to_string(), meta_val),
            ("greet".to_string(), greet_val),
        ],
        1,
    )
    .expect("code db");
    let data_db = write_database(
        &mut session.heap,
        &mut session.interner,
        &[("fresh_dataset".to_string(), ds_val)],
        1,
    )
    .expect("data db");
    store_database(&mut session.heap, "/lib/freshld/R/freshld", &code_db).expect("store code db");
    store_database(&mut session.heap, "/lib/freshld/data/Rdata", &data_db).expect("store data db");
    vfile::write_file(
        &mut session.heap,
        "/lib/freshld/DESCRIPTION",
        b"Package: freshld\nVersion: 0.1.0\nLazyData: true\n",
    )
    .expect("write DESCRIPTION");
    vfile::write_file(
        &mut session.heap,
        "/lib/freshld/NAMESPACE",
        b"export(greet)\n",
    )
    .expect("write NAMESPACE");

    session
        .eval_script(
            r#"
            .libPaths("/lib")
            gctorture(TRUE)
            library(freshld)
            gctorture(FALSE)
            ld <- getNamespaceInfo("freshld", "lazydata")
            stopifnot(is.environment(ld))
            stopifnot(identical(freshld::fresh_dataset, c(7L, 8L, 9L)))
            stopifnot(identical(fresh_dataset, c(7L, 8L, 9L)))
            data(fresh_dataset, package = "freshld")
            stopifnot(identical(fresh_dataset, c(7L, 8L, 9L)))
            stopifnot(identical(greet(), "hi"))
            "#,
        )
        .expect("freshly created lazydata environment must survive and expose datasets");

    let runtime_ld = session
        .heap
        .packages
        .namespace_runtime
        .get("freshld")
        .and_then(|rt| rt.lazydata_env);
    assert!(
        runtime_ld.is_some(),
        "NamespaceRuntime::lazydata_env must retain the freshly created lazydata environment"
    );
}
