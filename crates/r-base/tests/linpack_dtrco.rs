#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn triangular_condition_estimates_keep_tags_and_padded_columns() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
stopifnot(identical(.F_dtrco$numParameters,6L),
          identical(class(.F_dtrco), c("FortranRoutine","NativeSymbolInfo")))
x <- matrix(c(1,0,1,2),2)
out <- .Fortran(.F_dtrco,x,2L,2L,r=double(1),z={gc();double(2)},1L)
stopifnot(identical(out[[1]],x), identical(out$r,1/3),
          identical(out$z,c(.75,-.25)), identical(names(out),c("","","","r","z","")))
plain <- .Fortran(.F_dtrco,x,2L,2L,double(1),double(2),1L)
stopifnot(is.null(names(plain)), identical(plain,unname(out)))
pad <- rbind(x,c(8,9))
lo <- .Fortran(.F_dtrco,pad,3L,2L,c(0,42),c(0,0,42),0L)
stopifnot(identical(lo[[4]][2],42),identical(lo[[5]][3],42),
          identical(lo[[1]],pad),identical(lo[[4]][1],0.6000000000000001))
stopifnot(identical(kappa(x,method="direct",triangular=TRUE),3))
"##,
        )
        .unwrap();
}

#[test]
fn malformed_dtrco_buffers_fail_before_access_and_allow_recovery() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
check <- function(...) {
    stopifnot(inherits(try(.Fortran(.F_dtrco, ...), silent=TRUE), "try-error"))
}
check(1,1L,2L,0,double(2),1L)
check(1,2L,2L,0,double(2),1L)
check(1,1L,1L,double(0),0,1L)
check(1,1L,1L,0,double(0),1L)
check(1,1L,1L,0L,0,1L)
check(1,-1L,1L,0,0,1L)
check(1,1L,1L,0,0)
check(1,.Machine$integer.max,.Machine$integer.max,0,0,1L)
stopifnot(identical(.Fortran(.F_dtrco,1,1L,1L,0,0,1L)[[4]],1))
"##,
        )
        .unwrap();
}
