#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn literal_expansion_obeys_the_owner_before_allocating_output() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script("x <- list(as.raw(rep(c(0,216,0,0),512L))); replacement <- strrep('x',4096L)")
        .unwrap();
    session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 120000);
    for raw in ["TRUE", "FALSE"] {
        let err = session
            .eval_script(&format!(
                "iconv(x,'UTF-32LE','UTF-16LE',sub=replacement,toRaw={raw})"
            ))
            .unwrap_err();
        assert!(err.to_string().contains("memory limit exceeded"), "{err}");
        assert!(!session.heap.limits.memory_cap_tripped);
    }
    session.eval_script("stopifnot(identical(iconv(x,'UTF-32LE','UTF-16LE',toRaw=TRUE),x),identical(iconv(x,'UTF-32LE','UTF-16LE',sub='',toRaw=TRUE),list(raw(0))))").unwrap();
}

#[test]
fn converted_character_content_counts_once_but_each_raw_vector_counts() {
    for raw in [false, true] {
        let mut session = Session::try_new().expect("initialize session");
        session
            .eval_script(
                r#"
distinct <- lapply(65:90, function(i) as.raw(c(i, 255L)))
same <- rep(distinct[1L], 26L)
replacement <- strrep("x", 16384L)
convert <- function(x, raw) iconv(x, "UTF-8", "UTF-8", sub=replacement, toRaw=raw)
"#,
            )
            .unwrap();
        // Eight 16 KiB raw vectors fit once. Twenty-six equal strings
        // also fit because they share their bytes. Distinct output
        // exceeds the allowance even though each element would fit.
        session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 192 * 1024);
        let (fits, exceeds) = if raw {
            (
                "stopifnot(length(convert(same[1:8], TRUE)) == 8L)",
                "convert(distinct, TRUE)",
            )
        } else {
            (
                "stopifnot(length(convert(same, FALSE)) == 26L)",
                "convert(distinct, FALSE)",
            )
        };
        session.eval_script(fits).unwrap();
        let err = session.eval_script(exceeds).unwrap_err();
        assert!(err.to_string().contains("memory limit exceeded"), "{err}");
        assert!(!session.heap.limits.memory_cap_tripped);
        session.heap.limits.memory_cap_bytes = None;
        assert_eq!(session.eval_script("1L").unwrap(), "[1] 1\n");
    }
}
