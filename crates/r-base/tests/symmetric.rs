#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn symmetry_honors_attributes_tolerances_and_complex_conjugation() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
## isSymmetric(<1x1-matrix>) and <0x0 matrix>  with dimnames
stopifnot(exprs = {
    ! isSymmetric(matrix(0, dimnames = list("A","b"))) # *non*-symmetric dimnames
      isSymmetric(matrix(0, dimnames = list("A","b")), check.attributes=FALSE) # dimn. not checked
    ## isSymmetric() gave TRUE wrongly in R versions 3.4.0 -- 3.5.x
    ! isSymmetric(matrix(1, dimnames = list("A", NULL)))
    ! isSymmetric(matrix(1, dimnames = list(NULL, "A")))
      isSymmetric(matrix(1, dimnames = list(NULL, "A")), check.attributes=FALSE)
      isSymmetric(matrix(1))
      isSymmetric(matrix(1,  dimnames = list("a", "a")))
      isSymmetric(matrix(1,  dimnames = list(NULL, NULL)))
      isSymmetric(matrix(,0,0, dimnames=list(NULL, NULL)))
      isSymmetric(matrix(,0,0))
})
isSymmetric.marker <- function(object,...) 91L
stopifnot(identical(isSymmetric(structure(1,class="marker")),91L))
a <- matrix(c(1,2+1e-12,2,1),2)
b <- matrix(c(1,2+1i,2-1i,1),2)
stopifnot(!isSymmetric(a),isSymmetric(a,tol=1e-9), isSymmetric(b), !isSymmetric(b,trans="T"),
          !isSymmetric(matrix(1,0,2)),!isSymmetric(matrix(1,2,0)))
 "#,
        )
        .unwrap();
}
