#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn pairlist_names_coercion_and_lengths_follow_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"m <- c('a','b','c')
mp <- pairlist('a','b','c')
x <- 1:3
names(x) <- mp
cat('direct exact:', identical(names(x), m), '|', paste(names(x), collapse='|'), '\n', sep='')
x <- 1:3
attr(x, 'names') <- mp
cat('attr exact:', identical(names(x), m), '|', paste(names(x), collapse='|'), '\n', sep='')
x <- 1:3
names(x) <- pairlist('a')
cat('direct short:', identical(names(x), c('a', NA_character_, NA_character_)), '\n', sep='')
x <- 1:3
attr(x, 'names') <- pairlist('a')
cat('attr short:', identical(names(x), c('a', '', '')), '\n', sep='')
x <- 1:3
err <- tryCatch({names(x) <- pairlist('a','b','c','d'); 'missing'}, error=function(e) conditionMessage(e))
cat('direct long:', err, '\n', sep='')
x <- 1:3
attr(x, 'names') <- pairlist('a','b','c','d')
cat('attr long trunc:', paste(names(x), collapse='|'), '\n', sep='')
cat('pairlist deparse:', paste(as.character(pairlist(c('a1','a2'),'b')), collapse='|'), '\n', sep='')
cat('list deparse:', paste(as.character(list(NULL, character(0), 1:3, quote(g(a)), 'b')), collapse='|'), '\n', sep='')
"#,
        )
        .expect("pairlist names probe");
    assert_eq!(
        output,
        concat!(
            "direct exact:TRUE|a|b|c\n",
            "attr exact:TRUE|a|b|c\n",
            "direct short:TRUE\n",
            "attr short:TRUE\n",
            "direct long:'names' attribute [4] must be the same length as the vector [3]\n",
            "attr long trunc:a|b|c\n",
            "pairlist deparse:c(\"a1\", \"a2\")|b\n",
            "list deparse:NULL|character(0)|1:3|g(a)|b\n",
        )
    );
}

#[test]
fn pairlist_names_convert_classed_list_cells_by_storage() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
dates <- structure(list(1),class="Date")
times <- structure(list(2),class="POSIXct")
x <- 1:3
attr(x,"names") <- pairlist(dates,times,list(quote(x + 1)))
stopifnot(identical(names(x),c("1","2","x + 1")))
names(x) <- pairlist(dates,times,list(quote(x + 1)))
stopifnot(identical(names(x),c("list(1)","list(2)","list(x + 1)")))
"#,
        )
        .unwrap();
}

#[test]
fn pairlist_and_vector_list_have_distinct_identity() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- pairlist(a=1,b=2)
xx <- as.vector(x,"list")
stopifnot(is.list(x),identical(typeof(xx),"list"),
          !identical(x,xx),!identical(xx,x),!identical(x,as.list(x)),
          identical(names(x),names(xx)),identical(x,as.pairlist(xx)),
          !identical(list(1),pairlist(1)))
f <- function(x,y=1) NULL
a <- alist(x=,y=1)
stopifnot(!identical(a,formals(f)),identical(a,as.list(formals(f))),
          identical(as.list(as.list), alist(x = , ... = , UseMethod("as.list"))))
"#,
        )
        .expect("pairlist and vector list have distinct identity");
}

#[test]
fn long_pairlist_names_keep_the_final_label() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        n <- 100001L
        labels <- as.pairlist(rep(list("z"), n))
        x <- integer(n)
        names(x) <- labels
        stopifnot(length(as.character(labels)) == n, identical(names(x)[n], "z"))
    "#,
        )
        .unwrap();
}

