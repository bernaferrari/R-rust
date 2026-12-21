#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn str_unclasses_self_recursive_list_alikes_before_descending() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#""[[.foo" <- function(x, i) x
x <- structure(list(2), class = "foo")
str(x)
"#,
        )
        .expect("str must not recurse through the classed [[ method forever");
    assert_eq!(output, "Class 'foo'  hidden list of 1\n $ : num 2\n");
}

#[test]
fn expressions_option_defaults_and_reconfigures_the_eval_ceiling() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"cat(getOption("expressions"), "\n")
h <- function(n) if (n == 0) 0 else h(n - 1)
options(expressions = 25)
cat(tryCatch({ h(1000); "no error" }, error = function(e) conditionMessage(e)), "\n")
cat(tryCatch(options(expressions = 24), error = function(e) conditionMessage(e)), "\n")
cat(getOption("expressions"), "\n")
options(expressions = 5000)
"#,
        )
        .expect("expressions option probe");
    assert_eq!(
        output,
        concat!(
            "5000 \n",
            "evaluation nested too deeply: infinite recursion / options(expressions=)? \n",
            "invalid 'expressions' parameter, allowed 25...500000 \n",
            "25 \n",
        )
    );
}

// Exercise the full closure chain on the default libtest stack.
#[test]
fn str_s4_formal_class_matches_gnu() {
    let output = Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
cn <- "integer or NULL"
setClassUnion(cn, members = c("integer", "NULL"))
setClass("c1", representation(x = "integer", code = cn))
nc <- new("c1", x = 1:2)
identical(
  capture.output(str(nc)),
  c(
    "Formal class 'c1' [package \".GlobalEnv\"] with 2 slots",
    "  ..@ x   : int [1:2] 1 2",
    "  ..@ code: NULL"
  )
)
"#,
        )
        .expect("capture.output(str()) on a formal class");
    assert_eq!(output, "[1] TRUE\n");
}
