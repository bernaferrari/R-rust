#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn args_returns_attributeless_null_bodied_closure_shell() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"default <- 1
z <- eval(bquote(function(y = .(default)) y))
zz <- function(y = 1) y
cat(identical(args(z), args(zz)), '\n')
az <- args(z)
cat(typeof(az), is.null(body(az)), length(attributes(az)), '\n')
cat(is.null(args(1)), '\n')
"#,
        )
        .expect("args closure probe");
    assert_eq!(output, "TRUE \nclosure TRUE 0 \nTRUE \n");
}
