use r_base::session::Session;

#[test]
fn parent_replacement_rejects_cycles_without_mutating_aliases() {
    Session::new()
        .eval_script(
            r#"
        root <- new.env(parent=emptyenv())
        leaf <- root
        for (i in 1:128) leaf <- new.env(parent=leaf)
        check <- function(a,b) tryCatch({parent.env(a) <- b; TRUE}, error=conditionMessage)
        msg <- "cycles in parent chains are not allowed"
        stopifnot(identical(check(root,root),msg),identical(check(root,leaf),msg),
                  identical(parent.env(root),emptyenv()))
        stopifnot(identical(check(asNamespace("base"),NULL),
                            "can not set the parent environment of a namespace"),
                  identical(check(parent.env(asNamespace("stats")),NULL),
                            "can not set the parent environment of package imports"))
        target <- .Internal(`parent.env<-`(new.env(), {gc(); root}))
        stopifnot(identical(parent.env(target),root))
    "#,
        )
        .unwrap();
}

#[test]
fn parent_internal_arity_and_s4_environment_access() {
    Session::new()
        .eval_script(
            r#"
        setClass("BoxedEnvironment", contains="environment")
        obj <- new("BoxedEnvironment",new.env(parent=globalenv()))
        y <- new.env()
        parent.env(obj) <- y
        stopifnot(isS4(obj),identical(parent.env(obj),y),
                  identical(tryCatch({parent.env(y) <- obj},error=conditionMessage),
                            "cycles in parent chains are not allowed"),
                  identical(tryCatch(.Internal(parent.env()),error=conditionMessage),
                            "0 arguments passed to .Internal(parent.env) which requires 1"))
    "#,
        )
        .unwrap();
}
