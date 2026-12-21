#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn with_uses_existing_environment_but_list_bindings_are_values() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
v <- list(x=c(1))
e <- list2env(v)
with(e, x[[1]] <- 42)
stopifnot(identical(v$x,1),identical(e$x,42))
f <- function() {
   x <- 0L
   stopifnot(identical(with(e, {gc();x}), 42))
   with(e,x <- x + 1)
   stopifnot(identical(x,0L),identical(e$x,43))
}
f()
with(v, x <- 8)
stopifnot(identical(v$x,1))
"#,
        )
        .unwrap();
}

#[test]
fn language_diagnostics_distinguish_pairlists() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- quote(foo(1))
p <- as.pairlist(list(0L,2L,NA_integer_))
for (mode in c("double","integer","logical","complex","raw")) {
  f <- get(paste0("as.",mode))
  msg <- paste0("'language' object cannot be coerced to type '",mode,"'")
  stopifnot(identical(tryCatch(f(x),error=conditionMessage),msg),
            identical(tryCatch(as.vector(x,mode),error=conditionMessage),msg))
}
stopifnot(identical(as.double(p),c(0,2,NA_real_)),
          identical(as.integer(p),c(0L,2L,NA_integer_)),
          identical(as.logical(p),c(FALSE,TRUE,NA)),
          identical(as.logical(NULL),logical()),
          identical(as.character(x),c("foo","1")))
"#,
        )
        .unwrap();
}
