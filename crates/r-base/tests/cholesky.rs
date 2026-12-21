#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn lapack_internals_evaluate_and_root_all_arguments_before_arity_checks() {
    let output = Session::try_new().expect("initialize session").eval_script(r#"
visit <- character()
keep <- function(tag,x) {visit <<- c(visit,tag);invisible(gc()); invisible(x)}
r <- withVisible(.Internal(La_chol(keep("a",matrix(4)),keep("p",FALSE),keep("t",-1))))
s <- withVisible(.Internal(La_chol2inv(keep("r",r$value),keep("s",1))))
stopifnot(r$visible, s$visible, identical(r$value,matrix(2)), identical(s$value,matrix(.25)),
          identical(visit,c("a","p","t","r","s")))
err <- function(x) tryCatch(x,error=conditionMessage)
stopifnot(identical(err(.Internal(La_chol(matrix(4),FALSE))),
                    "2 arguments passed to .Internal(La_chol) which requires 3"),
          identical(err(.Internal(La_chol2inv(1,1,keep("extra",1)))),
                    "3 arguments passed to .Internal(La_chol2inv) which requires 2"),
          identical(visit,c("a","p","t","r","s","extra")),
          identical(err(.Internal(La_chol(1,FALSE,-1))),"'a' must be a numeric matrix"),
          identical(err(.Internal(La_chol(matrix(4),2L,-1))),"invalid 'pivot' value"),
          identical(err(chol2inv(2L)),"'a' must be a numeric matrix"),
          identical(err(chol2inv(matrix(4),0)),"'size' argument must be a positive integer"),
          identical(err(chol2inv(matrix(1:2),2)),"'size' cannot exceed ncol(x) = 1"),
          identical(err(chol2inv(matrix(1:2,1),2)),"'size' cannot exceed nrow(x) = 1"),
          identical(err(chol2inv(matrix(0))),"element (1, 1) is zero, so the inverse cannot be computed"))
"#).unwrap();
    assert_eq!(output, "");
}

#[test]
fn upper_factor_pivot_names_and_leading_inverse_match_lapack() {
    let output = Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
a <- matrix(c(4,999,999,2,5,999,0,3,9),3,dimnames=list(c("A","B","C"),c("X","Y","Z")))
attr(a,"extra") <- "retained"
b <- chol(a)
p <- chol(a,pivot=TRUE)
stopifnot(identical(attributes(b),attributes(a)),
          identical(attr(p,"extra"),"retained"),
          identical(rownames(p),rownames(a)),
          identical(colnames(p),c("Z","Y","X")),
          identical(colnames(a),c("X","Y","Z")),
          identical(attr(p,"pivot"),3:1),identical(attr(p,"rank"),3L),
          max(abs(as.vector(b)-c(2,0,0,1,2,0,0,1.5,sqrt(6.75)))) < 1e-12,
          max(abs(as.vector(p)-c(3,0,0,1,2,0,0,1,sqrt(3)))) < 1e-12,
          max(abs(chol2inv(p,2L)-matrix(c(5/36,-1/12,-1/12,1/4),2))) < 1e-12,
          identical(attr(chol(matrix(4),pivot=TRUE,tol=10),"rank"),1L),
          identical(chol2inv(c(2,3)),matrix(.25)),
          identical(chol(matrix("4")),matrix(2)))
"#,
        )
        .unwrap();
    assert_eq!(output, "");
}

#[test]
fn coercion_warnings_precede_invalid_size_and_pivot_errors() {
    let output = Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
z <- matrix(1+1i)
note <- function(w) {
    invisible(gc())
    cat(conditionMessage(w),"\n",sep="")
    print(conditionCall(w))
    invokeRestart("muffleWarning")
}
withCallingHandlers({
    print(tryCatch(chol2inv(matrix("bad"),2),error=conditionMessage))
    print(tryCatch(chol2inv(matrix(1),Inf),error=conditionMessage))
    print(tryCatch(chol(matrix(1),pivot="abc"),error=conditionMessage))
    print(chol2inv(z))
},warning=note)
"#,
        )
        .unwrap();
    assert_eq!(
        output,
        "NAs introduced by coercion\nchol2inv(matrix(\"bad\"), 2)\n[1] \"'size' cannot exceed ncol(x) = 1\"\nNAs introduced by coercion to integer range\nchol2inv(matrix(1), Inf)\n[1] \"'size' argument must be a positive integer\"\nNAs introduced by coercion\nchol.default(matrix(1), pivot = \"abc\")\n[1] \"invalid 'pivot' value\"\nimaginary parts discarded in coercion\nchol2inv(z)\n     [,1]\n[1,]    1\n"
    );
}

