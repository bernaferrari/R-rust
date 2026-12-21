#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn unlist_preserves_logical_and_raw_lattice() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"cat(typeof(unlist(list(TRUE, TRUE))), '\n')
cat(typeof(unlist(list(TRUE))), '\n')
cat(typeof(unlist(list(as.raw(1), as.raw(2)))), '\n')
cat(typeof(unlist(list(as.raw(1), TRUE))), '\n')
cat(typeof(unlist(list(TRUE, 1L))), '\n')
"#,
        )
        .expect("unlist lattice probe");
    assert_eq!(output, "logical \nlogical \nraw \nlogical \ninteger \n");
}

#[test]
fn rep_and_rep_int_preserve_factor_class_and_levels() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"f <- factor(c('a','b'), levels=c('b','a','c'))
r <- rep.int(f, c(2,2))
cat(paste(class(r),collapse=','), paste(levels(r),collapse=','), '\n')
r2 <- rep(f, 2)
cat(is.factor(r2), typeof(r2), '\n')
o <- ordered(c('a','b'), levels=c('a','b','c'))
r3 <- rep.int(o, 2)
cat(paste(class(r3),collapse=','), '\n')
"#,
        )
        .expect("rep factor lattice probe");
    assert_eq!(output, "factor b,a,c \nTRUE integer \nordered,factor \n");
}

#[test]
fn tapply_vector_valued_results_form_list_array() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"t <- tapply(1:4, c(1,1,2,2), as.vector)
cat(typeof(t), length(t), length(t[[1]]), '\n')
u <- unstack(stack(list(a = 1:2, b = 3:4)))
cat(paste(u$a, collapse=','), paste(u$b, collapse=','), paste(names(u),collapse=','), nrow(u), '\n')
"#,
        )
        .expect("tapply list-array probe");
    assert_eq!(output, "list 2 2 \n1,2 3,4 a,b 2 \n");
}
