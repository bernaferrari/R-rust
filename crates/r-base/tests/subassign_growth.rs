#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn sparse_replacement_rejects_growth_before_padding() {
    let mut session = Session::new();
    session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 512 * 1024);
    for code in [
        "x <- list(1L); x[[1000000]] <- 2L",
        "x <- NULL; x[[1000000]] <- list(2L)",
        "x <- quote(f(a=1L)); x[[1000000]] <- 2L",
        "x <- pairlist(a=1L); x[[1000000]] <- 2L",
        "x <- 1L; x[[1000000]] <- 2L",
        "x <- c(a='x'); x[1000000] <- 'y'",
        "x <- expression(a); x[1000000] <- expression(b)",
        "x <- expression(a); x[[1000000]] <- quote(b)",
    ] {
        let err = session.eval_script(code).unwrap_err();
        assert!(
            err.to_string().contains("memory limit exceeded"),
            "{code}: {err}"
        );
    }
}

#[test]
fn sparse_replacement_preserves_existing_tail_and_pads_new_names() {
    Session::new()
        .eval_script(
            r#"
x <- list(a=1L,b=2L)
x[[4L]] <- 9L
stopifnot(identical(x,structure(list(1L,2L,NULL,9L), names=c("a","b","",""))))
x[[1L]] <- 8L
stopifnot(identical(x[[4L]],9L))
x[[10L]] <- NULL
stopifnot(length(x)==4L)
x <- c(a=1L,b=2L)
x[4L] <- 4L
x[1L] <- 5L
stopifnot(identical(x,structure(c(5L,2L,NA_integer_,4L), names=c("a","b","",""))))
"#,
        )
        .unwrap();
}

#[test]
fn expression_double_bracket_subassign_matches_gnu() {
    Session::new()
        .eval_script(
            r#"
options(warn = 2)
e <- expression(a = pi, b = pi^2)

e1 <- e
e1[["b"]] <- quote(pi^3)
stopifnot(is.expression(e1), identical(names(e1), c("a", "b")), identical(e1[[2]], quote(pi^3)))

e2 <- e
e2[["a"]] <- NULL
stopifnot(is.expression(e2), identical(names(e2), "b"), identical(e2[[1]], quote(pi^2)))

e3 <- e
e3[["c"]] <- quote(f())
stopifnot(is.expression(e3), identical(names(e3), c("a", "b", "c")), identical(e3[[3]], quote(f())))

e4 <- e
e4[["a"]] <- 1:3
stopifnot(is.expression(e4), identical(e4[[1]], 1:3))

e5 <- e
e5[["a"]] <- expression(u, v)
stopifnot(is.expression(e5), is.expression(e5[[1]]), length(e5[[1]]) == 2L)

e6 <- e
e6[[5L]] <- quote(x + 1)
stopifnot(
  is.expression(e6),
  length(e6) == 5L,
  identical(names(e6), c("a", "b", "", "", "")),
  is.null(e6[[3]]),
  is.null(e6[[4]]),
  identical(e6[[5]], quote(x + 1))
)

e7 <- e
e7[[c(2L, 2L)]] <- quote(z)
stopifnot(is.expression(e7), identical(e7[[2]], quote(z^2)))

e8 <- expression(a = pi)
e8[["a"]] <- NULL
stopifnot(is.expression(e8), length(e8) == 0L, identical(names(e8), character(0)))

e9 <- e
e9[[5L]] <- NULL
stopifnot(identical(e9, e))

e10 <- e
e10[["z"]] <- NULL
stopifnot(identical(e10, e))

e11 <- structure(expression(a = pi, b = pi^2), foo = "bar")
e11[["b"]] <- quote(x)
stopifnot(is.expression(e11), identical(attr(e11, "foo"), "bar"), identical(e11[[2]], quote(x)))
"#,
        )
        .unwrap();
}

#[test]
fn replacement_evaluates_operands_once_and_keeps_method_indices_lazy() {
    Session::new()
        .eval_script(
            r#"
log <- character()
mark <- function(label,x) { log <<- c(log,label); x }
invisible(`[[<-`(mark("obj",list(a=1)), mark("i","a"), value=mark("v",2)))
stopifnot(identical(log,c("obj","i","v")))
log <- character()
invisible(`[<-`(mark("obj",1:3), mark("i",1L), value=mark("v",99L)))
stopifnot(identical(log,c("obj","i","v")))
`[[<-.ignore` <- function(x,i,value) value
x <- structure(list(),class="ignore")
stopifnot(identical(`[[<-`(x,stop("forced"),value=42L),42L))
"#,
        )
        .unwrap();
}

#[test]
fn replacement_resolves_matrix_slots_and_preserves_call_tags() {
    Session::new()
        .eval_script(
            r#"
msg <- function(x) tryCatch(x,error=conditionMessage)
x <- matrix(1:4,2,dimnames=list(c("a","b"),c("x","y")))
stopifnot(identical(`[[<-`(x,"b","y",value=9L),`[[<-`(x,-1,2,value=9L)))
stopifnot(identical(msg(`[[<-`(x,,1,value=1)), "missing subscript"))
stopifnot(identical(msg(`[[<-`(x,1,3,value=1)), "[[ ]] subscript out of bounds"))
f <- quote(f(a=1,b=2,c=3))
stopifnot(identical(`[[<-`(f,1,value=NULL),pairlist(a=1,b=2,c=3)))
stopifnot(identical(`[[<-`(f,"b",value=NULL),quote(f(a=1,c=3))))
stopifnot(identical(`[[<-`(f,"d",value=quote(xx)),quote(f(a=1,b=2,c=3,d=xx))))
stopifnot(identical(msg(`[[<-`(pairlist(a=1),"z",value=NULL)), "subscript out of bounds"))
"#,
        )
        .unwrap();
}

#[test]
fn missing_indices_and_cell_selection_follow_gnu_evaluation_order() {
    Session::new()
        .eval_script(
            r#"
msg <- function(x) tryCatch(x,error=conditionMessage)
stopifnot(identical(msg(`[[<-`(list(),,value=stop("value"))), "value"))
f <- quote(f(x=1))
for (index in list(NA_integer_,NA_real_,0L,FALSE)) {
    stopifnot(identical(`[[<-`(f,index,value=3), f))
}
stopifnot(identical(`[[<-`(f,-1L,value=3), quote(f(x=3))))
stopifnot(identical(`[[<-`(f,-2L,value=NULL), pairlist(x=1)))
stopifnot(identical(msg(`[[<-`(f,TRUE,value=1)), "invalid subscript in list assign"))
stopifnot(identical(`[[<-`(f,NA,value=NULL),f))
p <- pairlist(a=1,b=2)
stopifnot(identical(`[[<-`(p,-1L,value=3),pairlist(a=1,b=3)))
stopifnot(identical(`[[<-`(p,TRUE,value=NULL),NULL))
"#,
        )
        .unwrap();
}