#[test]
fn nested_pivot_handlers_and_errors_retain_the_original_method_calls() {
    let output = Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
library(stats)
x <- matrix(c(1,2,2,4),2)
seen <- list()
note <- function(w) {
    invisible(gc())
    seen[[length(seen)+1L]] <<- conditionCall(w)
    cat(conditionMessage(w),"\n")
    invokeRestart("muffleWarning")
}
outer <- function(w) {
    invisible(gc())
    seen[[length(seen)+1L]] <<- conditionCall(w)
    invisible(withCallingHandlers(chol(matrix(0),pivot=TRUE),warning=note))
    invokeRestart("muffleWarning")
}
answer <- withCallingHandlers(chol(x,pivot=TRUE),warning=outer)
print(seen[[1]])
print(seen[[2]])
print(attr(answer,"rank"))
print(attr(answer,"pivot"))
print(tryCatch(chol(x),error=conditionCall))
print(tryCatch(chol.default(x),error=conditionCall))
print(tryCatch(chol2inv(matrix(0)),error=conditionCall))
print(tryCatch(chol(x,pivot=TRUE),warning=conditionCall))
"#,
        )
        .unwrap();
    assert_eq!(
        output,
        "the matrix is either rank-deficient or not positive definite \nchol.default(x, pivot = TRUE)\nchol.default(matrix(0), pivot = TRUE)\n[1] 1\n[1] 2 1\nchol.default(x)\nchol.default(x)\nchol2inv(matrix(0))\nchol.default(x, pivot = TRUE)\n"
    );
}

#[test]
fn stock_generic_resolves_explicit_and_registered_methods() {
    let output = Session::try_new().expect("initialize session").eval_script(r#"
library(stats)
stopifnot(is.function(chol), is.function(chol.default))
print(body(chol))
chol.probe <- function(x,...) { invisible(gc()); 41L }
print(chol(structure(1, class="probe")))
registerS3method("chol","hiddenProbe", function(x, ...) { invisible(gc()); 42L }, envir=asNamespace("base"))
print(chol(structure(1,class="hiddenProbe")))
as.matrix.asChol <- function(x, ...) { invisible(gc()); matrix(9) }
print(chol(structure(1,class="asChol")))
print(tryCatch(chol(matrix(1+0i)),error=conditionMessage))
print(tryCatch(chol(matrix(1),LINPACK=FALSE),error=conditionMessage))
print(tryCatch(chol2inv(1,LINPACK=FALSE),error=conditionMessage))
"#).unwrap();
    assert_eq!(
        output,
        "UseMethod(\"chol\")\n[1] 41\n[1] 42\n     [,1]\n[1,]    3\n[1] \"complex matrices not permitted at present\"\n[1] \"the LINPACK argument has been defunct since R 3.1.0\"\n[1] \"the LINPACK argument has been defunct since R 3.1.0\"\n"
    );
}

#[test]
fn s4_method_can_delegate_back_to_the_matrix_default() {
    let output = Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
library(stats)
invisible(methods::setClass("CholProbe",slots=c(x="matrix")))
invisible(methods::setMethod("chol","CholProbe",function(x, ...) chol(x@x)))
z <- methods::new("CholProbe",x=matrix(16))
print(chol(z))
print(chol(matrix(9)))
"#,
        )
        .unwrap();
    assert_eq!(output, "     [,1]\n[1,]    4\n     [,1]\n[1,]    3\n");
}

#[test]
fn rank_deficiency_warning_names_the_default_method() {
    let output = Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- matrix(c(1,2,2,4),2)
invisible(chol(x,pivot=TRUE))
"#,
        )
        .unwrap();
    assert_eq!(
        output,
        "Warning message:\nIn chol.default(x, pivot = TRUE) :\n  the matrix is either rank-deficient or not positive definite\n"
    );
}

#[test]
fn cholesky_reconstructs_across_block_and_tail_sizes() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
for (n in c(7L,8L,9L,15L,16L,17L,37L)) {
    a <- matrix(sin(seq_len(n*n)*0.31), n)
    s <- crossprod(a) + diag(n)
    stopifnot(max(abs(crossprod(chol(s)) - s)) < 1e-12)
}
"#,
        )
        .unwrap();
}
