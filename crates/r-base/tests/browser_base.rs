#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn base_helpers_and_deparse_match_pinned_gnu_r() {
    let mut session = Session::new();
    let output = session
        .eval_script(include_str!("fixtures/browser-base.R"))
        .unwrap();
    assert_eq!(output, include_str!("fixtures/browser-base.out"));
}

#[test]
fn workspace_image_roundtrips_hidden_bindings_and_preserves_siblings() {
    let mut session = Session::new();
    r_core::vfile::enable_browser_files(&mut session.heap);
    let output = session
        .eval_script(
            r#"
x <- 42L
.hidden <- "saved"
writeLines("existing", "stateTmp")
save.image("state")
x <- 0L
.hidden <- NULL
invisible(load("state"))
stopifnot(x == 42L, identical(.hidden,"saved"))
stopifnot(identical(readLines("stateTmp"),"existing"), !file.exists("stateTmp1"))
stopifnot(file.rename("state","./state"),file.exists("state"))
stopifnot(!file.rename("state","missing/state"),file.exists("state"))
cat("OK\n")
"#,
        )
        .unwrap();
    assert_eq!(output, "OK\n");
}
