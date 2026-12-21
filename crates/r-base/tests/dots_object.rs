#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn captured_dots_preserve_tags_promises_and_type_without_forcing() {
    Session::try_new().expect("initialize session").eval_script(r##"
maker <- function(...) (function(...) environment())(...)[["..."]]
x <- maker(ch=stop("forced"), 2, three=1+2)
y <- maker(ch=stop("forced"), 2, three=1+2)
z <- maker(ch=stop("forced"), 2, three=3)
invisible(gc())
stopifnot(is.recursive(x), !is.pairlist(x), !is.list(x), !is.vector(x),
          identical(typeof(x), "..."), identical(class(x), "..."),
          identical(mode(x), "..."), length(x)==3,
          identical(names(x), c("ch", "", "three")), is.null(attributes(x)),
          identical(x,y), !identical(x,z), identical(maker(),alist(a=)$a),
          identical(capture.output(str(x)), 'length 3, mode "...": (ch=*, *, three=*)'),
          identical(x, unserialize(serialize(x,NULL))))
for(f in list(function() x[1],function() x[[2]],function() x$ch)) {
    stopifnot(identical(tryCatch(f(),error=conditionMessage), "object of type '...' is not subsettable"))
}
stopifnot(identical(tryCatch(deparse(x),error=conditionMessage),
                    "unimplemented type '...' in 'deparse2buff'\n"))
a <- (function(...) function() NULL)(1)
b <- (function(...) function() NULL)(1)
d <- (function(...) function() NULL)(1:2<3)
stopifnot(all.equal(a,b),grepl("same length",all.equal(a,d)))
"##).unwrap();
}
