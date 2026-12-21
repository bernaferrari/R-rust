use r_base::session::Session;

#[test]
fn parent_replacement_rejects_cycles_without_mutating_aliases() {
    Session::try_new()
        .expect("initialize session")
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
    Session::try_new()
        .expect("initialize session")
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

#[test]
fn remove_validates_unevaluated_dots_before_removing_bindings() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
e <- new.env(parent=emptyenv())
e$a <- e$b <- e$c <- 1
touched <- FALSE
msg <- tryCatch(rm(a,c("a","b"),envir=e), error=conditionMessage)
stopifnot(identical(msg, "... must contain names or character strings"),
          identical(ls(e), c("a","b","c")))
msg <- tryCatch(remove({ touched <- TRUE; "a" }, list={touched <- TRUE; "b"},envir=e),
                error=conditionMessage)
stopifnot(!touched,identical(ls(e),c("a","b","c")))
rm(a, "b", envir=e)
stopifnot(identical(ls(e), "c"))
rm(list="c",envir=e)
stopifnot(length(ls(e))==0)
local({ z <- 1; rm(z); stopifnot(!exists("z",inherits=FALSE)) })
inner <- new.env(parent=e)
e$x <- 12
rm("x",envir=inner,inherits=TRUE)
stopifnot(!exists("x",e,inherits=FALSE))
warning_text <- tryCatch(rm("absent",envir=e),warning=conditionMessage)
stopifnot(identical(warning_text,"object 'absent' not found"))
err <- function(expr) tryCatch(expr,error=conditionMessage)
stopifnot(identical(err(rm(list=1L)), "invalid first argument"),
          identical(err(rm(list="x",inherits=NA)), "invalid 'inherits' argument"),
          identical(err(rm(list="x",envir=1L)), "invalid 'envir' argument"),
          identical(err(rm(list="x",envir=NULL)), "use of NULL environment is defunct"))
"#,
        )
        .expect("remove validates unevaluated dots before removing bindings");
}
