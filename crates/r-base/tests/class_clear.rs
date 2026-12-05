#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn zero_length_class_assignment_restores_implicit_class() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"show <- function(label, x) cat(label, paste(class(x), collapse=','), is.null(oldClass(x)), is.null(attr(x,'class')), '\n')
f <- 1:2; attr(f,'class') <- 'foo'; attr(f,'class') <- character(0); show('attr0',f)
f <- 1:2; class(f) <- 'foo'; class(f) <- character(0); show('class0',f)
f <- 1:2; oldClass(f) <- 'foo'; oldClass(f) <- character(0); show('old0',f)
"#,
        )
        .expect("class clearing probe");
    assert_eq!(
        output,
        concat!(
            "attr0 integer TRUE TRUE \n",
            "class0 integer TRUE TRUE \n",
            "old0 integer TRUE TRUE \n",
        )
    );
}
