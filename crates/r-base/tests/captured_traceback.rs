#![forbid(unsafe_code)]
use r_base::session::Session;
#[test]
fn caught_errors_keep_stop_and_omit_unentered_closures() {
    let full = Session::try_new().expect("initialize session").eval_full(
        r#"
options(catch.script.errors=TRUE)
f <- function() stop("bad")
f()
print(.traceback())
g <- function() stop("silent",call.=FALSE)
g()
print(.traceback())
stop("bad")
print(.traceback())
h <- function() f(1)
h()
print(.traceback())
"#,
    );
    assert!(full.error.is_none());
    assert_eq!(
        full.output,
        r#"Error in f() : bad
[[1]]
[1] "stop(\"bad\")"

[[2]]
[1] "f()"

Error: silent
[[1]]
[1] "stop(\"silent\", call. = FALSE)"

[[2]]
[1] "g()"

Error: bad
[[1]]
[1] "stop(\"bad\")"

Error in f(1) : unused argument (1)
Calls: h
[[1]]
[1] "h()"

"#
    );
}
#[test]
fn unused_arguments_preserve_names_and_simple_deparse() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
f <- function() {}
message <- tryCatch(do.call(f, list(`x y`=42L, z=NA_integer_)),error=conditionMessage)
stopifnot(identical(message, "unused arguments (`x y` = 42, z = NA)"))
"#,
        )
        .unwrap();
}
