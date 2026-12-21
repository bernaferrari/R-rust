#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn expressions_and_lists_keep_one_unevaluated_label_per_element() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- expression(first=alpha, second=beta+1, f(a=1,b=2), stop("not evaluated"))
s <- c("alpha","beta + 1","f(a = 1, b = 2)",'stop("not evaluated")')
stopifnot(identical(toString(expression(2)),"2"),
          identical(toString(expression()),""),
          identical(paste(expression()),character()),
          identical(paste(x),s), identical(paste0(x,"!"),paste0(s,"!")),
          identical(toString(x),paste(s,collapse=", ")),
          identical(toString(x,width=8),"alph...."),
          identical(paste(expression("x", NA_character_, NULL)),c("x","NA","NULL")),
          identical(paste(quote(x+y)), c("+","x","y")),
          identical(paste(as.name("a b")),"a b"),
          identical(toString(pairlist(x=1:3,y="a")),"1:3, a"),
          identical(paste(list(1:3,NULL,list(1,2))),c("1:3","NULL","list(1, 2)")))
options(OutDec=",",scipen=999L)
stopifnot(identical(paste(1.05,1e9), "1,05 1000000000"))
"#,
        )
        .unwrap();
}

#[test]
fn object_columns_preserve_method_errors_and_recycle_zero_short_circuits() {
    Session::try_new().expect("initialize session").eval_script(r#"
as.character.label <- function(x,...) {gc(); c("left","right")}
as.character.invalid <- function(x,...) 3L
as.character.broken <- function(x,...) stop("dispatched")
x <- structure(expression(a, b + 1), class="label")
y <- structure(expression(a, b + 1), class="invalid")
z <- structure(expression(a, b + 1), class="broken")
stopifnot(identical(toString(x),"left, right"),
          identical(paste(x,expression(a,b),x), c("left a left", "right b right")),
          identical(paste(structure("unchanged",class="label")),"unchanged"),
          identical(paste0(expression(),z,recycle0=TRUE),character()),
          identical(tryCatch(toString(z),error=conditionMessage),"dispatched"),
          identical(tryCatch(paste(y),error=conditionMessage),"non-string argument to .Internal(paste)"),
          identical(tryCatch(paste0(y),error=conditionMessage),"non-string argument to .Internal(paste0)"))
"#).unwrap();
}

#[test]
fn paste_rejects_environment_sentinels_and_nonvector_functions() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
for (value in list(emptyenv(), baseenv(), globalenv(), new.env()))
    stopifnot(identical(tryCatch(toString(value), error=conditionMessage),
                        "environments cannot be coerced to other types"))
stopifnot(identical(tryCatch(paste(`if`), error=conditionMessage),
                    "cannot coerce type 'special' to vector of type 'character'"),
          identical(tryCatch(paste(sum), error=conditionMessage),
                    "cannot coerce type 'builtin' to vector of type 'character'"))
"#,
        )
        .unwrap();
}
