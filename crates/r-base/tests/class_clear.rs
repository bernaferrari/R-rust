#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn zero_length_class_assignment_restores_implicit_class() {
    let mut session = Session::try_new().expect("initialize session");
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

#[test]
fn class_assignment_coerces_atomic_storage_and_preserves_nonclass_attributes() {
    Session::try_new().expect("initialize session").eval_script(r#"
        i1 <- 1L; as(i1, "numeric") <- pi
        i2 <- 1L; as(i2, "double") <- pi
        stopifnot(identical(i1,3L), identical(i2,i1))
        x <- structure(c(a=1.4,b=2.3),foo="bar",class="foo")
        y <- x
        class(y) <- "integer"
        stopifnot(identical(y,structure(1:2,names=c("a","b"),foo="bar")), identical(class(x),"foo"))
        class(y) <- "numeric"
        stopifnot(is.integer(y),is.null(oldClass(y)))
        class(y) <- "double"
        stopifnot(is.double(y),is.null(oldClass(y)),identical(attr(y,"foo"),"bar"))
        x <- pi
        oldClass(x) <- "integer"
        stopifnot(is.double(x), identical(oldClass(x),"integer"))
        x <- pi
        attr(x,"class") <- "integer"
        stopifnot(is.double(x), identical(oldClass(x),"integer"))
        m <- matrix(1:4,2)
        class(m) <- c("matrix","array")
        stopifnot(is.null(oldClass(m)),identical(dim(m),c(2L,2L)))
        x <- c(0L,2L,NA_integer_)
        class(x) <- "logical"
        stopifnot(identical(x,c(FALSE,TRUE,NA)))
        x <- c("bad","7")
        withCallingHandlers(class(x) <- "integer",warning=function(w){invisible(gc());invokeRestart("muffleWarning")})
        stopifnot(identical(x,c(NA_integer_,7L)))

    "#).unwrap();
}
