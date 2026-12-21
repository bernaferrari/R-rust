#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn barplot_uses_the_graphics_generic_and_returns_the_midpoint_shape() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
stopifnot(identical(gray(c(.3,.9), NULL), gray(c(.3,.9))),
          identical(gray.colors(2), c("#4D4D4D","#E6E6E6")))
pos <- barplot(1:2, space=c(9, 1),
    ylim=c(0, 21), xlim=c(0, 11), horiz=TRUE,
    plot=FALSE)
stopifnot(identical(pos, cbind(c(9.5,11.5))))
m <- matrix(1:6,2)
stopifnot(identical(barplot(m,beside=TRUE,plot=FALSE),matrix(c(1.5,2.5,4.5,5.5,7.5,8.5),2)),
          is.null(dim(barplot(m,plot=FALSE))),
          withVisible(barplot(1:3,plot=FALSE))$visible)
barplot.example <- function(height,...) "method"
stopifnot(identical(barplot(structure(1,class="example")),"method"))
"##,
        )
        .unwrap();
}
