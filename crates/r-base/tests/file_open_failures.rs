#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn open_remove_and_mkdir_issues_are_catchable_and_mufflable() {
    let mut session = Session::try_new().expect("initialize session");
    r_core::vfile::enable_browser_files(&mut session.heap);
    session.eval_script(r##"
capture <- function(expr) {
  alerts <- character()
  v <- tryCatch(withCallingHandlers(expr,warning=function(w){
    alerts <<- c(alerts,conditionMessage(w))
    invokeRestart("muffleWarning")
  }),error=conditionMessage)
  list(v,alerts)
}
p <- "absent-portable-test"
error <- "cannot open the connection"
message <- "cannot open file 'absent-portable-test': No such file or directory"
stopifnot(identical(capture(file(p,"r")),list(error,message)))
r <- file(p)
stopifnot(identical(capture(open(r,"rb")),list(error,message)),!isOpen(r))
close(r)
stopifnot(identical(capture(readLines(p)),list(error,message)),
          identical(capture(dir.create(".")),list(FALSE,"'.' already exists")),
          identical(capture(dir.create(".",FALSE,TRUE)),list(FALSE,character())),
          identical(capture(dir.create("absent-portable-test/sub")),list(FALSE,"cannot create dir 'absent-portable-test/sub', reason 'No such file or directory'")),
          identical(capture(file.remove(c(NA_character_,p))),list(c(FALSE,FALSE),"cannot remove file 'absent-portable-test', reason 'No such file or directory'")))

"##).unwrap();
}

#[test]
fn rejected_or_read_only_modes_preserve_existing_bytes() {
    for browser in [false, true] {
        let mut session = Session::try_new().expect("initialize session");
        if browser {
            r_core::vfile::enable_browser_files(&mut session.heap);
        }
        // Some native C libraries accept malformed write suffixes. Do
        // not let those extensions authorize truncation on any target.
        session
            .eval_script(
                r##"
original <- charToRaw("unique nonempty contents")
for (make in list(file,gzfile,bzfile,xzfile)) {
  for (deferred in c(FALSE,TRUE)) for (mode in c("q","badw","wtz","w+bb")) {
    p <- tempfile()
    writeBin(original,p)
    r <- NULL
    suppressWarnings(tryCatch({
      r <- make(p,if(deferred) "" else mode)
      if (deferred) open(r,mode)
    },error=function(e) NULL))
    if(!is.null(r)) close(r)
    stopifnot(identical(readBin(p,"raw",1024),original))
    invisible(unlink(p))
  }
}

"##,
            )
            .unwrap();
    }
}
