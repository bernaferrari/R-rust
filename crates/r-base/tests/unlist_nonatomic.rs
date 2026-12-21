#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn unlist_preserves_nonvector_leaves_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"f <- function(x) x
for(rec in c(TRUE,FALSE)) {
  y <- unlist(list(list(f)), rec)
  cat(rec, length(y), typeof(y), typeof(y[[1]]), '\n')
}
"#,
        )
        .expect("unlist non-vector leaves");
    assert_eq!(output, "TRUE 1 list closure \nFALSE 1 list closure \n");
}
