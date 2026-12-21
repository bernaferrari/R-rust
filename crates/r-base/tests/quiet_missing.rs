#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn quiet_missing_values_keep_their_display_and_width() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
for (x in list(NA_real_, NA_real_ + 1, -(NA_real_ + 1))) {
    stopifnot(identical(format(x),"NA"), identical(sprintf("%g",x),"NA"),
              identical(format(c(x,1)),c("NA"," 1")),
              identical(capture.output(print(as.difftime(x,units="secs"))),
                        "Time difference of NA secs"),
              identical(format(complex(real=x,imaginary=2)), "NA"),
              identical(format(complex(real=2,imaginary=x)), "NA"))
}
stopifnot(identical(format(c(NaN,1)),c("NaN","  1")))
            "#,
        )
        .unwrap();
}
