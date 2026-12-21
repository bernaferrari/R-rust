#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn modelmatrix_receives_evaluated_terms_and_returns_unadorned_design() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
routine <- stats:::C_modelmatrix
.mm.build <- function(...) stop("masked")
d <- data.frame(y = 1:4, x = factor(c("a", "b", "b", "a")), z = 2:5,
                row.names = letters[1:4])
t <- terms(y ~ x * z)
before <- attr(t, "factors")
seen <- 0L
m <- .External2(routine, { seen <- seen + 1L; t }, { gc(); d })
stopifnot(seen == 1L, identical(rownames(m), letters[1:4]),
          identical(colnames(m), c("(Intercept)", "xb", "z", "xb:z")),
          identical(as.numeric(m), c(rep(1,4),0,1,1,0,2:5,0,3,4,0)),
          identical(attr(m,"assign"),0:3), is.null(attr(m,"contrasts")),
          identical(attr(t,"factors"),before))
d0 <- list(1:4, d$x)
m0 <- .External2(routine,terms(y ~ x - 1),d0)
stopifnot(is.null(rownames(m0)), identical(colnames(m0),c("xa","xb")),
          identical(attr(m0,"assign"),c(1L,1L)),
          identical(as.numeric(m0), c(1,0,0,1,0,1,1,0)))
"#,
        )
        .unwrap();
}

#[test]
fn modelmatrix_validates_frames_and_attributes_rhs_errors_to_the_caller() {
    Session::try_new().expect("initialize session").eval_script(r#"
routine <- stats:::C_modelmatrix
msg <- function(t,d) tryCatch(.External2(routine,t,d),error=conditionMessage)
t <- terms(y ~ x)
stopifnot(identical(msg(t,list(1:3)), "invalid model frame"),
          identical(msg(t,list(1:3,1:2)), "variable lengths differ (found for variable 1)"),
          identical(msg(structure(list(), factors=1),list(1:2)), "invalid 'terms' argument"))
A <- data.frame(y=1:10, z=1:10+1i, x=rep(c("a","b"),each=5),
                r=as.raw(1:10), stringsAsFactors=FALSE)
e <- tryCatch(model.matrix(y ~ x+z, data=A), error=identity)
stopifnot(identical(conditionCall(e), quote(model.matrix.default(y ~ x+z, data=A))),
          identical(conditionMessage(e), "complex variables are not currently allowed in model matrices"))
e <- tryCatch(model.matrix(y ~ r, data=A), error=identity)
stopifnot(identical(conditionCall(e), quote(model.matrix.default(y ~ r, data=A))),
          identical(conditionMessage(e), "variables of type 'raw' are not allowed in model matrices"))
"#).unwrap();
}

#[test]
fn numeric_predictors_use_storage_without_class_coercion() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- as.Date("2024-01-01") + 0:2
d <- data.frame(y=1:3, x=x)
m <- model.matrix(y ~ x, data=d)
stopifnot(identical(as.numeric(m[,2]),as.numeric(x)))
as.double.nop <- function(...) stop("unexpected as.double dispatch")
is.numeric.nop <- function(...) stop("unexpected is.numeric dispatch")
for (x in list(as.difftime(1:3,units="secs"), as.POSIXct(1:3,origin="1970-01-01",tz="UTC"),
               structure(1:3,class="nop"))) {
    m <- .External2(stats:::C_modelmatrix, terms(y ~ x), list(1:3,x))
    stopifnot(identical(m[,2],c(1,2,3)))
}
"#,
        )
        .unwrap();
}

#[test]
fn modelmatrix_warnings_are_attributed_to_the_caller_across_collection() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
design <- function() .External2(stats:::C_modelmatrix,terms(y ~ y),list(1:3))
seen <- list()
m <- withCallingHandlers(design(), warning=function(w) {
    gc()
    seen[[length(seen)+1L]] <<- conditionCall(w)
    invokeRestart("muffleWarning")
})
stopifnot(identical(seen,list(quote(design()),quote(design()))),
          identical(as.numeric(m),c(1,1,1)), identical(attr(m,"assign"),0L))
"#,
        )
        .unwrap();
}
