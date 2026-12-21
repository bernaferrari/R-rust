#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn unnamed_par_arguments_report_one_based_positions() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
pdf(NULL)
warningsOf <- function(expr) {
    out <- character()
    withCallingHandlers(expr,warning=function(w) {
        out <<- c(out,conditionMessage(w))
        invokeRestart("muffleWarning")
    })
    out
}
stopifnot(identical(warningsOf({usr <- par("usr"); par(usr)}),
                    "argument 1 does not name a graphical parameter"),
          identical(warningsOf(par(las=1, list(cex=2))),
                    "argument 2 does not name a graphical parameter"),
          identical(warningsOf(par(1, "usr", 2)),
                    paste("argument", c(1,3), "does not name a graphical parameter")),
          identical(warningsOf(par(NA_character_)), '"NA" is not a graphical parameter'),
          !length(warningsOf(par(""))),
          !length(warningsOf(par(list(las=0)))))
"##,
        )
        .unwrap();
}
