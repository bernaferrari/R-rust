#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn grep_denies_compiled_storage_without_reporting_no_match() {
    let mut session = Session::try_new().expect("initialize session");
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
    let mut session = Session::try_new().expect("initialize session");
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

#[test]
fn simultaneous_regex_inputs_and_outputs_share_the_heap_limit() {
    for expression in [
        "grep('a',many,value=TRUE,fixed=TRUE)",
        "grepl('a',many,fixed=TRUE)",
        "gregexpr('a',many,fixed=TRUE)",
        "regexec('a',many,fixed=TRUE)",
        "regexpr('z',wide,fixed=TRUE)",
    ] {
        let mut session = Session::try_new().expect("initialize session");
        session
            .eval_script("many <- rep('a',131072L);wide <- strrep('a',200000L);invisible(gc())")
            .unwrap();
        let cap = session.heap.payload_bytes() + 768 * 1024;
        session.heap.limits.memory_cap_bytes = Some(cap);
        let error = session.eval_script(expression).unwrap_err().to_string();
        assert!(
            error.contains("memory limit exceeded"),
            "{expression}: {error}"
        );
        assert!(!session.heap.limits.memory_cap_tripped);
        session.eval_script("invisible(gc()); stopifnot(identical(grep('a',c('x','a')),2L),identical(grepl('a','a'),TRUE))").unwrap();
        assert_eq!(session.heap.limits.memory_cap_bytes, Some(cap));
    }
}

#[test]
fn replacement_expansion_obeys_the_same_limit_across_engines_and_encodings() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script("subject <- strrep('a',512L); repl <- strrep('x',4096L); invisible(gc())")
        .unwrap();
    let cap = session.heap.payload_bytes() + 512 * 1024;
    session.heap.limits.memory_cap_bytes = Some(cap);
    for flags in [
        "fixed=TRUE",
        "fixed=FALSE",
        "perl=TRUE",
        "fixed=TRUE,useBytes=TRUE",
        "perl=TRUE,useBytes=TRUE",
        "useBytes=TRUE",
    ] {
        let expr = format!("gsub('a',repl,subject,{flags})");
        let error = session.eval_script(&expr).unwrap_err().to_string();
        assert!(error.contains("memory limit exceeded"), "{expr}: {error}");
        assert!(!session.heap.limits.memory_cap_tripped);
        session
            .eval_script(
                "invisible(gc());stopifnot(identical(gsub('a','z','aba',fixed=TRUE),'zbz'))",
            )
            .unwrap();
        assert_eq!(session.heap.limits.memory_cap_bytes, Some(cap));
    }
}

#[test]
fn perl_compilation_denial_does_not_become_a_warning_or_no_match() {
    let mut session = Session::try_new().expect("initialize session");
    session.eval_script(r#"long <- strrep('ab',5000L); expanded <- strrep('\\X',100L); subject <- strrep('a',8192L); invisible(gc())"#).unwrap();
    let cap = session.heap.payload_bytes() + 512 * 1024;
    session.heap.limits.memory_cap_bytes = Some(cap);
    for expression in [
        "grepl(long, 'a', perl=TRUE)",
        "regexpr(expanded,'x',perl=TRUE)",
        "suppressWarnings(grepl('(*LIMIT_MATCH=100000)(a)+',subject,perl=TRUE))",
    ] {
        let error = session.eval_script(expression).unwrap_err().to_string();
        assert!(
            error.contains("memory limit exceeded"),
            "{expression}: {error}"
        );
        assert!(!session.heap.limits.memory_cap_tripped);
        session
            .eval_script("invisible(gc());stopifnot(identical(grepl('(a)', 'a', perl=TRUE),TRUE))")
            .unwrap();
        assert_eq!(session.heap.limits.memory_cap_bytes, Some(cap));
    }
}

#[test]
fn raw_search_workspace_denial_is_recoverable_in_the_same_session() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script("rawSubject <- charToRaw(strrep('a',131072L)); invisible(gc())")
        .unwrap();
    let cap = session.heap.payload_bytes() + 512 * 1024;
    session.heap.limits.memory_cap_bytes = Some(cap);
    for expr in [
        "grepRaw('a',rawSubject,fixed=TRUE,all=TRUE)",
        "grepRaw('a',rawSubject,fixed=TRUE,all=TRUE,value=TRUE)",
        "grepRaw('a',rawSubject)",
    ] {
        let error = session.eval_script(expr).unwrap_err().to_string();
        assert!(error.contains("memory limit exceeded"), "{expr}: {error}");
        assert!(!session.heap.limits.memory_cap_tripped);
        session
            .eval_script(
                r#"
            invisible(gc())
            x <- charToRaw("baab")
            stopifnot(identical(grepRaw("a",x,fixed=TRUE,all=TRUE),2:3),
                      identical(grepRaw("a+",x,all=TRUE,value=TRUE,invert=TRUE),
                                list(charToRaw("b"),charToRaw("b"))),
                      identical(grepRaw("x",x,fixed=TRUE,all=TRUE,value=TRUE,invert=TRUE),x),
                      identical(grepRaw("x",x,all=TRUE,value=TRUE,invert=TRUE),list(x)))
        "#,
            )
            .unwrap();
        assert_eq!(session.heap.limits.memory_cap_bytes, Some(cap));
    }
}

#[test]
fn approximate_matcher_and_result_growth_share_the_session_cap() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script("x <- rep('a',131072L); pat <- strrep('a',8192L); invisible(gc())")
        .unwrap();
    let cap = session.heap.payload_bytes() + 512 * 1024;
    session.heap.limits.memory_cap_bytes = Some(cap);
    for expr in [
        "agrepl(pat,'a')",
        "agrep('a',x,0)",
        "agrep('a',x,0,value=TRUE)",
    ] {
        let error = session.eval_script(expr).unwrap_err().to_string();
        assert!(error.contains("memory limit exceeded"), "{expr}: {error}");
        assert!(!session.heap.limits.memory_cap_tripped);
        session.eval_script("invisible(gc());stopifnot(identical(agrep('a|b',c('a','x','b'),0,fixed=FALSE), c(1L,3L)))").unwrap();
        assert_eq!(session.heap.limits.memory_cap_bytes, Some(cap));
    }
}

#[test]
fn r_character_publication_is_admitted_at_heap_payload_width() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script("x <- rep('a',32768L); invisible(gc())")
        .unwrap();
    // The subject IDs, logical mask and selected IDs need 384 KiB,
    // but replacing the last buffer by an R string needs 512 KiB.
    let cap = session.heap.payload_bytes() + 448 * 1024;
    session.heap.limits.memory_cap_bytes = Some(cap);
    let error = session
        .eval_script("grep('a',x,fixed=TRUE,value=TRUE)")
        .unwrap_err()
        .to_string();
    assert!(error.contains("memory limit exceeded"), "{error}");
    assert!(!session.heap.limits.memory_cap_tripped);
    session
        .eval_script(
            "invisible(gc());stopifnot(identical(grep('a',c('a','b'),fixed=TRUE,value=TRUE),'a'))",
        )
        .unwrap();
    assert_eq!(session.heap.limits.memory_cap_bytes, Some(cap));
}
