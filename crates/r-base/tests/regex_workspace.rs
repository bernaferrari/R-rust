#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn grep_denies_compiled_storage_without_reporting_no_match() {
    let mut session = Session::new();
    session.eval_script("pat <- strrep('ab',5000L)").unwrap();
    session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 512 * 1024);
    let err = session.eval_script("grepl(pat,'a')").unwrap_err();
    assert!(err.to_string().contains("memory limit exceeded"), "{err}");
    assert!(!session.heap.limits.memory_cap_tripped);
    session
        .eval_script(
            r#"
invisible(gc())
stopifnot(identical(grepl('^(a|b)+$',c('abba','aX')),c(TRUE,FALSE)),
          identical(grep('ab',c('ab','',NA),fixed=TRUE),1L))
"#,
        )
        .unwrap();
}
