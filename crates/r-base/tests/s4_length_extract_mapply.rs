#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn s4_length_and_extract_methods_shape_mapply_like_gnu() {
    let mut session = Session::new();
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
    let mut session = Session::new();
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
    let mut session = Session::new();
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
    let mut session = Session::new();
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
