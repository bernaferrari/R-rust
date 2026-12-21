//! Generate the browser overlay from the same RBG1 records the runtime loads.
//! Run natively so the input always comes from the full tools database.
use flate2::{
    Compression,
    write::{GzEncoder, ZlibEncoder},
};
use r_base::{
    packages::{asset_for_package, decode_index_inventory, inflate_outer_gzip},
    session::Session,
};
use r_core::{id::ValueId, object::RObject, rbg1};
use sha2::{Digest, Sha256};
use std::{fmt::Write as _, fs, io::Write, path::Path};

const OMIT: [&str; 6] = [
    ".check_packages",
    ".install_packages",
    ".build_packages",
    ".check_package_CRAN_incoming",
    "format.check_package_CRAN_incoming",
    "check_packages_in_dir",
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let database = include_bytes!("../src/assets/packages/tools/tools.rdb");
    let tools = asset_for_package("tools").ok_or("missing tools package")?;
    let mut session = Session::try_new()?;
    let function = session
        .eval_value(
            r#"function(...) stop("This package maintenance function requires R.rs Extended in the browser.", call. = FALSE)"#,
        )
        .map_err(|e| format!("{e:?}"))?;
    let Session { heap, interner, .. } = &mut session;
    let Some(RObject::Closure { env, .. }) = heap.object_mut(function) else {
        return Err("expected refusal closure".into());
    };
    *env = ValueId::BASE_ENV;
    let frame = rbg1::encode_rds(heap, interner, function);
    let mut encoder = ZlibEncoder::new(
        (frame.len() as u32).to_be_bytes().to_vec(),
        Compression::best(),
    );
    encoder.write_all(&frame)?;
    let stub = encoder.finish()?;

    let (variables, references, _) =
        decode_index_inventory(heap, interner, tools.index, ValueId::NIL)
            .ok_or("decode index inventory")?;
    let mut ranges = OMIT.map(|name| variables[name]);
    ranges.sort_unstable();
    let mut packed = Vec::new();
    let mut cursor = 0;
    let mut spans = String::new();
    for (offset, size) in ranges {
        packed.extend_from_slice(&database[cursor..offset as usize]);
        cursor = (offset + size) as usize;
        let _ = writeln!(spans, "{offset} {cursor}");
    }
    packed.extend_from_slice(&database[cursor..]);
    let stub_offset = packed.len();
    packed.extend_from_slice(&stub);

    let index = rbg1::decode_rds(
        heap,
        interner,
        &inflate_outer_gzip(tools.index).ok_or("inflate tools index")?,
        ValueId::NIL,
    )
    .ok_or("decode tools index")?;
    let Some(RObject::List(fields)) = heap.object(index).cloned() else {
        return Err("invalid tools index".into());
    };
    for field in &fields[..2] {
        let Some(RObject::List(entries)) = heap.object(*field).cloned() else {
            return Err("invalid inventory".into());
        };
        for entry in entries {
            let Some(RObject::Integer(pair)) = heap.object_mut(entry) else {
                return Err("invalid offset".into());
            };
            let key = (pair[0] as u32, pair[1] as u32);
            if ranges.contains(&key) {
                pair[0] = stub_offset as i32;
                pair[1] = stub.len() as i32;
            } else {
                for &(start, size) in &ranges {
                    if start < key.0 {
                        pair[0] -= size as i32;
                    }
                }
            }
        }
    }
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(&rbg1::encode_rds(heap, interner, index))?;
    let index = encoder.finish()?;
    let (new_vars, new_refs, _) = decode_index_inventory(heap, interner, &index, ValueId::NIL)
        .ok_or("decode packed index inventory")?;
    for (old, new) in [(&variables, &new_vars), (&references, &new_refs)] {
        assert_eq!(old.len(), new.len());
        for (name, &(start, size)) in old {
            let (offset, len) = new[name];
            let expected = if OMIT.contains(&name.as_str()) {
                &stub[..]
            } else {
                &database[start as usize..(start + size) as usize]
            };
            assert_eq!(
                &packed[offset as usize..(offset + len) as usize],
                expected,
                "{name}"
            );
        }
    }
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/assets/packages/tools/browser-analysis");
    fs::create_dir_all(&dir)?;
    let hash = Sha256::new()
        .chain_update(tools.index)
        .chain_update(database)
        .chain_update(&index)
        .chain_update(&packed)
        .finalize();
    let mut digest = String::new();
    for byte in hash {
        let _ = write!(digest, "{byte:02x}");
    }
    fs::write(dir.join("ranges.txt"), format!("{digest}\n{spans}"))?;
    fs::write(dir.join("index.rds"), index)?;
    fs::write(dir.join("refusal.rdb"), stub)?;
    println!(
        "Verified {} retained records and six refusals, saved {} bytes",
        variables.len() + references.len() - 6,
        database.len() - packed.len()
    );
    Ok(())
}
