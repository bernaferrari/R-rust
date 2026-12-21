#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn cstack_info_reports_recursive_usage_ordering() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"f <- function(depth) if(depth < 20) f(depth+1) else Cstack_info()
z <- f(0)
z10 <- f(10)
cat(paste(names(z), collapse='|'), '\n')
cat(z[2] > z10[2], z[4] > z10[4], z[3] == 1, z[1] >= z[2], '\n')
"#,
        )
        .expect("Cstack_info recursion probe");
    assert_eq!(
        output,
        "size|current|direction|eval_depth \nTRUE TRUE TRUE TRUE \n"
    );
}

#[test]
fn cstack_info_wrapper_and_internal_have_distinct_argument_rules() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
stopifnot(is.function(Cstack_info), !is.primitive(Cstack_info), is.null(formals(Cstack_info)),
          identical(body(Cstack_info), quote(.Internal(Cstack_info()))))
err <- function(expr) tryCatch(expr, error = conditionMessage)
stopifnot(identical(err(Cstack_info(stop("forced"))), 'unused argument (stop("forced"))'))
a <- Cstack_info()
b <- .Internal(Cstack_info())
stopifnot(a[[4L]] == b[[4L]] + 1L)
stopifnot(identical(err(.Internal(Cstack_info(1))),
                    "1 argument passed to .Internal(Cstack_info) which requires 0"),
          identical(err(.Internal(Cstack_info(1, 2))),
                    "2 arguments passed to .Internal(Cstack_info) which requires 0"),
          identical(err(.Internal(Cstack_info(stop("forced")))), "forced"))
"#,
        )
        .unwrap();
}
