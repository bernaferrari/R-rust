#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn table_subsetting_and_arbitrary_array_margins() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
            x <- table(v=c("a","b","a"))
            stopifnot(identical(x[[2]], 1L), identical(x[1], c(a=2L)),
                      identical(as.vector(addmargins(x)), c(2,1,3)),
                      identical(dimnames(addmargins(x)), list(v=c("a","b","Sum"))))
            a <- array(1:8, c(2,2,2), dimnames=list(a=c("A","B"),b=c("C","D"),z=c("X","Y")))
            out <- addmargins(a,c(3,1))
            stopifnot(identical(dim(out), c(3L,2L,3L)), out["Sum","D","Sum"] == 22)
            span <- addmargins(a,1,list(list(Min=min,Max=max)))
            stopifnot(span["Min","C","X"] == 1, span["Max","D","Y"] == 8,
                      addmargins(a,2,FUN=mean)["A","mean","X"] == 2)
            "#,
        )
        .expect("table and multidimensional margins");
}
