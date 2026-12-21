#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn factor_handlers_and_immediate_warnings_see_current_rhs() {
    let result = Session::try_new().expect("initialize session").eval_full(
        r##"x <- data.frame(var=factor(LETTERS[1:3]))
withCallingHandlers(x[[1]][2] <- "3",warning=function(e) dput(conditionCall(e)))
stopifnot(is.na(x$var[2]))
x <- factor(LETTERS[1:3])
x[2] <- "3"
x <- data.frame(var=factor(LETTERS[1:3]))
options(warn=1)
x[[1]][2] <- "3"
"##,
    );
    assert!(result.error.is_none(), "{}", result.output);
    assert_eq!(
        result.output,
        r##"`[<-.factor`(`*tmp*`, 2, value = "3")
Warning message:
In `[<-.factor`(`*tmp*`, 2, value = c(1L, NA, 3L)) :
  invalid factor level, NA generated
Warning message:
In `[<-.factor`(`*tmp*`, 2, value = "3") :
  invalid factor level, NA generated
Warning in `[<-.factor`(`*tmp*`, 2, value = "3") :
  invalid factor level, NA generated
"##
    );
}

#[test]
fn deferred_warnings_follow_the_shared_promise_through_nested_setters() {
    let result = Session::try_new().expect("initialize session").eval_full(
        r##"a <- list(list(factor(LETTERS[1:3])))
a[[1]][[1]][2] <- "bad"
x <- list(factor(c("a","b")))
x[[1]][2] <- paste0("b","c")
x[[1]][2] <- "d"
f <- function(x) x
`f<-` <- function(x, value) {warning("f"); 17L}
g <- function(x) x
`g<-` <- function(x, value) {warning("g"); 19L}
h <- function(x) x
`h<-` <- function(x, value) {warning("h"); 23L}
x <- 1
f(x) <- "a"
f(g(x)) <- "b"
f(g(h(x))) <- "c"
options(warn=1)
f(g(h(x))) <- "d"
"##,
    );
    assert!(result.error.is_none(), "{}", result.output);
    assert_eq!(
        result.output,
        r##"Warning message:
In `[<-.factor`(`*tmp*`, 2, value = list(c(1L, NA, 3L))) :
  invalid factor level, NA generated
Warning message:
In `[<-.factor`(`*tmp*`, 2, value = c(1L, NA)) :
  invalid factor level, NA generated
Warning message:
In `[<-.factor`(`*tmp*`, 2, value = c(1L, NA)) :
  invalid factor level, NA generated
Warning message:
In `f<-`(`*tmp*`, value = "a") : f
Warning messages:
1: In `f<-`(`*tmp*`, value = 17L) : f
2: In `g<-`(`*tmp*`, value = 17L) : g
Warning messages:
1: In `f<-`(`*tmp*`, value = 19L) : f
2: In `g<-`(`*tmp*`, value = 19L) : g
3: In `h<-`(`*tmp*`, value = 19L) : h
Warning in `f<-`(`*tmp*`, value = "d") : f
Warning in `g<-`(`*tmp*`, value = 17L) : g
Warning in `h<-`(`*tmp*`, value = 19L) : h
"##
    );
}

#[test]
fn helpers_and_new_warning_batches_keep_their_own_calls() {
    let result = Session::try_new().expect("initialize session").eval_full(
        r##"f <- function(x) x
helper <- function() warning("helper")
`f<-` <- function(x,value) {
  helper()
  warning("setter")
  invisible(gc())
  17L
}
a <- list(0)
f(a[[1]]) <- "rhs"
withCallingHandlers(f(a[[1]]) <- "rhs",warning=function(w)invokeRestart("muffleWarning"))
f <- function(x) x
`f<-` <- function(x,value) {
  warning("setter")
  options(nwarnings=10)
  helper()
  17L
}
f(a[[1]]) <- 42
"##,
    );
    assert!(result.error.is_none(), "{}", result.output);
    assert_eq!(
        result.output,
        r##"Warning messages:
1: In helper() : helper
2: In `f<-`(`*tmp*`, value = 17L) : setter
Warning message:
In helper() : helper
"##
    );
}

#[test]
fn warning_calls_omit_attributes_but_keep_names_and_integer_types() {
    let result = Session::try_new().expect("initialize session").eval_full(
        r##"ww <- function(x) warning('hello')
a <- factor(c("A",NA,"C"),levels=LETTERS[1:3])
eval(as.call(list(as.name('ww'),a)))
eval(as.call(list(as.name('ww'),structure(1:4,dim=c(2L,2L)))))
eval(as.call(list(as.name('ww'),c(abc=1L,foo=2L))))
eval(as.call(list(as.name('ww'),NA_integer_)))
eval(as.call(list(as.name('ww'),list(x=1L,y=2L))))
eval(as.call(list(as.name('ww'),c(a=3L,b=7L))))
"##,
    );
    assert!(result.error.is_none(), "{}", result.output);
    assert_eq!(
        result.output,
        r##"Warning message:
In ww(c(1L, NA, 3L)) : hello
Warning message:
In ww(1:4) : hello
Warning message:
In ww(1:2) : hello
Warning message:
In ww(NA_integer_) : hello
Warning message:
In ww(list(x = 1L, y = 2L)) : hello
Warning message:
In ww(c(a = 3L, b = 7L)) : hello
"##
    );
}

#[test]
fn assignment_warnings_preserve_the_source_call() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- matrix(1:4, 2)
seen <- list()
record <- function(w) {
    seen <<- c(seen, list(conditionCall(w)))
    invokeRestart("muffleWarning")
}
withCallingHandlers(x[Inf, 2] <- 3L, warning=record)
withCallingHandlers(x[1:3] <- 1:2, warning=record)
invisible(withCallingHandlers(`[<-`(x, Inf, 2, value=3L), warning=record))
stopifnot(identical(seen[[1]], quote(x[Inf, 2] <- 3L)),
          identical(seen[[2]], quote(x[1:3] <- 1:2)),
          identical(seen[[3]][[1]], quote(withCallingHandlers)))
"#,
        )
        .expect("only an assignment supplies its own warning call");
}
