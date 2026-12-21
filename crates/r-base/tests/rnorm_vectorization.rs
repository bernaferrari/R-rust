#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn rnorm_recycles_parameters_and_preserves_infinite_means() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"x <- rnorm(2, mean=c(-Inf,Inf))
cat('inf:', identical(x, c(-Inf,Inf)), '\n', sep='')
cat('recycle:', paste(rnorm(4, mean=c(10,20), sd=0), collapse='|'), '\n', sep='')
cat('uneven:', paste(rnorm(3, mean=c(10,20), sd=0), collapse='|'), '\n', sep='')
"#,
        )
        .expect("rnorm vectorization probe");
    assert_eq!(output, "inf:TRUE\nrecycle:10|20|10|20\nuneven:10|20|10\n");
}
