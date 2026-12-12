#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn calls_are_indivisible_in_unlist_and_sapply() {
    Session::new()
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
    Session::new()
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
    Session::new().eval_script(r#"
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
    Session::new()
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
