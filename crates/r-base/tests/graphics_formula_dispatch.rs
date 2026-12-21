#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn plot_points_and_lines_dispatch_registered_formula_methods_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"A <- data.matrix(anscombe)
pdf(tempfile())
plot(y1 ~ x1, data = A, main = 'x')
points(y2 ~ x2, data = A, col=2, pch=2)
lines(y2 ~ x2, data = A, lwd=2, col='gray')
invisible(dev.off())
cat('registered-ok\n')
plot.formula <- function(x, ...) 'user-plot'
print(plot(y1 ~ x1))
lines.formula <- function(x, ...) 'user-lines'
print(lines(y1 ~ x1))
"#,
        )
        .expect("graphics formula dispatch probe");
    assert_eq!(
        output,
        "registered-ok\n[1] \"user-plot\"\n[1] \"user-lines\"\n"
    );
}
