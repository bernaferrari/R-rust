#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn mixed_logical_results_preserve_missing_values_and_numeric_type() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"
print(sapply(c(TRUE,FALSE), function(x) if (x) NA else 1))
print(sapply(1:3, function(i) if (i==2) NA else i))
print(vapply(1:3, function(i) if (i==2) NA else i, numeric(1)))
print(sapply(1:3, function(i) if (i==2) NA else i+0.5))
print(identical(sapply(1:3, function(i) if(i==2) NA else i), c(1L,NA_integer_,3L)))
print(identical(sapply(1:3, function(i) if(i==1) TRUE else i), c(1L,2L,3L)))
"#,
        )
        .unwrap();
    assert_eq!(
        output,
        r#"[1] NA  1
[1]  1 NA  3
[1]  1 NA  3
[1] 1.5  NA 3.5
[1] TRUE
[1] TRUE
"#
    );
}
