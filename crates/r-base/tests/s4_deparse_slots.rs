#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn nested_s4_deparse_uses_declared_slots_and_leaves_other_attributes_intact() {
    // The nested capture.output(str(...)) reaches 1.8 MiB before
    // the debug evaluator's unwind reserve. Give this fixture the
    // configured debug stack without changing any evaluation limits.
    let run = || {
        Session::try_new().expect("initialize session").eval_script(r##"
mixW <- setClass("mixW", contains = "numeric")
Summ <- setClass("Summ", representation(call = "language", wts = "mixW"))
S <- Summ(call = quote(foo(x)), wts = structure(mixW(pi), CA="sunny"))
stopifnot(identical(deparse(S), 'new("Summ", call = foo(x), wts = new("mixW", .Data = 3.14159265358979))'),
          identical(attr(S@wts,"CA"), "sunny"),
          grepl(r"(\$ CA: chr "sunny")", capture.output(str(S))[5]))
A <- setClass("A",slots=c(z="character",a="numeric"))
B <- setClass("B",contains="A",slots=c(w="logical"))
b <- B(z="z",a=3,w=TRUE)
attr(b, "auxiliary") <- new.env()
options(warn=2)
stopifnot(identical(deparse(b,control="all"), 'new("B", w = TRUE, z = "z", a = 3)'))
a <- mixW(1:3)
names(a) <- letters[1:3]
attr(a, "extra") <- new.env()
stopifnot(identical(deparse(a, control="all"), 'new("mixW", .Data = 1:3)'))
"##).unwrap();
    };
    if cfg!(debug_assertions) {
        std::thread::Builder::new()
            .stack_size(r_core::eval::DEFAULT_EVAL_STACK_BUDGET)
            .spawn(run)
            .unwrap()
            .join()
            .unwrap();
    } else {
        run();
    }
}

#[test]
fn positional_s3_language_payloads_warn_once_without_exposing_extra_data_attributes() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
mForm <- setClass("mForm", contains="formula")
mf <- mForm(~f(x))
check <- function(object, control, expected) {
    warnings <- character()
    text <- withCallingHandlers(deparse(object, control=control),
        warning=function(w) {
            warnings <<- c(warnings, conditionMessage(w))
            invokeRestart("muffleWarning")
        })
    stopifnot(identical(warnings, expected))
    text
}
warningText <- "deparse may be incomplete"
plain <- check(mf, "keepInteger", character())
stopifnot(identical(plain, 'new("mForm", .S3Class = "formula", ~f(x))'),
          identical(check(mf, "all", warningText), plain),
          identical(check(mf, "warnIncomplete", warningText), plain),
          identical(mf, eval(parse(text=plain))))
invisible(check(list(mf, mf), "all", warningText))
mList <- setClass("mList", contains="list")
ml <- mList(list(1L))
attr(ml, "extra") <- new.env()
invisible(check(ml, "all", character()))
"#,
        )
        .unwrap();
}
