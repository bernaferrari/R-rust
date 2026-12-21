#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn supersmoother_uses_r_comparison_and_coercion_dispatch() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        x <- 1:25
        y <- sin(x) + cos(x*.5)
        fit <- function(span) stats::supsmu(x, y, span=span)$y
        reference <- fit(.25)
        stopifnot(identical(round(reference[c(1,8,13,19,25)],7),
                            c(1.2789641,-.4747983,.5109574,-.5822369,.4473320)),
                  identical(fit(list(.25)),reference),
                  identical(fit("0.25"),reference),
                  identical(tryCatch(fit(list(-.5)),error=conditionMessage),
                            "'span' must be between 0 and 1."))
        seen <- character()
        Ops.frac <- function(e1,e2) {
            seen <<- c(seen,.Generic)
            invisible(gc())
            do.call(.Generic,list(unclass(e1),e2))
        }
        as.double.frac <- function(x,...) {
            seen <<- c(seen,"as.double")
            invisible(gc())
            .25
        }
        span <- structure(.55,class="frac")
        stopifnot(identical(fit(span),reference),
                  identical(seen,c("==","<",">","as.double")))
        as.double.frac <- function(x,...) stop("revoked")
        stopifnot(identical(tryCatch(fit(span),error=conditionMessage),"revoked"))
        rm(Ops.frac, as.double.frac)
        stopifnot(identical(fit(span),fit(.55)), !identical(fit(span),reference))
    "#,
        )
        .unwrap();
}

#[test]
fn short_supsmu_input_is_rejected_before_reading_boundary_values() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        short <- tryCatch(
            .Fortran(stats:::C_supsmu, 2L, 1.0, c(1,2), c(1,1), 1L,
                     0.25, 0.0, double(2), double(14), double(1)),
            error=conditionMessage)
        stopifnot(identical(short,"supsmu argument 2 needs at least 2 elements, received 1"))
        stopifnot(length(supsmu(1:10, 1:10)$y) == 10L)
    "#,
        )
        .unwrap();
}
