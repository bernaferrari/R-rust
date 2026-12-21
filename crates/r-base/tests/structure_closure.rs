#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn structure_uses_the_base_attribute_assignment() {
    Session::try_new().expect("initialize session").eval_script(r#"
        stopifnot(is.function(structure), !is.primitive(structure))
        origin <- quote(attributes(.Data) <- c(attributes(.Data), attrib))
        e <- tryCatch(structure(1, 4, b = 2), error=identity)
        stopifnot(identical(conditionCall(e),origin),
                  identical(conditionMessage(e),"attempt to use zero-length variable name"))
        e <- tryCatch(structure(1, a = 2, 4), error=identity)
        stopifnot(identical(conditionCall(e),origin),
                  identical(conditionMessage(e),"all attributes must have names [2 does not]"))
        before <- pairlist(a=1,b=2)
        v <- structure(before, names=pairlist("u","v"))
        stopifnot(identical(names(before),c("a","b")), identical(names(v),c("u","v")))
        if (identical(Sys.getlocale("LC_CTYPE"), "C")) {
            seen <- NULL
            v <- withCallingHandlers(structure(before,names=pairlist("a","\u00e9")),warning=function(w){
                invisible(gc())
                seen <<- conditionCall(w)
                invokeRestart("muffleWarning")
            })
            stopifnot(identical(seen,origin),identical(names(v),c("a","<U+00E9>")))
        }
    "#).unwrap();
}

#[test]
fn empty_class_removes_an_earlier_class_in_the_same_assignment() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        x <- structure(1:3,class="test",m=1L)
        for (empty in list(character(),NULL)) {
            y <- structure(x,class=empty)
            stopifnot(is.null(attr(y,"class")),identical(attr(y,"m"),1L),identical(class(x),"test"))
            y <- 1:3
            attributes(y) <- list(class="test",class=empty)
            stopifnot(is.null(attr(y,"class")))
        }
    "#,
        )
        .unwrap();
}
