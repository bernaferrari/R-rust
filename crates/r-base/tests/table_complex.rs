#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn infer_complex_table_columns_before_falling_back_to_factors() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
            d <- read.table(text=c("C","1.1+0i","NA","3"),header=TRUE,stringsAsFactors=TRUE)
            stopifnot(identical(d$C, c(1.1+0i, NA_complex_, 3+0i)))
            convert <- function(x, ...) type.convert(x, as.is=TRUE, ...)
            stopifnot(identical(convert(c("2,3-2,5i", "1", NA), dec=","),
                                c(2.3-2.5i, 1+0i, NA_complex_)),
                      identical(convert(c("1 +2i", "2i", "1e-2+2e+3i")),
                                c(1+2i, 2i, 0.01+2000i)))
            for (token in c("i", "+i", "1+ 2i", "1+2ix", "TRUE", "café"))
                stopifnot(identical(convert(c(token,"3i")), c(token,"3i")))
            "#,
        )
        .expect("GNU complex type inference");
}
