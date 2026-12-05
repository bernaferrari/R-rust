#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn recall_reinvokes_the_calling_closure_with_new_arguments() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"f <- function(n) if(n <= 0) 0 else 1 + Recall(n - 1)
cat('recall|', f(3), '|\n', sep='')
"#,
        )
        .expect("Recall recursion");
    assert_eq!(output, "recall|3|\n");
}
