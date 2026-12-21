#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn split_pressure_releases_subjects_delimiters_and_piece_ids() {
    for expr in [
        "strsplit(long, 'z')",
        "strsplit(long, '', fixed=TRUE)",
        "strsplit(long, 'a', fixed=TRUE)",
        "strsplit(long, 'a', perl=TRUE)",
        "strsplit(long, 'a', useBytes=TRUE)",
        "strsplit('abc', many, fixed=TRUE)",
        "strsplit('abc', programs, perl=TRUE)",
        "strsplit('abc', complex)",
    ] {
        let mut session = Session::try_new().expect("initialize session");
        session.eval_script("long <- strrep('a',120000L); many <- rep('x',50000L); programs <- rep('x',8L); complex <- strrep('(x)',3000L); invisible(gc())").unwrap();
        let cap = session.heap.payload_bytes() + 512 * 1024;
        session.heap.limits.memory_cap_bytes = Some(cap);
        let err = session.eval_script(expr).unwrap_err();
        assert!(
            err.to_string().contains("memory limit exceeded"),
            "{expr}: {err}"
        );
        assert!(!session.heap.limits.memory_cap_tripped);
        session
            .eval_script(
                r#"
            invisible(gc())
            stopifnot(identical(strsplit("a,b",","),list(c("a","b"))),
                      identical(strsplit("a,b",",",perl=TRUE),list(c("a","b"))))
        "#,
            )
            .unwrap();
        assert_eq!(session.heap.limits.memory_cap_bytes, Some(cap));
    }
}

#[test]
fn split_streams_recycled_unicode_and_preserves_empty_fields_and_names() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = r_core::locale::NativeEncoding::Utf8;
    session
        .eval_script(
            r#"
        x <- c(one=",\u00e9,,",two="a\u00e9b",three=NA_character_)
        for (f in c(TRUE,FALSE)) {
            y <- strsplit(x,c(",","\u00e9"),fixed=f)
            stopifnot(identical(names(y),names(x)),
                      identical(y[[1]],c("","\u00e9","")),
                      identical(y[[2]],c("a","b")),
                      identical(y[[3]],NA_character_))
        }
        stopifnot(identical(strsplit("a\u00e9","")[[1]],c("a","\u00e9")),
                  identical(strsplit("aa,bb,",",",perl=TRUE)[[1]],c("aa","bb")),
                  identical(strsplit("",",",fixed=TRUE)[[1]],character()))
    "#,
        )
        .unwrap();
}

#[test]
fn counting_fixed_fields_does_not_allocate_a_list_or_skip_user_code() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
        strings <- rep(c("a;;b;;c;;", "", ";;", NA_character_), 1024L)
        sep <- c(";;", "x")
        expected <- lengths(strsplit(strings,sep,fixed=TRUE),use.names=FALSE)
        invisible(gc())
    "#,
        )
        .unwrap();
    session.heap.reset_peak_live_count();
    let before = session.heap.peak_live_count();
    session
        .eval_script("actual <- lengths(strsplit(strings,sep,fixed=TRUE))")
        .unwrap();
    let added = session.heap.peak_live_count() - before;
    assert!(added < 1024, "created {added} slots for a field count");
    session
        .eval_script(
            r#"
        stopifnot(identical(expected, actual))
        v <- c(a="xxx",b="", c="y")
        stopifnot(identical(lengths(strsplit(v,"x",fixed=TRUE)),c(a=3L,b=0L,c=1L)))
        hits <- 0L
        invisible(lengths(strsplit({hits <<- hits+1L; strings},sep,fixed=TRUE)))
        stopifnot(hits == 1L)
        strsplit <- function(...) {hits <<- hits + 1L; list(1:3)}
        stopifnot(identical(lengths(strsplit(strings,sep,fixed=TRUE)),3L), hits == 2L)
    "#,
        )
        .unwrap();
}
