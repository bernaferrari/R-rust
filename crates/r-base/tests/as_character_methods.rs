#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn base_character_methods_are_registered_and_coerce_without_redispatch() {
    Session::try_new().expect("initialize session").eval_script(r#"
        tab <- get(".__S3MethodsTable__.", asNamespace("base"))
        for (name in c("as.character.factor", "as.character.default", "summary.default")) {
            method <- get(name, envir=baseenv(), inherits=FALSE)
            stopifnot(typeof(method)=="closure", identical(environment(method),asNamespace("base")),
                      identical(get(name,envir=tab,inherits=FALSE),method))
        }
        stopifnot("asCharacterFactor" %in% .Internal(builtins(TRUE)))
        x <- factor(c("b","a",NA,"b"))
        names(x) <- letters[1:4]
        expected <- c("b","a",NA,"b")
        stopifnot(identical(as.character(x), expected),
                  identical(as.character.default(x), expected),
                  identical(as.character.factor(x), expected),
                  identical(.Internal(asCharacterFactor(x)),expected),
                  identical(as.character.factor(ordered(x)),expected))
        err <- function(x) tryCatch(x, error=conditionMessage)
        stopifnot(identical(err(as.character.factor(1L)), "attempting to coerce non-factor"),
                  identical(err(as.character.factor(structure(c(1L,5L),levels="a",class="factor"))), "malformed factor"),
                  identical(err(as.character.factor(structure(0L,levels="a",class="factor"))), "malformed factor"),
                  identical(err(.Internal(asCharacterFactor(y=x))),"supplied argument name 'y' does not match 'x'"))
        z <- structure(1:2,class="custom")
        as.vector.custom <- function(x,mode) paste("vector",mode)
        as.character.custom <- function(x,...) paste("custom", NextMethod())
        stopifnot(identical(as.character.default(z),"vector character"),
                  identical(as.character(z),"custom vector character"))
        calls <- 0L
        as.character({calls <- calls + 1L; z})
        stopifnot(calls == 1L)
    "#).unwrap();
}

#[test]
fn registered_default_does_not_hide_formal_character_methods() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        invisible(setClass("MyCode", slots=c(text="character")))
        invisible(setMethod("as.character","MyCode",function(x) paste0("code-",x@text)))
        obj <- new("MyCode",text="A")
        stopifnot(identical(as.character(obj),"code-A"))
    "#,
        )
        .unwrap();
}
