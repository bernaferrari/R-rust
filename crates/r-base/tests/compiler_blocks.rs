#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn compiler_blocks_loops_and_references() {
    Session::try_new().expect("initialize session")
        .eval_script(
            r##"
library(compiler)
words <- function(e, level=2L) {
    bc <- compile(e, options=list(optimize=level))
    stopifnot(typeof(bc) == "bytecode")
    .Internal(disassemble(bc))[[2L]]
}
block <- quote({x <- 4L; x})
stopifnot(identical(words(block, 0L), as.integer(c(12,23,1,29,2,29,3,38,0,1))),
          identical(words(block, 1L), as.integer(c(12,123,0,14,123,1,11,16,2,22,3,4,20,3,1))),
          identical(words(block), as.integer(c(12,16,1,22,2,4,20,2,1))),
          identical(words(block), words(block, 3L)),
          identical(words(quote(for (i in x) y <- i)),
                    as.integer(c(12,20,1,11,0,2,12,20,2,22,3,4,12,7,13,15,1))),
          identical(words(quote(while (x) x <- FALSE)),
                    as.integer(c(12,20,1,3,0,12,19,22,1,4,2,1,17,15,1))))
expr <- parse(text=c("{","  y <- x+1L","  y*2L","}"), keep.source=TRUE)[[1L]]
pool <- .Internal(disassemble(compile(expr, srcref=structure(21:28,class="srcref"))))[[3L]]
index <- pool[[length(pool)]]
stopifnot(identical(class(index), "srcrefsIndex"),
          identical(as.integer(index), c(NA_integer_,rep(2L,9L),rep(7L,7L))))
for (lv in 0:1) {
    code <- compile(expr, options=list(optimize=lv), srcref=structure(21:28,class="srcref"))
    pool <- .Internal(disassemble(code))[[3L]]
    refs <- pool[[length(pool)]]
    stopifnot(identical(as.integer(pool[[1L+refs[[length(refs)]]]])[[1L]],1L))
}
f <- cmpfun(function(x) {s <- 0L; for(i in x) s <- s+i; s})
g <- unserialize(serialize(f, NULL, version=2))
stopifnot(identical(f(1:4), 10L), identical(g(integer()), 0L), identical(g(1:3), 6L))

# Oracle-verified GNU v12 bytecode word sequences for expanded compiler forms
stopifnot(
    identical(words(quote(if (x) 1L else 2L)), as.integer(c(12,20,1,3,0,9,16,2,1,16,3,1))),
    identical(words(quote(if (x) 1L)), as.integer(c(12,20,1,3,0,9,16,2,1,17,15,1))),
    identical(words(quote({ y <- if (x) 1L else 2L; y })),
              as.integer(c(12,20,1,3,2,10,16,3,2,12,16,4,22,5,4,20,5,1))),
    identical(words(quote({ y <- if (x) 1L; y })),
              as.integer(c(12,20,1,3,2,10,16,3,2,11,17,22,4,4,20,4,1))),
    identical(words(quote(repeat { x <- x + 1L; if (x > 3L) break })),
              as.integer(c(12,20,1,16,2,44,3,22,1,4,20,1,16,5,56,6,3,7,23,2,27,2,24,17,4,2,1,17,15,1))),
    identical(words(quote(for (i in 1:5) { if (i == 2L) next; if (i == 4L) break; s <- s + i })),
              as.integer(c(12,16,1,11,0,3,46,20,3,16,4,51,5,3,6,20,2,46,2,21,17,4,20,3,16,8,51,9,3,10,35,2,48,2,36,17,4,20,12,20,3,44,13,22,12,4,12,7,13,15,1))),
    identical(words(quote(while (x < 5L) { x <- x + 1L; if (x == 2L) next; if (x == 4L) break })),
              as.integer(c(12,20,1,16,2,53,3,3,0,51,20,1,16,4,44,5,22,1,4,20,1,16,7,51,8,3,9,32,2,1,2,33,17,4,20,1,16,11,51,12,3,13,47,2,51,2,48,17,4,2,1,17,15,1))),
    identical(words(quote(x && y)), as.integer(c(12,20,1,88,0,10,20,2,89,0,1))),
    identical(words(quote(x || y)), as.integer(c(12,20,1,90,0,10,20,2,91,0,1))),
    identical(words(quote((x <- 1L))), as.integer(c(12,16,1,22,2,94,1))),
    identical(words(quote(x <<- 1L)), as.integer(c(12,16,1,95,2,15,1))),
    identical(words(quote({ if (x) return(1L); 2L })),
              as.integer(c(12,20,1,3,2,11,16,3,1,2,12,17,4,16,5,1))),
    identical(words(quote(sqrt(x)), 2L), as.integer(c(12,123,0,8,20,1,49,0,1))),
    identical(words(quote(sqrt(x)), 3L), as.integer(c(12,20,1,49,0,1))),
    identical(words(quote(is.null(x)), 2L), as.integer(c(12,123,0,7,20,1,75,1))),
    identical(words(quote(is.null(x)), 3L), as.integer(c(12,20,1,75,1))),
    identical(words(quote(is.double(x)), 3L), as.integer(c(12,20,1,78,1))),
    identical(words(quote(is.object(x)), 3L), as.integer(c(12,20,1,82,1))),
    identical(words(quote(seq_len(x)), 3L), as.integer(c(12,20,1,122,0,1))),
    identical(words(quote(seq_along(x)), 3L), as.integer(c(12,20,1,121,0,1))),
    identical(words(quote(-x)), as.integer(c(12,20,1,42,0,1))),
    identical(words(quote(!x)), as.integer(c(12,20,1,59,0,1))),
    identical(words(quote(x ^ y)), as.integer(c(12,20,1,20,2,48,0,1))),
    identical(words(quote(x & y)), as.integer(c(12,20,1,20,2,57,0,1))),
    identical(words(quote(x | y)), as.integer(c(12,20,1,20,2,58,0,1)))
)
"##,
        )
        .unwrap();
}
