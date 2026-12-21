#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn rep_methods_own_the_result_and_default_operands_are_forced_once() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        x <- strptime(c("31121991","31121992"),"%d%m%Y",tz="UTC")
        d <- data.frame(a=1:4)
        d[["a"]] <- x
        stopifnot(identical(class(d$a),class(x)),length(d$a)==4L,
                  identical(format(d$a,"%Y-%m-%d"),rep(c("1991-12-31","1992-12-31"),2)))
        rep.demo <- function(x, ...) {invisible(gc()); structure(7L, class="kept")}
        y <- rep(structure(c(a=1L,b=2L),class="demo"),length.out=stop("forced"))
        stopifnot(identical(y,structure(7L,class="kept")))
        n <- 0L
        tick <- function(x) {n <<- n+1L; invisible(gc()); x}
        z <- rep(tick(c(a=1L,b=2L)),length.out=tick(3L))
        stopifnot(identical(z,c(a=1L,b=2L,a=1L)), n==2L)
    "#,
        )
        .unwrap();
}
