#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn calls_are_indivisible_in_unlist_and_sapply() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        f <- function(i,j) call(":", i, j)
        x <- lapply(1:3, f, j=7)
        stopifnot(identical(unlist(x), x), identical(unlist(x, recursive=FALSE), x),
                  identical(sapply(1:3, f, j=7), x),
                  identical(dim(sapply(1:3, function(i) list(0, 1:i))), 2:3))
    "#,
        )
        .unwrap();
}

#[test]
fn constant_model_uses_new_data_rows_without_predictor_columns() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        d <- data.frame(x=1:5, row.names=letters[1:5])
        frame <- model.frame(~1, d)
        stopifnot(identical(dim(frame),c(5L,0L)), identical(row.names(frame),row.names(d)))
        training <- data.frame(y=rep(0:3, c(5,9,7,1)))
        fit <- lm(y ~ 1, data=training)
        counts <- glm(y ~ 1, family=poisson, data=training)
        stopifnot(length(predict(fit, newdata=d)) == 5,
                  length(predict(counts, newdata=d, type="response")) == 5)
    "#,
        )
        .unwrap();
}

#[test]
fn classed_column_length_and_recycling_follow_methods() {
    Session::try_new().expect("initialize session").eval_script(r#"
        x <- strptime(c("31121991", "31121992"), "%d%m%Y", tz="UTC")
        for (n in c(2,4)) {
            d <- data.frame(a=seq_len(n))
            d[["a"]] <- x
            d$b <- x
            stopifnot(identical(d$a, d$b), inherits(d$a, "POSIXlt"),
                      length(d$a) == n, identical(format(d$a, "%Y"), rep(c("1991","1992"),length.out=n)))
        }
        length.demo <- function(x) { invisible(gc()); 2L }
        d <- data.frame(x=1:2)
        d$x <- structure(list(1,2,3),class="demo")
        stopifnot(length(d$x)==2, length(unclass(d$x))==3)
    "#).unwrap();
}

#[test]
fn factor_subsetting_preserves_model_contrasts_until_refactoring() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
rate <- gl(2, 10, labels=c("Lo", "Hi"))
additive <- C(gl(4, 1, length=20, labels=paste("d", 1:4, sep=".")), "contr.sum")
stopifnot(identical(attr(additive[1:8], "contrasts"), "contr.sum"),
          is.null(attr(additive[1:2, drop=TRUE], "contrasts")),
          identical(attr(model.frame(~rate*additive)$additive, "contrasts"), "contr.sum"))
X <- model.matrix(~ rate * additive)
stopifnot(identical(attr(X, "contrasts")$additive, "contr.sum"),
          identical(colnames(X)[3:5], paste0("additive", 1:3)),
          identical(unname(X[1:4,3:5]), unname(contr.sum(4))))
f <- factor(c("a","b","c",NA))
m <- contr.sum(3)
contrasts(f) <- m
stopifnot(identical(attr(f[c(3,1,4)], "contrasts"), attr(f, "contrasts")),
          identical(attr(f[[1]],"contrasts"),attr(f,"contrasts")))
"#,
        )
        .unwrap();
}

#[test]
fn explicit_contrast_count_controls_matrix_width() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
f <- factor(1:3)
m <- matrix(0:2, ncol=1)
contrasts(f, 1) <- m
X <- model.matrix(~f)
stopifnot(identical(dim(X), c(3L,2L)), is.double(X),
          identical(as.vector(X), c(1,1,1,0,1,2)),
          is.integer(contrasts(f)), identical(dim(contrasts(f)), c(3L,1L)))
contrasts(f, how.many=1L) <- contr.sum(3)
stopifnot(identical(as.vector(contrasts(f)), c(1,0,-1)))
contrasts(f) <- m
stopifnot(identical(dim(contrasts(f)), c(3L,2L)))
contrasts(f) <- NULL
stopifnot(is.null(attr(f, "contrasts")))
"#,
        )
        .expect("explicit contrast count controls matrix width");
}

#[test]
fn logit_providers_preserve_attributes_and_gnu_tail_limits() {
    Session::try_new().expect("initialize session")
        .eval_script(
            r#"
g <- glm(y ~ x, family=binomial, data=data.frame(y=c(1,0,1,0), x=c(1,1,0,0)))
nd <- data.frame(x=c(0,0.5,1))
stopifnot(identical(names(predict(g,nd,type="response")),as.character(1:3)))
rownames(nd) <- letters[1:3]
stopifnot(identical(names(predict(g,nd,type="response")),letters[1:3]))
link <- make.link("logit")
mat <- structure(matrix(1:4,2,dimnames=list(c("a","b"),NULL)),tag=1)
stopifnot(identical(attributes(link$linkinv(mat)), attributes(mat)),
          identical(attributes(link$mu.eta(mat)), attributes(mat)),
          identical(attributes(link$linkfun(mat/4)), attributes(mat/4)),
          identical(link$linkfun(c(0,.5,1)), c(-Inf,0,Inf)))
eps <- .Machine$double.eps
v <- c(-Inf,-31,-30,0,30,31,Inf,NA_real_,NaN)
e <- c(eps,eps,exp(-30),1,exp(30),1/eps,1/eps,NA_real_,NaN)
stopifnot(identical(link$linkinv(v),e/(1+e)),
          identical(link$mu.eta(v), c(eps,eps,exp(-30)/(1+exp(-30))^2,.25,
                    exp(30)/(1+exp(30))^2,eps,eps,NA_real_,NaN)))
err <- function(code) tryCatch(code,error=conditionMessage)
stopifnot(identical(err(link$linkfun(1L)),"Argument mu must be a nonempty numeric vector"),
          identical(err(link$linkinv(factor("x"))),"Argument eta must be a nonempty numeric vector"),
          identical(err(link$mu.eta(numeric())),"Argument eta must be a nonempty numeric vector"),
          identical(err(link$linkfun(1.23456789)),"Value 1.23457 out of range (0, 1)"))
"#,
        )
        .expect("logit providers preserve attributes and gnu tail limits");
}

#[test]
fn prcomp_keeps_singular_values_while_truncating_rotation() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
set.seed(16)
x <- matrix(runif(30), ncol=10, dimnames=list(letters[1:3],LETTERS[1:10]))
s <- prcomp(x,tol=1e-6)
stopifnot(length(s$sdev)==3L,identical(dim(s$rotation),c(10L,2L)),
          identical(dimnames(s$x),list(letters[1:3],c("PC1","PC2"))),
          identical(rownames(s$rotation),colnames(x)),
          max(abs(s$x %*% t(s$rotation) - scale(x,scale=FALSE))) < 1e-12)
s <- prcomp(x, rank.=1L, scale.=TRUE, retx=FALSE)
stopifnot(length(s$sdev)==3L,identical(dim(s$rotation),c(10L,1L)),
          is.null(s$x),length(s$scale)==10L,
          max(abs(s$scale - apply(x,2,sd))) < 1e-12)
"#,
        )
        .expect("prcomp keeps singular values while truncating rotation");
}
