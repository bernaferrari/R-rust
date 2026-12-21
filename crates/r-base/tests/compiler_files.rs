#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn compiler_exports_and_files_use_the_session_filesystem() {
    let mut session = Session::try_new().expect("initialize session");
    r_core::vfile::enable_browser_files(&mut session.heap);
    session.eval_script(r##"
library(compiler)
public <- c("cmpfun","cmpfile","loadcmp","compile","disassemble",
            "enableJIT","compilePKGS","getCompilerOption","setCompilerOptions")
stopifnot(setequal(getNamespaceExports("compiler"),public),
          setequal(ls("package:compiler"),public),
          is.function(compiler:::bcDecode),
          inherits(try(compiler::bcDecode,silent=TRUE),"try-error"))
writeLines(c("x <- 4L","y <- x","x <- 7L"),"script.R")
for (a in c(TRUE,FALSE)) for (v in 2:3) {
    cmpfile("script.R", ascii=a, version=v)
    file <- "script.Rc"
    magic <- if (a) "RDA" else "RDX"
    stopifnot(identical(readBin(file,"raw",5L),charToRaw(paste0(magic,v,"\n"))))
    forms <- .Internal(load.from.file(file))
    stopifnot(identical(vapply(forms,typeof,""),rep("bytecode",3)),
              identical(.Internal(disassemble(forms[[1L]]))[[3L]][[1L]],quote(x <- 4L)))
    e <- new.env()
    invisible(gc())
    loadcmp(file, envir=e)
    stopifnot(identical(e$x,7L),identical(e$y,4L))
}
msg <- function(expr) tryCatch(force(expr),error=conditionMessage)
stopifnot(identical(msg(cmpfile("script.R","script.R")), "input and output file names are the same"),
          identical(msg(cmpfile("script.R",env=new.env())), "'env' must be a top level environment"),
          identical(msg(loadcmp("absent.Rc")), "file 'absent.Rc' does not exist"),
          inherits(try(loadcmp("script.R"),silent=TRUE),"try-error"))
writeLines(character(),"empty.R")
stopifnot(is.null(suppressWarnings(cmpfile("empty.R"))),!file.exists("empty.Rc"))
"##).unwrap();
}
