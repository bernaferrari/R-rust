#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn format_c_zeros_match_the_upstream_regression() {
    let output = Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
## .format.zeros() when zero.print is "wide":
x <- c(outer(c(1,3,6),10^(-5:0)))
(fx <- formatC(x))
stopifnot(identical(nchar(fx), rep(c(5L, 6:3, 1L), each=3)))
x3 <- round(x, 3)
tools::assertWarning(
  fz1. <- formatC(x3,          zero.print="< 0.001",   replace.zero=FALSE))# old default
 (fz1  <- formatC(x3,          zero.print="< 0.001"))#,replace.zero=TRUE  :  new default
 (fzw7 <- formatC(x3, width=7, zero.print="< 0.001"))
for(fz in list(fz1, fz1., fzw7)) stopifnot(identical(grepl("<", fz), x3 == 0))
## fz1, fzw7 gave error (for 2 bugs) in R <= 3.5.x
 "##,
        )
        .unwrap();
    assert_eq!(
        output,
        concat!(
            " [1] \"1e-05\"  \"3e-05\"  \"6e-05\"  \"0.0001\" \"0.0003\" \"0.0006\" \"0.001\"  \"0.003\" \n",
            " [9] \"0.006\"  \"0.01\"   \"0.03\"   \"0.06\"   \"0.1\"    \"0.3\"    \"0.6\"    \"1\"     \n",
            "[17] \"3\"      \"6\"     \n",
            " [1] \"< 0.001\" \"< 0.001\" \"< 0.001\" \"< 0.001\" \"< 0.001\" \"0.001\"   \"0.001\"  \n",
            " [8] \"0.003\"   \"0.006\"   \"0.01\"    \"0.03\"    \"0.06\"    \"0.1\"     \"0.3\"    \n",
            "[15] \"0.6\"     \"1\"       \"3\"       \"6\"      \n",
            " [1] \"< 0.001\" \"< 0.001\" \"< 0.001\" \"< 0.001\" \"< 0.001\" \"  0.001\" \"  0.001\"\n",
            " [8] \"  0.003\" \"  0.006\" \"   0.01\" \"   0.03\" \"   0.06\" \"    0.1\" \"    0.3\"\n",
            "[15] \"    0.6\" \"      1\" \"      3\" \"      6\"\n",
        )
    );
}

#[test]
fn format_c_marks_flags_geometry_and_widths() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
        x <- c(a=0,b=1000)
        stopifnot(identical(formatC(x,zero.print="zero",big.mark=","),c(a="zero",b="1,000")),
                  identical(formatC(c(1e-5,1,1e6),format="G",digits=3), c("1E-05","   1","1E+06")),
                  identical(formatC(c(1,2),width=-4), c("1   ","2   ")),
                  identical(formatC(c(0,1), format="f",digits=2, zero.print=FALSE), c(" ","1.00")),
                  identical(formatC(c(0, 0.0000123, 99.9),digits=2,format="fg",flag="#",width=8),
                            c("0","0.000012","    100.")))
        n <- 0L
        value <- function() {n <<- n+1L; c(1,2)}
        stopifnot(identical(formatC(value(),width={invisible(gc());3}),c("  1","  2")),n==1L)
 "##,
        )
        .unwrap();
}

#[test]
fn single_coercion_preserves_double_storage_and_dispatches() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- structure(1:3, names=letters[1:3])
stopifnot(identical(as.single(x), structure(c(1,2,3), Csingle=TRUE)),
          identical(as.single(numeric()),single(0)),
          identical(formatC(as.single(1)), "1"))
as.single.probe <- function(x, ...) 42
stopifnot(identical(as.single(structure(1,class="probe")),42))
"#,
        )
        .expect("single coercion preserves double storage and dispatches");
}
