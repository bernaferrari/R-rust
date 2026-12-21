#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn compiled_missing_formal() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
err <- function(x) tryCatch(force(x),error=identity)
verify <- function(e, kind, name, call) {
    stopifnot(identical(class(e), c(kind, "missingArgError", "error", "condition")),
              identical(e$name, name), identical(conditionCall(e),call))
}
verify(err(rep.int(,2)), "getvarError", quote(x), quote(rep.int(,2)))
alias <- rep.int
verify(err(alias(1:2,)), "getvarError", quote(times), quote(alias(1:2,)))
verify(err(rep_len()), "getvarError", quote(x), quote(rep_len()))
verify(err(lengths()), "getvarError", quote(x), quote(lengths()))
verify(err(identity()), "getvarError", quote(x), quote(identity()))
plain <- function(x) .Internal(rep.int(x, 2))
environment(plain) <- asNamespace("base")
verify(err(plain()), "evalError", quote(x), quote(plain()))
forward <- function(x) rep.int(x, 1L)
verify(err(forward()), "evalError", quote(x), quote(forward()))
compiled <- compiler::cmpfun(function(x) x)
verify(err(compiled()), "getvarError", quote(x), quote(compiled()))
verify(err(eval(quote(expr=))),"evalError",NULL,quote(eval(quote(expr=))))
"##,
        )
        .unwrap();
}

#[test]
fn compiler_leaf_layout_and_package_serialization() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
local({
    x <- 27L
    check <- function(expr, words, value) {
        code <- compiler::compile(expr)
        parts <- .Internal(disassemble(code))
        index <- parts[[3L]][[2L]]
        stopifnot(typeof(code) == "bytecode", identical(parts[[2L]], words),
                  identical(parts[[3L]][[1L]], expr),
                  identical(class(index), "expressionsIndex"),
                  identical(as.integer(index), c(NA_integer_, rep(0L, length(words)-1L))),
                  identical(eval(code, environment()), value),
                  identical(eval(unserialize(serialize(code, NULL)), environment()), value))
    }
    check(quote(x), c(12L,20L,0L,1L), 27L)
    check(NA, c(12L,16L,0L,1L), NA)
    check(NULL, c(12L,17L,1L), NULL)
    check(TRUE, c(12L,18L,1L), TRUE)
    check(FALSE, c(12L,19L,1L), FALSE)
    f <- function(x) x
    g <- compiler::cmpfun(f)
    stopifnot(typeof(.Internal(bodyCode(g))) == "bytecode", g(41L) == 41L)
    old <- compiler::compilePKGS(TRUE)
    copy <- unserialize(serialize(f, NULL))
    invisible(compiler::compilePKGS(old))
    stopifnot(typeof(.Internal(bodyCode(copy))) == "bytecode",
              typeof(.Internal(bodyCode(f))) == "symbol", copy(52L) == 52L)
})
"#,
        )
        .unwrap();
}

#[test]
fn compiler_options_respect_jit_and_update_atomically() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
local({
    get <- compiler::getCompilerOption
    set <- compiler::setCompilerOptions
    jit <- compiler::enableJIT
    old <- jit(0L)
    original <- set(optimize=1L, suppressAll=FALSE)
    stopifnot(identical(original, list(optimize=2, suppressAll=TRUE)),
              identical(get("optimize", list(optimize=3L)), 3L),
              inherits(tryCatch(jit(3L), error=identity), "error"), jit(-1L) == 0L)
    set(optimize=3L)
    jit(3L)
    stopifnot(inherits(tryCatch(set(suppressAll=TRUE, optimize=0), error=identity), "error"),
              identical(get("suppressAll"), FALSE), get("optimize") == 3L)
    set(optimize=2L, suppressAll=TRUE)
    invisible(jit(old))
})
"#,
        )
        .unwrap();
}
