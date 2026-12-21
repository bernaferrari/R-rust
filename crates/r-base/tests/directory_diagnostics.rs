#![forbid(unsafe_code)]
use r_base::session::Session;
#[test]
fn validate_modes_and_report_directory_inputs() {
    for browser in [false, true] {
        if !browser && !cfg!(unix) {
            continue;
        }
        let mut session = Session::try_new().expect("initialize session");
        if browser {
            r_core::vfile::enable_browser_files(&mut session.heap);
        }
        session.eval_script(r##"
capture <- function(expr) {
  alerts <- character()
  value <- tryCatch(withCallingHandlers(expr,warning=function(w){
    alerts <<- c(alerts,conditionMessage(w))
    invokeRestart("muffleWarning")
  }),error=conditionMessage)
  list(value,alerts)
}
regular <- "'raw = FALSE' but '.' is not a regular file"
directory <- "cannot open file '.': it is a directory"
error <- "cannot open the connection"
stopifnot(identical(capture(file(".","rb")),list(error,c(regular,directory))),
          identical(capture(file(".","rb",raw=TRUE)),list(error,directory)))
for (make in list(gzfile,bzfile,xzfile)) {
  stopifnot(identical(capture(make(".","rb")),list(error,directory)))
}
r <- suppressWarnings(file("."))
stopifnot(identical(capture(open(r,"r")),list(error,directory)), !isOpen(r))
close(r)
p <- tempfile()
stopifnot(identical(capture(dir.create(p,mode="notmode")),list("'x' cannot be coerced to class \"octmode\"",character())),!dir.exists(p))
stopifnot(dir.create(p,mode="0700"), identical(as.character(file.info(p)$mode),"700"))
invisible(unlink(p,recursive=TRUE))
"##).unwrap();
    }
}
