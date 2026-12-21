#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn cat_uses_the_active_scientific_penalty_for_real_and_complex_values() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
## format(x, scientific = FALSE)  for large x
xMAX <- .Machine$double.xmax
ch <- format(xMAX, scientific = 400) # << scientific as 'scipen'
op <- options(digits=1, scipen = 303)
co <- capture.output(cat(xMAX))
options(op)# back to normal
stopifnot(exprs = {
    nchar(ch) == 309
    identical(ch, co)
    ch == format(xMAX, scientific=FALSE)
})## format(*, scientific=FALSE) was "not obeyed" in R < 4.0.0
op <- options(digits=7, scipen=99)
stopifnot(identical(capture.output(cat(1e-5,1e7,1e-5+1e7i)), "0.00001 10000000 0.00001+10000000i"))
options(scipen=-9)
stopifnot(identical(capture.output(cat(123,1.25,NA_real_,Inf)), "1.23e+02 1.25e+00 NA Inf"))
options(op)
"#,
        )
        .unwrap();
}
