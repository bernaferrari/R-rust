use r_base::session::Session;

#[test]
fn long_formula_labels_use_the_maximum_cutoff_and_keep_newlines() {
    let output = Session::try_new().expect("initialize session").eval_script(r#"
form <- cbind(log(inflowd1),log(inflowd2),log(inflowd3),
    log(inflowd4),log(inflowd5),log(inflowd6)) ~ precip*I(Tmax^2)
result <- terms(form)
stopifnot(identical(rownames(attr(result,"factors"))[1L], "cbind(log(inflowd1), log(inflowd2), log(inflowd3), log(inflowd4), log(inflowd5), log(inflowd6))"))
for (n in c(10L,50L,100L)) {
    items <- lapply(seq_len(n),function(i) as.name(sprintf("inflowd%03d", i)))
    x <- as.call(c(list(as.name("cbind")),items))
    f <- as.formula(call("~",as.name("y"),x))
    t <- terms(f)
    expected <- deparse1(x,collapse="\n")
    stopifnot(identical(rownames(attr(t,"factors")),c("y", expected)),
              identical(attr(t,"term.labels"),expected),
              identical(grepl("\n",expected,fixed=TRUE), n > 10L))
}
cat("ok\n")
"#).unwrap();
    assert_eq!(output, "ok\n");
}

#[test]
fn formula_errors_report_the_method_and_preserve_operator_order() {
    Session::try_new().expect("initialize session").eval_script(r#"
df <- data.frame(y=1:3,x=2:4,z=3:5,w=4:6,u=5:7)
names(df) <- c("y","x","z","z","x")
check <- function(expr, call, msg) {
    e <- tryCatch(expr, error=identity)
    stopifnot(inherits(e, "error"), identical(conditionCall(e), call),
              identical(conditionMessage(e), msg))
}
dup <- "duplicated name 'z' in data frame using '.'"
check(terms(y ~ ., data=df), quote(terms.formula(y ~ ., data=df)),dup)
check(terms(y ~ . + x^0, data=df), quote(terms.formula(y ~ . + x^0, data=df)),dup)
check(terms(y ~ x^0 + ., data=df), quote(terms.formula(y ~ x^0 + ., data=df)),"invalid power in formula")
stopifnot(identical(attr(terms(y ~ x, data=df),"term.labels"), "x"))
"#).unwrap();
}
