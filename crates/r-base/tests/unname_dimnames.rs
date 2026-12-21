#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn unname_drops_names_and_dimnames_but_keeps_dim() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"a <- matrix(1:6, 2, dimnames=list(A=NULL, B=NULL))
x <- unname(aperm(a, c('B','A')))
cat(identical(x, matrix(1:6, 3, byrow=TRUE)), paste(dim(x), collapse=','), is.null(attr(x, 'dimnames')), '\n')
d <- data.frame(a=1:2, row.names=c('x','y'))
cat(is.null(names(unname(d))), identical(row.names(unname(d)), row.names(d)), '\n')
"#,
        )
        .expect("unname dimnames probe");
    assert_eq!(output, "TRUE 3,2 TRUE \nTRUE TRUE \n");
}

#[test]
fn margin_assignment_validates_rank_and_coerces_dimnames() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- matrix(1:6, 2L, dimnames = list(row = NULL, column = NULL))
colnames(x) <- c(0, 1.25, 1000)
rownames(x) <- 1:2
stopifnot(identical(dimnames(x), list(row = c("1", "2"), column = c("0", "1.25", "1000"))),
          identical(unname(x[, "0"]), 1:2))
colnames(x) <- NULL
stopifnot(is.null(colnames(x)), identical(names(dimnames(x)), c("row","column")))
a <- array(1:2, 2L)
rownames(a) <- c(FALSE, TRUE)
stopifnot(identical(dimnames(a), list(c("FALSE","TRUE"))))
b <- array(1:8, c(2,2,2))
colnames(b) <- 1:2
stopifnot(identical(dimnames(b), list(NULL,c("1","2"),NULL)))
v <- 1:3
colnames(v) <- NULL
stopifnot(identical(v, 1:3), inherits(try(rownames(v) <- letters[1:3], silent=TRUE),"try-error"),
          inherits(try(colnames(a) <- 1:2, silent=TRUE),"try-error"),
          inherits(try(rownames(x) <- 1:3, silent=TRUE),"try-error"))
hc <- hclust(dist(USArrests))
ct <- cutree(hc, h = c(0, hc$height[c(1,49)], 1000))
stopifnot(ct[,"0"]== 1:50,
          unique(ct[,2]) == 1:49,
          ct[,3]  == ct[,4],
          ct[,4]  == 1)
"#,
        )
        .expect("margin assignment validates rank and coerces dimnames");
}

#[test]
fn dimnames_coerces_symbol_lists_and_na_and_rejects_non_vectors() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
m <- matrix(1:4, 2L, 2L)
dimnames(m) <- list(NULL, list(quote(Asym), quote(lrc)))
stopifnot(identical(dimnames(m), list(NULL, c("Asym", "lrc"))))
dimnames(m) <- list(c(1, NA), c(TRUE, NA))
stopifnot(identical(dimnames(m), list(c("1", NA_character_), c("TRUE", NA_character_))))
err <- tryCatch({ dimnames(m) <- list(NULL, new.env()) }, error = conditionMessage)
stopifnot(identical(err, "invalid type (environment) for 'dimnames' (must be a vector)"))
"#,
        )
        .expect("dimnames symbol-list coercion and non-vector rejection");
}
