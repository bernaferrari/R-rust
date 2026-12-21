#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn literal_null_is_visible_after_invisible_expressions() {
    let source = r##"NULL
cat("after cat\n")
NULL
invisible(NULL)
if (FALSE) NULL
x <- NULL
NULL
{ invisible(1); NULL }
options(keep.source = TRUE)
# comment

NULL; NULL; invisible(NULL)
x <- parse(text = c("", "NULL; NULL", "# end"), keep.source = TRUE)
stopifnot(length(x) == 2L, is.null(x[[1]]), is.null(x[[2]]),
          identical(lapply(attr(x, "srcref"), as.integer),
                    list(c(2L,1L,2L,4L,1L,4L,2L,2L),c(2L,7L,2L,10L,7L,10L,2L,2L))))
"##;
    let expected = "NULL\nafter cat\nNULL\nNULL\nNULL\nNULL\nNULL\n";
    let mut session = Session::try_new().expect("initialize session");
    assert_eq!(session.eval_script(source).unwrap(), expected);
    assert_eq!(session.eval_script("\n # no expression\n").unwrap(), "");
    let full = Session::try_new()
        .expect("initialize session")
        .eval_full(source);
    assert!(full.error.is_none(), "{}", full.stderr);
    assert_eq!(full.stdout, expected);
}
