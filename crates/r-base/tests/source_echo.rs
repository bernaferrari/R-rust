#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn source_echo_uses_retained_source_lines_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"options(keep.source=TRUE)
f <- tempfile()
writeLines(c('# comment', '2+3', 'x <- 7', 'pi', '# tail'), f)
source(f, echo=TRUE)
"#;
    let output = session.eval_script(script).expect("source echo probe");
    assert_eq!(
        output,
        concat!(
            "\n",
            "> # comment\n",
            "> 2+3\n",
            "[1] 5\n",
            "\n",
            "> x <- 7\n",
            "\n",
            "> pi\n",
            "[1] 3.141593\n",
            "\n",
            "> # tail\n",
        )
    );
}

#[test]
fn script_boundaries_honor_keep_source_across_gc_and_option_changes() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
        options(keep.source=TRUE)
        f <- function(x=1) { # retained
            x+x + 2*x+1 # spaces
        }
        invisible(gc())
        options(keep.source=FALSE)
        g <- function(x) x
        stopifnot(length(capture.output(f))==3, is.null(attr(g,"srcref")),
                  grepl('# retained',capture.output(f)[1],fixed=TRUE),
                  length(capture.output(print(f,useSource=FALSE)))==4)
        body(f) <- quote(x+1)
        stopifnot(is.null(attr(f,"srcref")))
    "#,
        )
        .unwrap();
    session
        .eval_value("options(keep.source=TRUE); h <- function(x) x*2")
        .unwrap();
    let full = session.eval_full("invisible(gc()); print(h)");
    assert_eq!(full.stdout, "function(x) x*2\n");
}

#[test]
fn closure_identity_ignores_only_outer_source_attributes_by_default() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        options(keep.source=TRUE)
        f <- function(x) {x+1}
        g <- function(x) {x+1}
        stopifnot(identical(f,g), !identical(f,g,ignore.srcref=FALSE),
                  !identical(f,g,ignore.bytecode=FALSE), !identical(body(f),body(g)),
                  !identical(function(x) {if(x) {1}}, function(x) {if(x) {1}}))
        attr(g,"a") <- 1
        stopifnot(!identical(f,g))
        h <- f
        attr(body(h),"a") <- 1
        stopifnot(!identical(f,h))
    "#,
        )
        .unwrap();
}

#[test]
fn source_exprs_respects_original_lines_blanks_and_prompts() {
    let output=Session::try_new().expect("initialize session").eval_script(r##"
for (text in list(c("1;2+","","3"), c("# header", " 1;2", "", "  3  ", "# tail"),c("1;","2+","3"))) {
 p <- parse(text=text,keep.source=TRUE)
 source(exprs=p,echo=TRUE)
 source(exprs=p,echo=TRUE,prompt.echo="R> ",continue.echo=".. ", skip.echo=1,spaced=FALSE)
}
"##).unwrap();
    assert_eq!(
        output,
        "> 1;2+\n[1] 1\n+ 3\n+ 3\n[1] 5\nR> 1;2+\n[1] 1\n.. 3\n.. 3\n[1] 5\n> # header\n>  1;2\n[1] 1\n[1] 2\n>   3  \n[1] 3\n> # tail\nR>  1;2\n[1] 1\n[1] 2\nR>   3  \n[1] 3\nR> # tail\n> 1;\n[1] 1\n> 2+\n+ 3\n[1] 5\nR> 1;\n[1] 1\nR> 2+\n.. 3\n[1] 5\n"
    );
}

#[test]
fn quiet_files_retain_source_independently_of_echo_and_use_their_own_defaults() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
p <- tempfile()
writeLines(c("invisible(gc())", "fn <- function(x) {", "    x + 1L", "}"), p)
e <- new.env()
options(keep.source=FALSE, keep.source.pkgs=TRUE)
source(p, local=e, echo=FALSE, keep.source=TRUE)
invisible(gc())
ref <- attr(e$fn, "srcref")
stopifnot(identical(as.integer(ref), c(2L,7L,4L,1L,7L,1L,2L,4L)),
          identical(as.integer(attr(body(e$fn), "srcref")[[2L]]), c(3L,5L,3L,10L,5L,10L,3L,3L)))
source(p, local=e, echo=FALSE)
stopifnot(is.null(attr(e$fn, "srcref")))
sys.source(p, envir=e)
stopifnot(identical(as.integer(attr(e$fn, "srcref")), as.integer(ref)))
options(keep.source=TRUE, keep.source.pkgs=FALSE)
sys.source(p, envir=e)
stopifnot(is.null(attr(e$fn, "srcref")))
source(p, local=e, echo=FALSE)
stopifnot(identical(as.integer(attr(e$fn, "srcref")), as.integer(ref)))
source(p, local=e, echo=FALSE, keep.source=FALSE)
stopifnot(is.null(attr(e$fn, "srcref")))
unlink(p)
"#,
        )
        .unwrap();
}
