//! Serialize/save/load round-trips under collection pressure.
//!
//! This test began as GC-torture evidence for the retired arena world's
//! `with_arena` reentrancy discipline under Miri. The pure world forbids
//! unsafe code and collects only at top-level expression boundaries —
//! `gctorture` stores its flag exactly as GNU but drives no additional
//! collections — so the living contract is behavioral: serialized state
//! must round-trip byte-exactly across explicitly forced boundary
//! collections, and nested `on.exit` closures must survive a collection
//! requested mid-evaluation.

use r_runtime::host::RValue;
use r_runtime::host::pure_session::PureSession;

fn eval_script(session: &mut PureSession, code: &str) -> String {
    let result = session.eval(code);
    assert!(
        !matches!(result.typed, RValue::Error(_)),
        "{}",
        result.output
    );
    result.output
}

/// The round-trip with an explicit `gc()` forcing a boundary collection at
/// every fragile seam: after saving (the serialized representation must be
/// complete before the original dies), after dropping the original (the
/// file must own the payload now), and after reloading (the reloaded value
/// is live across later collections).
#[test]
fn serialize_roundtrip_survives_collection_pressure() {
    let mut session = PureSession::try_new().expect("initialize session");
    let out = eval_script(
        &mut session,
        r#"
e <- expression(1L, "x", 1 + 2)
f <- tempfile()
save(list = "e", file = f, ascii = TRUE)
gc()
rm(e)
gc()
loaded <- load(f, envir = globalenv())
gc()
cat(loaded, "|", length(e), "|", typeof(e[[3]]), "\n")
"#,
    );
    assert!(
        out.contains("e | 3 | language"),
        "round-trip output wrong: {out}"
    );
}

/// The binary (non-ascii) save format round-trips the same payload, and
/// the raw `serialize`/`unserialize` pair reproduces a mixed list exactly.
#[test]
fn binary_save_and_raw_serialize_roundtrip() {
    let mut session = PureSession::try_new().expect("initialize session");
    let out = eval_script(
        &mut session,
        r#"
e <- expression(1L, "x", 1 + 2)
f <- tempfile()
save(list = "e", file = f)
rm(e)
gc()
loaded <- load(f, envir = globalenv())
cat(loaded, "|", length(e), "|", typeof(e[[3]]), "\n")
x <- list(a = 1:3, b = "hello", c = TRUE)
back <- unserialize(serialize(x, NULL))
cat("raw-identical:", identical(x, back), "\n")
"#,
    );
    assert!(out.contains("e | 3 | language"), "binary round-trip: {out}");
    assert!(out.contains("raw-identical: TRUE"), "raw round-trip: {out}");
}

#[test]
fn nested_closures_on_exit_survive_collection() {
    let mut session = PureSession::try_new().expect("initialize session");
    let out = eval_script(
        &mut session,
        "f <- function() { on.exit(cat('outer')); g <- function() { on.exit(cat('inner')); gc(); 7L }; g() }; cat(f())",
    );
    assert!(out.contains("innerouter7"), "{out}");
}
