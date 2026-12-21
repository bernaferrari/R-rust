#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn parse_data_records_reductions_with_lookahead_and_empty_statements() {
    Session::try_new().expect("initialize session").eval_script(r##"
## check that parse lines are properly initialized in the parser
d <- getParseData(parse(text="{;}", keep.source=TRUE))
l <- d[ d[,"token"] == "exprlist", "line1" ]
stopifnot(identical(l, 1L))
## failed in 3.5 and earlier

d <- attr(parse(text="{;;}",keep.source=TRUE),"srcfile")$parseData
stopifnot(identical(dim(d), c(8L,7L)),
          identical(attr(d,"tokens"),c("'{'","';'","';'","exprlist","'}'","exprlist","expr")),
          identical(d[8,],c(7L,4L,6L,6L,7L,7L,0L)))
d <- attr(parse(text="f(x=1)",keep.source=TRUE),"srcfile")$parseData
stopifnot(identical(attr(d,"tokens"),c("SYMBOL_FUNCTION_CALL","'('","expr","SYMBOL_SUB","EQ_SUB","NUM_CONST","expr","')'","expr")),
          identical(d[7,], c(1:8,12L)),
          identical(d[8,], c(3L,12L,12L,12L,12L,7L,12L,12L,0L)))
d <- getParseData(parse(text="{\n;\n;\n}",keep.source=TRUE))
stopifnot(identical(d[d$token=="exprlist","line1"], c(1L,1L)),
          identical(d[d$token=="exprlist","line2"], c(3L,2L)))
op <- options(keep.parse.data=FALSE)
stopifnot(is.null(getParseData(parse(text="{;}", keep.source=TRUE))))
options(op)
 "##).unwrap();
}
