#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn s4_length_and_extract_methods_shape_mapply_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"setClass('A', representation(aa='integer'))
a <- new('A', aa=101:106)
setMethod('length','A',function(x) length(x@aa))
setMethod('[[','A',function(x,i,j,...) x@aa[[i]])
cat('len',length(a),'a2',a[[2]],'\n')
print(mapply(function(x,y) x*y,a,rep(1:3,2)))
length_evals <- 0
length_source <- function() { length_evals <<- length_evals + 1; a }
cat('length',length(length_source()),'evals',length_evals,'\n')
extract_evals <- 0
extract_source <- function() { extract_evals <<- extract_evals + 1; a }
cat('extract',extract_source()[[2]],'evals',extract_evals,'\n')
"#,
        )
        .expect("S4 length/[[ mapply probe");
    assert_eq!(
        output,
        concat!(
            "len 6 a2 102 \n",
            "[1] 101 204 309 104 210 318\n",
            "length 6 evals 1 \n",
            "extract 102 evals 1 \n",
        )
    );
}

#[test]
fn mapply_interleaves_extraction_with_callback_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"setClass('A', representation(aa='integer'))
a <- new('A', aa=101:102)
setMethod('length','A',function(x) length(x@aa))
setMethod('[[','A',function(x,i,j,...) { cat('extract',i,'\n'); x@aa[[i]] })
print(mapply(function(x) { cat('fun',x,'\n'); x }, a, SIMPLIFY=FALSE))
"#,
        )
        .expect("mapply extraction ordering probe");
    assert_eq!(
        output,
        concat!(
            "extract 1 \n",
            "fun 101 \n",
            "extract 2 \n",
            "fun 102 \n",
            "[[1]]\n[1] 101\n\n[[2]]\n[1] 102\n\n",
        )
    );
}

#[test]
fn mapply_preserves_gnu_substitution_surface() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"setClass('A', representation(aa='integer'))
a <- new('A', aa=101:102)
setMethod('length','A',function(x) { cat('lensub',paste(deparse(substitute(x)),collapse='|'),'\n'); length(x@aa) })
setMethod('[[','A',function(x,i,j,...) { cat('xsub',paste(deparse(substitute(x)),collapse='|'),'isub',paste(deparse(substitute(i)),collapse='|'),'\n'); x@aa[[i]] })
invisible(mapply(function(x) x,a,SIMPLIFY=FALSE))
cat('direct\n')
invisible(length(a)); invisible(a[[1]])
"#,
        )
        .expect("mapply substitution surface probe");
    assert_eq!(
        output,
        concat!(
            "lensub new(\"A\", aa = 101:102) \n",
            "xsub dots[[1L]] isub 1L \n",
            "xsub dots[[1L]] isub 2L \n",
            "direct\n",
            "lensub new(\"A\", aa = 101:102) \n",
            "xsub a isub 1 \n",
        )
    );
}

#[test]
fn mapply_recycling_warning_is_attributed_to_the_mapply_call() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script("print(mapply(function(x, y) x + y, 1:2, 1:3, SIMPLIFY = FALSE))\n")
        .expect("mapply recycling warning probe");
    assert_eq!(
        output,
        concat!(
            "[[1]]\n[1] 2\n\n[[2]]\n[1] 4\n\n[[3]]\n[1] 4\n\n",
            "Warning message:\n",
            "In mapply(function(x, y) x + y, 1:2, 1:3, SIMPLIFY = FALSE) :\n",
            "  longer argument not a multiple of length of shorter\n",
        )
    );
}

#[test]
fn mapply_keeps_empty_names_and_pads_shorter_first_inputs() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
## mapply() & Map() follow usual "max-or-0-if" recycling rule and keeps
## returning a named list in the "empty" case.
nL0 <- setNames(list(), character()) # named empty list
stopifnot(exprs = {
    identical(list(), mapply(`+`, 1:3, NULL))
    identical(nL0, mapply(paste, character(), NULL))
    identical(nL0, mapply(paste, character(), letters))
    identical(nL0, mapply(paste, "A", character()) )
    identical(nL0, mapply(paste, character(), letters) )
})
## zero-length argument with non-zero one errored in R <= 4.1.x
stopifnot(identical(nL0, Map(paste, "A", NULL)),
          identical(nL0, mapply(paste, setNames(integer(), character()), 1:2)),
          identical(list(), mapply(paste, character(), 1:3, USE.NAMES = FALSE)),
          identical(list(), mapply(paste, c(a = 1), NULL, USE.NAMES = FALSE)),
          identical(names(mapply(paste, letters[1:2], 1:4)), c("a", "b", NA, NA)),
          identical(names(Map(paste, c(s = 1:2), 1:4)), c("s1", "s2", NA, NA)),
          identical(tryCatch(Map(paste, c(a = 1L), NULL), error = conditionMessage),
                    "'names' attribute [1] must be the same length as the vector [0]"))
names.named0 <- function(x) { invisible(gc()); character() }
stopifnot(identical(Map(paste, structure(integer(), class = "named0"), 1L), nL0))
"##,
        )
        .unwrap();
}
