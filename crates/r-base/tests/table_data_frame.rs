#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn table_preserves_as_is_frame_columns_and_restores_warn_after_xtfrm_errors() {
    Session::try_new().expect("initialize session").eval_script(r##"
tryCid <- function(x) tryCatch(x, error=identity); tryCmsg <- function(x) tryCatch(x,error=conditionMessage); englishMsgs <- TRUE
## dimnames(table(.)) in the 1D list/data.frame case:
(dnn <- dimnames(table(warpbreaks[3])))
  dn <- dimnames(table(warpbreaks[2], dnn = "abc"))
stopifnot(identical(dnn, list(tension = levels(warpbreaks[[3]]))),
          identical(dn,  list(abc = c("A","B")))) # not ok in R-devel only
## dnn had no names() in R <= 4.1.x
##
## table(<1-column data frame>), #c3 in PR#18224
stopifnot({
    names(dimnames(t1 <- table(FOO = list(warpbreaks[[2]])))) == "FOO"
    names(dimnames(t2 <- table(      list(warpbreaks[[2]])))) == ""
})
## had a trailing ".1" for a while in R-devel only
##
## table(<d.fr.>, <d.fr.>) now signals an error (PR#18224):
options(warn=0) -> op2
r <- tryCid( table(warpbreaks[2], warpbreaks[3]) )
stopifnot(inherits(r, "error"),
          getOption("warn") == 0,
          grepl("cannot\\b.* data frame", conditionMessage(r)))
m1 <- tryCmsg(table(exclude=NA, warpbreaks[2], warpbreaks[3]))
m2 <- tryCmsg(table(data.frame(a = 1, d = I(data.frame(x = 1)))))
stopifnot(exprs = {
    is.character(m1)
    identical(m1, m2)
    !englishMsgs || grepl("cannot xtfrm data frames", m1)
})
options(op2)
## factor(<POSIXlt>) works fine, hence table(), does too:
tm <- as.POSIXlt(c("1990-07-01", "1990-07-01", "1991-01-01"))
stopifnot(exprs = {
    is.table(t2 <- table(mon = tm$mon, time = tm))
    t2 == c(0L,2:0)
    is.table(t1 <- table(list(time = tm)))
    t1 == 2:1
})
d <- data.frame(x = 1:3)
inner <- I(d)
outer <- data.frame(a = 1:3, nested = inner)
stopifnot(identical(names(outer), c("a", "nested")), identical(outer[[2]], inner),
          identical(nrow(data.frame(nested = inner)), 3L),
          identical(tryCmsg(xtfrm(inner)), "cannot xtfrm data frames"),
          identical(tryCmsg(factor(inner)), "cannot xtfrm data frames"),
          identical(tryCmsg(factor(d)), "cannot xtfrm data frames"))
hits <- 0L
f <- factor({hits <- hits + 1L; d}, levels = "not found")
stopifnot(hits == 1L, identical(names(f), "x"), identical(levels(f), "not found"), is.na(f))
"##).unwrap();
}
