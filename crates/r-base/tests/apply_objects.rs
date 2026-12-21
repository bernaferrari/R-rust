#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn apply_converts_classed_inputs_once_before_iteration() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"emit <- function(tag, value) cat(tag, "|", paste(names(value), collapse=","), "|", paste(value, collapse=","), "\n", sep="")
z <- .POSIXct(c(0,5e8,1e9,1.5e9),tz="UTC")
names(z) <- letters[1:4]
stamp <- function(x) format(x,"%Y-%m-%d %H:%M:%OS6")
emit("dates",vapply(z, stamp, ""))
emit("zones",sapply(z, function(x) paste(class(x)[1], attr(x,"tzone"),sep="/")))
emit("days",unlist(lapply(as.Date(c("2000-01-01","2001-02-03")), as.character)))
emit("factor",vapply(factor(c("b","a")), as.character, ""))
emit("plain",vapply(c("b","a"), identity, ""))
calls <- 0L
as.list.sampled <- function(x,...) {
  calls <<- calls+1L
  invisible(gc())
  list(one=7L,two=8L)
}
as.list <- function(...) stop("masked generic")
x <- structure(1:3,class="sampled",names=c("x","y","z"))
each <- function(x) {invisible(gc()); x+1L}
emit("lapply",unlist(lapply(x,each)))
emit("sapply",sapply(x,each))
emit("vapply",vapply(x,each,1L))
emit("unnamed",vapply(x,each,1L,USE.NAMES=FALSE))
emit("calls",calls)
as.list.sampled <- function(x,...) stop("conversion failed")
emit("error",tryCatch(vapply(x,each,1L),error=conditionMessage))
emit("recovered",vapply(1:2,each,1L))
"#;
    assert_eq!(
        session.eval_script(script).unwrap(),
        r#"dates|a,b,c,d|1970-01-01 00:00:00.000000,1985-11-05 00:53:20.000000,2001-09-09 01:46:40.000000,2017-07-14 02:40:00.000000
zones|a,b,c,d|POSIXct/UTC,POSIXct/UTC,POSIXct/UTC,POSIXct/UTC
days||2000-01-01,2001-02-03
factor||b,a
plain|b,a|b,a
lapply|one,two|8,9
sapply|one,two|8,9
vapply|one,two|8,9
unnamed||8,9
calls||4
error||conversion failed
recovered||2,3
"#
    );
}

#[test]
fn posix_histogram_formats_classed_breaks() {
    // GNU tests/reg-tests-1a.R, PR 1662 vicinity. Drawing reaches
    // axis.POSIXct and extendDateTimeFormat, unlike plot=FALSE.
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"h <- hist(.leap.seconds, breaks=5)
cat("hist|",paste(h$counts,collapse=","),"|",paste(h$breaks,collapse=","),"\n",sep="")
"#;
    assert_eq!(
        session.eval_script(script).unwrap(),
        r#"hist|13,9,5|0,5e+08,1e+09,1.5e+09
"#
    );
}

#[test]
fn apply_converts_language_and_pairlist_inputs_with_tags() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
call <- quote(f(x, arg = `a b`))
parts <- as.list(call)
stopifnot(identical(vapply(call, as.character, ""), vapply(parts, as.character, "")),
          identical(sapply(call, as.character), sapply(parts, as.character)),
          identical(lapply(call, identity), parts))
p <- pairlist(x = 1L, y = 2L)
stopifnot(identical(vapply(p, identity, 1L), c(x = 1L, y = 2L)))
"#,
        )
        .expect("apply converts language and pairlist inputs with tags");
}

#[test]
fn classed_apply_uses_physical_length_and_dispatches_double_bracket_in_order() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
assertErrV <- function(...) tools::assertError(..., verbose=TRUE)
## str(x) when x has "unusual" length() semantics such that lapply() / vapply() fails:
length.Strange4 <- function(x) 4
`[[.Strange4` <- function(x, i) {
    stopifnot(length(i) == 1)
    if(i %in% 1:4) paste(sprintf("content of  x[[%d]]", i))
    else stop("invalid [[-index, partly out of 1..4")
}
`[.Strange4` <- function(x, i) {
    isM <- length(i) > 1
    if(all(i %in% 1:4)) paste(sprintf("content of  x[%s]",
                                      if(isM) paste0("c(", i, collapse=", ", ")")
                                      else paste0(i, collapse=", ")))
    else stop("invalid indices, partly out of 1..4")
}
L <- structure(as.list(1:6), class="Strange4")
stopifnot(is.list(L), length(L) == 4, length(unclass(L)) == 6)
assertErrV(lapply(L, length))
assertErrV(vapply(L, typeof, ""))
lns <- capture.output(str(L)) # no longer fails
stopifnot(length(lns) == 1+6,  grepl("hidden list", lns[1]))
## str() failed for these and similar in R <= 4.0.x

obj <- structure(list(a=11L,b=14L),class="shape")
events <- character()
`[[.shape` <- function(x,i) {
    invisible(gc())
    stopifnot(identical(substitute(x),quote(X)),identical(substitute(i),quote(i)))
    events <<- c(events,paste0("extract", i))
    NextMethod("[[") + i
}
f <- function(e) {
   invisible(gc())
   events <<- c(events,paste0("callback",e))
   e
}
stopifnot(identical(lapply(obj,f),list(a=12L,b=16L)),
          identical(vapply(obj,f,1L),c(a=12L,b=16L)),
          identical(events, rep(c("extract1","callback12","extract2","callback16"),2)))
"##,
        )
        .unwrap();
}
