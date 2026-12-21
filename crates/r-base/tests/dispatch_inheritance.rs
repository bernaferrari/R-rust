#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn startup_s4_classes_resolve_inherited_s3_methods_and_keep_calls() {
    let output = Session::try_new().expect("initialize session").eval_script(r#"
g <- setClass("zz",contains="expression")
stopifnot(identical(.class2(g),extends(class(g))),identical(names(as.list(g)), c("...", "")))
stopifnot(identical(unname(vapply(g, typeof, "")), c("symbol", "language")))
d1 <- data.frame(a=1:3, b=1:3, b.x=3:1)
d2 <- data.frame(a=1:3, b=4:6)
getCall <- function(expr) tryCatch(expr,warning=conditionCall)
stopifnot(identical(getCall(merge(d1, d2, by="a")),quote(merge.data.frame(d1, d2, by="a"))))
stopifnot(identical(getCall(merge(d1, d2, by="a", suffixes=c(".z",".z"))),quote(merge.data.frame(d1, d2, by="a", suffixes=c(".z",".z")))))
print(getCall(warning("after")))
cat("dispatch passed\n")
"#).unwrap();
    assert_eq!(
        output,
        "doTryCatch(return(expr), name, parentenv, handler)\ndispatch passed\n"
    );
}
