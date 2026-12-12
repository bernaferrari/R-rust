#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn pairlist_names_coercion_and_lengths_follow_gnu() {
    let mut session = Session::new();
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
fn pairlist_and_vector_list_have_distinct_identity() {
    Session::new()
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
    Session::new()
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
