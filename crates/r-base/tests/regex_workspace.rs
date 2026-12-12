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

#[test]
fn regexpr_admits_capture_rows_for_missing_and_nonmatching_subjects() {
    let mut session = Session::new();
    session.eval_script("pat <- paste0(strrep('(a)',64L),'z'); absent <- rep(NA_character_,2048L); miss <- rep('b',2048L)").unwrap();
    for expr in [
        "regexpr(pat, absent, perl=TRUE)",
        "regexpr(pat, miss, perl=TRUE)",
    ] {
        session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 512 * 1024);
        let err = session.eval_script(expr).unwrap_err();
        assert!(err.to_string().contains("memory limit exceeded"), "{err}");
        assert!(!session.heap.limits.memory_cap_tripped);
        session.heap.limits.memory_cap_bytes = None;
        session
            .eval_script(
                r#"
            invisible(gc())
            m <- regexpr(pat, c(NA_character_, 'b', paste0(strrep('a',64L),'z')), perl=TRUE)
            stopifnot(identical(dim(attr(m,'capture.start')),c(3L,64L)),
                      identical(attr(m,'capture.start')[,1],c(NA_integer_,-1L,1L)))
        "#,
            )
            .unwrap();
    }
}
