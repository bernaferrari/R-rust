#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn ts_unary_attrs_last_value_stopifnot_exprs_and_base_helpers_match_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"
x <- ts(c(a = TRUE, b = FALSE, c = NA, d = TRUE), frequency = 4, start = 2000)
stopifnot(is.ts(!x), !is.ts(+x), !is.ts(-x))
y <- ts(c(a = 1, b = 2, c = 0, d = 4), frequency = 4, start = 2010)
stopifnot(!is.ts(!y), is.ts(+y), is.ts(-y))

pl <- pairlist(1)
stopifnot(is.list(pl) && is.pairlist(pl), !is.null(list()), is.null(pairlist()), !is.list(NULL))

8.5
stopifnot(.Last.value == 8.5)

stopifnot(exprs = {
    1 == 1
    2 == 2
})
e1 <- tryCatch(stopifnot(exprs = { 1 == 1; 2 == 3 }), error = conditionMessage)
stopifnot(identical(e1, "2 == 3 is not TRUE"))
e2 <- tryCatch(stopifnot("custom err" = FALSE), error = conditionMessage)
stopifnot(identical(e2, "custom err"))

stopifnot(identical(getNamespaceName("base"), "base"))
stopifnot(identical(getNamespaceName("stats"), "stats"))

vf <- Vectorize(function(a, b) a + b, "a")
stopifnot(identical(vf(1:3, 10), c(11, 12, 13)))
stopifnot(identical(rapply(list(1, list(2, "a")), function(x) x * 2, classes = "numeric"), c(2, 4)))
tf <- tempfile()
write(1:4, tf, ncolumns = 2)
stopifnot(identical(readLines(tf), c("1 2", "3 4")))
unlink(tf)

stopifnot(identical(women[[2, 1]], women[2, 1]))
stopifnot(identical(women[[1]], women$height))
cat("OK\n")
"#,
        )
        .expect("regtests batch b probe");
    assert!(output.ends_with("OK\n"), "unexpected output: {output:?}");
}

#[test]
fn short_reads_consume_input_and_validate_options_before_reading() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        err <- function(expr) tryCatch(expr, error=conditionMessage)
        f <- tempfile()
        writeLines(c("a","b"), f)
        short <- "too few lines read in readLines"
        stopifnot(identical(err(readLines(f,3,ok=FALSE)),short),
                  identical(err(readLines(f,-1L,FALSE)),short),
                  identical(readLines(f,2,ok=FALSE),c("a","b")),
                  identical(readLines(f,0,ok=FALSE),character()))
        con <- file(f, "r")
        calls <- 0L
        stopifnot(identical(err(readLines(con,1,ok=NA)), "invalid 'ok' argument"),
                  identical(err(readLines(con,NA)), "invalid 'n' argument"),
                  identical(err(readLines(con,1,warn=NA)), "invalid 'warn' argument"),
                  identical(err(readLines(con,1,skipNul=NA)), "invalid 'skipNul' argument"),
                  identical(readLines(con,1,skipNul={calls <- calls+1L;gc();FALSE}),"a"),
                  calls == 1L,
                  identical(err(readLines(con,2,FALSE)),short),
                  identical(readLines(con),character()))
        close(con)
        unlink(f)
    "#,
        )
        .unwrap();
}

#[test]
fn list_coercion_deparses_named_scalars_and_preserves_literal_strings() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        x <- list(c(one=1L),c(one=TRUE),c(one="A"),c(one=NA),
                  c(one=as.raw(5)),NA_character_,NA_real_)
        expected <- c("c(one = 1)","c(one = TRUE)","A","c(one = NA)",
                      "as.raw(c(one = 0x05))",NA_character_,"NA")
        stopifnot(identical(as.character(x),expected),
                  identical(as.character(as.expression(x)),expected),
                  identical(as.character(as.pairlist(x)),
                      c("1","TRUE","A","NA","as.raw(0x05)",NA_character_,"NA")))
    "#,
        )
        .unwrap();
}

#[test]
fn inherits_uses_class_positions_and_format_expands_matrix_columns() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        types <- c("character","numeric","integer","double","array","matrix")
        stopifnot(identical(inherits(matrix("x"),types,TRUE), c(0L,0L,0L,0L,2L,1L)),
                  !inherits(1L,"numeric"), inherits(1,"numeric"),
                  identical(inherits(structure(1,class=c("A","B","A")),
                                     c("B","A","B","C"),which=TRUE),c(2L,1L,2L,0L)))
        df <- data.frame(A=1:2)
        for (mat in list(matrix(1:2,2), diag(2),
                         matrix(1:4,2,dimnames=list(NULL,c("x","y"))),
                         matrix(,2,0))) {
            df$HH <- mat
            stopifnot(identical(colnames(format(df)),colnames(as.matrix(df))))
        }
    "#,
        )
        .unwrap();
}
