#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn complex_axis_limits_preserve_directed_zero() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"extremes <- c(1000, -1000, Inf, -Inf)
for (s in c(1,-1)) {
    zero <- s / Inf
    x <- complex(real=extremes, imaginary=zero)
    y <- complex(real=zero, imaginary=extremes)
    stopifnot(all(1 / Im(sinh(x)) == s * Inf),
              all(1 / Re(sin(y)) == s * Inf),
              all(1 / Im(cosh(x)) == s * sign(extremes) * Inf),
              all(1 / Im(cos(y)) == -s * sign(extremes) * Inf),
              all(Re(sinh(x)) == sign(extremes) * Inf),
              all(Im(sin(y)) == sign(extremes) * Inf),
              all(Re(cosh(x)) == Inf),
              all(Re(cos(y)) == Inf))
}
x <- complex(real=c(Inf,-Inf,NaN), imaginary=0)
y <- complex(real=0, imaginary=c(Inf,-Inf,NaN))
suppressWarnings(stopifnot(all(Im(sin(x)) == 0), all(Im(cos(x)) == 0), all(Re(sinh(y)) == 0),
          all(Im(cosh(y)) == 0), all(is.nan(Re(sin(x)))), all(is.nan(Re(cos(x)))),
          all(is.nan(Im(sinh(y)))), all(is.nan(Re(cosh(y))))))
"#,
        )
        .unwrap();
}

#[test]
fn fresh_nan_warns_once_per_complex_trig_call() {
    let output=Session::try_new().expect("initialize session").eval_script(r#"for (f in list(sin,cos,sinh,cosh)) {
    for (x in list(complex(real=c(Inf,Inf,-Inf)), complex(imaginary=c(Inf, Inf)), complex(real=c(NaN,NA)), complex(imaginary=c(NaN, NA)))) {
        invisible(withCallingHandlers(f(x),warning=function(w) {
            cat(conditionMessage(w), deparse(conditionCall(w)), "\n", sep="|")
            invokeRestart("muffleWarning")
        }))
    }
}
"#).unwrap();
    assert_eq!(
        output,
        r#"NaNs produced in function "sin"|f(x)|
NaNs produced in function "cos"|f(x)|
NaNs produced in function "sinh"|f(x)|
NaNs produced in function "cosh"|f(x)|
"#
    );
}

#[test]
fn complex_logarithms_and_gamma_family_do_not_use_hyperbolic_tangent() {
    let output = Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"for (f in list(log10, log2)) {
    base <- if (identical(f, log2)) 2 else 10
    z <- structure(c(1i, -1i, -1, 1+1i, base), names=letters[1:5], tag="abc")
    stopifnot(isTRUE(all.equal(as.vector(f(z)), as.vector(log(z) / log(base)))),
              identical(attributes(f(z)), attributes(z)),
              identical(f(structure(complex(), tag=1)), complex()),
              identical(f(NA_complex_), NA_complex_))
    z <- complex(real=c(0, Inf, NA, NaN), imaginary=c(0, 0, Inf, 0))
    w <- withCallingHandlers(f(z), warning=function(w) {
        cat(conditionMessage(w), "\n", sep="")
        invokeRestart("muffleWarning")
    })
    stopifnot(identical(Re(w), c(-Inf, Inf, Inf, NaN)), all(is.nan(Im(w))))
}
for (f in list(gamma, lgamma, digamma, trigamma, factorial, lfactorial)) {
    for (z in list(complex(), 1i, NA_complex_)) {
        msg <- tryCatch(f(z), error=conditionMessage)
        stopifnot(identical(msg, "unimplemented complex function"))
    }
}
"#,
        )
        .unwrap();
    assert_eq!(
        output,
        r#"NaNs produced in function "log10"
NaNs produced in function "log2"
"#
    );
}

#[test]
fn factorial_wrappers_keep_the_gamma_call_in_errors() {
    let output = Session::try_new().expect("initialize session")
        .eval_script(
            r#"stopifnot(is.function(factorial), typeof(factorial)=="closure", typeof(lfactorial)=="closure",
          identical(formals(factorial), formals(function(x) NULL)), identical(formals(lfactorial), formals(function(x) NULL)))
x <- c(a=1,b=3,c=5)
stopifnot(identical(factorial(x), gamma(x+1)), identical(lfactorial(x), lgamma(x+1)))
for(f in list(factorial,lfactorial)) {
   err <- tryCatch(f(1i),error=identity)
   stopifnot(identical(conditionMessage(err),"unimplemented complex function"))
   cat(deparse(conditionCall(err)), "\n", sep="")
}
"#,
        )
        .unwrap();
    assert_eq!(output, "gamma(x + 1)\nlgamma(x + 1)\n");
}

#[test]
fn logarithm_base_preserves_component_limits() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"for (f in list(log2, log10)) {
    big <- .Machine$double.xmax
    tiny <- .Machine$double.xmin * .Machine$double.eps
    pair <- complex(real=c(big, tiny), imaginary=c(big, tiny))
    stopifnot(all(is.finite(f(pair))))
    z <- complex(real=c(NA,NaN,Inf,NA,NA,1,NA,NaN), imaginary=c(NaN,NA,NA,Inf,1,NA,NA,NaN))
    w <- f(z)
    stopifnot(identical(Re(w), c(NA,NaN,Inf,Inf,NA,NA,NA,NaN)),
              identical(Im(w), c(NA,NaN,NaN,NaN,NA,NA,NA,NaN)))
}
"#,
        )
        .unwrap();
}
