#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn rwishart_native_draw_shape_and_leading_values_match_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"set.seed(42)
x <- rWishart(2, 5, diag(3))
cat(paste(dim(x), collapse=','), typeof(x), paste(sprintf('%.17g', as.vector(x)[1:3]), collapse=','), identical(as.vector(x)[2], as.vector(x)[4]), '\n')
"#,
        )
        .expect("rWishart probe");
    // The two exact GNU transcripts exercise different rounding of the
    // normal inversion polynomial. See scripts/numerical_oracle.R.
    let expected = if r_core::support::extended::USE_EXTENDED {
        "3,3,2 double 8.8174195907109567,0.14218960644859638,-0.31512762538556183 TRUE \n"
    } else {
        "3,3,2 double 8.8174195907109567,0.14218960644859635,-0.31512762538556172 TRUE \n"
    };
    assert_eq!(output, expected);
}