#[test]
fn pairlist_axis_names_update_tags_on_a_detached_spine() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        x <- pairlist(a=1,b=2)
        attr(x,"dim") <- 2L
        old <- x
        attr(x,"names") <- pairlist("K",NA_character_)
        stopifnot(identical(names(x),c("K",NA_character_)),
                  identical(attr(x,"names"), dimnames(x)[[1]]),
                  identical(names(old),c("a","b")))
        names(x) <- NULL
        stopifnot(is.null(dimnames(x)),identical(names(x),c("K","NA")))
        before <- x
        err <- tryCatch({attr(x,"names") <- pairlist("K"); NULL},error=conditionMessage)
        stopifnot(identical(err,"attempt to use zero-length variable name"),
                  identical(names(before),c("K","NA")))
        dimnames(x) <- list(c("m","n"))
        names(x) <- NULL
        stopifnot(identical(names(x),c("m","n")))
        y <- quote(f(x))
        err <- tryCatch({attr(y,"dim") <- 2L; NULL},error=conditionMessage)
        stopifnot(identical(err,"invalid first argument, must be vector (list or atomic)"))
    "#,
        )
        .unwrap();
}

#[test]
fn names_on_s4_storage_use_the_underlying_object_type() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        invisible(setClass("NamesHolder", slots=c(x="numeric")))
        invisible(setClass("NamesNum", contains="numeric"))
        x <- new("NamesHolder", x=1)
        old <- x
        attr(x,"names") <- pairlist(1,2)
        stopifnot(isS4(x),identical(names(x),"1"),is.null(names(old)))
        attr(x,"names") <- 1:3
        stopifnot(identical(names(x),c("1","2","3")))
        err <- tryCatch({names(x) <- NULL; NULL},error=conditionMessage)
        stopifnot(identical(err,"invalid to use names()<- on an S4 object of class 'NamesHolder'"))
        y <- new("NamesNum",c(2,3))
        attr(y,"names") <- pairlist(TRUE)
        stopifnot(isS4(y),identical(names(y),c("TRUE","")))
        names(y) <- pairlist(TRUE)
        stopifnot(isS4(y),identical(names(y),c("TRUE",NA_character_)))
    "#,
        )
        .unwrap();
}

#[test]
fn native_tags_keep_bytes_and_validate_translated_symbol_names() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = r_core::locale::NativeEncoding::Utf8;
    session
        .eval_script(
            r#"
x <- pairlist(a=1,b=2)
a <- rawToChar(as.raw(254))
b <- rawToChar(as.raw(255))
attr(x,"names") <- pairlist(a,b)
stopifnot(identical(charToRaw(names(x)[1]),as.raw(254)),
          identical(charToRaw(names(x)[2]),as.raw(255)))
s <- rawToChar(as.raw(c(233,255)))
Encoding(s)<-"latin1"
for (obj in list(pairlist(a=1),quote(f()))) {
 t <- obj
 names(t) <- pairlist(s)
 stopifnot(identical(Encoding(names(t)),"unknown"),
           identical(charToRaw(names(t)),as.raw(c(195,169,195,191))))
 err <- tryCatch({attr(t,"names")<-pairlist(strrep("a",10001)); NULL},error=conditionMessage)
 stopifnot(identical(err,"variable names are limited to 10000 bytes"))
 err <- tryCatch({k<-s;Encoding(k)<-"bytes";names(t)<-pairlist(k);NULL},error=conditionMessage)
 stopifnot(identical(err,'translating strings with "bytes" encoding is not allowed'))
}
"#,
        )
        .unwrap();
}

#[test]
fn pairlist_tag_warning_can_collect_before_publication() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = r_core::locale::NativeEncoding::Ascii;
    session
        .eval_script(
            r#"
x <- pairlist(a=1,b=2)
before <- x
w <- NULL
withCallingHandlers({
  attr(x,"names") <- pairlist("a","\u00e9")
},warning=function(e){
  invisible(gc())
  stopifnot(identical(conditionCall(e),quote(attr(x,"names") <- pairlist("a","\u00e9"))))
  w <<- conditionMessage(e)
  invokeRestart("muffleWarning")
})
stopifnot(identical(w,"unable to translate '<U+00E9>' to native encoding"),
          identical(names(x), c("a","<U+00E9>")), identical(names(before),c("a","b")))
"#,
        )
        .unwrap();
}
