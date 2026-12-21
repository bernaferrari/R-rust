use r_base::session::Session;

#[test]
fn dataframe_comparisons_distinguish_automatic_and_explicit_rows() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
d <- data.frame(1:10)
for (kind in 1:4) {
    if (kind == 2L) row.names(d) <- 1:10
    if (kind == 3L) row.names(d) <- 10:1
    if (kind == 4L) row.names(d) <- letters[1:10]
    expected <- if(kind == 1L) NULL else row.names(d)
    for (m in list(d > list(5), d > 5, 5 < d, d > d)) {
        stopifnot(identical(dimnames(m), list(expected, "X1.10")))
    }
    stopifnot(identical(.row_names_info(d + 1L), .row_names_info(d)))
}
"#,
        )
        .unwrap();
}
