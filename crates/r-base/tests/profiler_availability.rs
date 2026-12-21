#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn registered_profilers_report_disabled_support_after_argument_evaluation() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
msg <- function(x) tryCatch({ force(x); "unexpected success" }, error=conditionMessage)
p <- tempfile()
memory <- "memory profiling is not available on this system"
stopifnot(!capabilities("profmem"), identical(msg(Rprofmem(p)), memory),
          identical(msg(Rprofmem(NULL)), memory), !file.exists(p))
n <- 0L
mark <- function(v) { n <<- n + 1L; invisible(gc()); v }
stopifnot(identical(msg(Rprofmem(mark(p), mark(FALSE), mark(0))), memory),
          n == 3L, !file.exists(p),
          identical(msg(Rprofmem(p, threshold=stop("before profiling"))), "before profiling"),
          identical(msg(.External(utils:::C_Rprofmem)),
                    "Incorrect number of arguments (0), expecting 3 for 'Rprofmem'"),
          identical(msg(.External(utils:::C_Rprof)),
                    "Incorrect number of arguments (0), expecting 10 for 'Rprof'"))
stopifnot(identical(msg(.External(utils:::C_Rprofmem, "", , FALSE)), "argument 3 is empty"))
profiling <- "R profiling is not available on this system"
stopifnot(!capabilities("Rprof"), identical(msg(Rprof(p, event="cpu")), profiling),
          identical(msg(Rprof(p, event="elapsed")), profiling),
          identical(msg(Rprof(NULL)), profiling), !file.exists(p),
          identical(msg(Rprof(p, interval=stop("before profiling"))), "before profiling"),
          identical(sum(1:3), 6L))
"#,
        )
        .unwrap();
}
