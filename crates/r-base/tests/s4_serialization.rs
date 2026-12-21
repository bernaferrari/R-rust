#![forbid(unsafe_code)]
use r_base::session::Session;
use r_core::{gnuser::decode_rds, object::RObject};
#[test]
fn plain_and_marked_public_roundtrips_match_gnu() {
    let output = Session::try_new()
        .expect("initialize session")
        .eval_script(include_str!(
            "../../r-runtime/tests/fixtures/s4-public-flags/roundtrip.R"
        ))
        .unwrap();
    assert_eq!(
        output,
        include_str!("../../r-runtime/tests/fixtures/s4-public-flags/roundtrip.out")
    );
}
#[test]
fn read_gnu_marked_values_in_both_versions() {
    let mut s = Session::try_new().expect("initialize session");
    for bytes in [
        include_bytes!("../../r-runtime/tests/fixtures/s4-public-flags/gnu-s4-v2.rds").as_slice(),
        include_bytes!("../../r-runtime/tests/fixtures/s4-public-flags/gnu-s4-v3.rds").as_slice(),
    ] {
        let (value, consumed) =
            decode_rds(&mut s.heap, &mut s.interner, bytes, s.global_env, &|_| None).unwrap();
        assert_eq!(consumed, bytes.len());
        assert!(!s.heap.get(value).unwrap().flags.s4());
        let Some(RObject::List(items)) = s.heap.object(value) else {
            panic!("expected GNU list")
        };
        assert_eq!(items.len(), 14);
        for (index, item) in items.iter().enumerate() {
            assert!(
                s.heap.get(*item).unwrap().flags.s4(),
                "missing marker on item {index}"
            );
        }
    }
}
#[test]
fn s4_is_a_header_bit_except_on_session_references() {
    Session::try_new().expect("initialize session").eval_script(r#"local({
for (version in c(2L,3L)) {
    header <- function(x) {
        bytes <- serialize(x,NULL,version=version)
        # XDR v3 prefixes the object with the length and native codeset.
        i <- if(version==2L) 15L else 19L + as.integer(bytes[18L])
        as.integer(bytes[i:(i+3L)])
    }
    stopifnot(identical(header(asS4(1L)),c(0L,1L,0L,13L)),
              identical(header(asS4(pairlist(a=1L))),c(0L,1L,4L,2L)),
              identical(header(asS4(function(x)x)),c(0L,1L,4L,3L)))
    s <- asS4(new.env(parent=emptyenv()))
    s$self <- s
    z <- unserialize(serialize(list(s,s,globalenv(),baseenv(),emptyenv()),NULL,version=version))
    stopifnot(isS4(s),!isS4(z[[1L]]),identical(z[[1L]],z[[2L]]),identical(z[[1L]]$self,z[[1L]]),
              identical(z[[3L]],globalenv()),identical(z[[4L]],baseenv()),identical(z[[5L]],emptyenv()))
}
})"#).unwrap();
}
