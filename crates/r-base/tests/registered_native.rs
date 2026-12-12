#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn registered_native_symbols_preserve_authority_across_argument_evaluation() {
    Session::new().eval_script(r#"
s <- methods:::C_R_identC
stopifnot(identical(class(s$address), "RegisteredNativeSymbol"),
          identical(s$numParameters, 2L), .Call(s,"x","x"),
          .Call(s$address,"x","x"), .Call(unclass(s),"x","x"))
s$name <- "other"
s$numParameters <- 0L
seen <- 0L
stopifnot(.Call(s, {seen <<- seen+1L; "x"}, PACKAGE="ignored", "x"), seen == 1L)
shell <- unserialize(serialize(list(s$address, s$address), NULL))
stopifnot(identical(typeof(shell[[1]]), "externalptr"),
          identical(class(shell[[1]]), "RegisteredNativeSymbol"),
          identical(shell[[1]], shell[[2]], extptr.as.ref=TRUE),
          !identical(shell[[1]], s$address))
messageOf <- function(expr) tryCatch({force(expr); "unexpected success"}, error=conditionMessage)
stopifnot(
    identical(messageOf(.Call(s, {seen <<- seen+1L; "x"})),
              "Incorrect number of arguments (1), expecting 2 for 'R_identC'"),
    seen == 2L,
    identical(messageOf(.Call(s$address)), "Incorrect number of arguments (0), expecting 2 for 'R_identC'"),
    identical(messageOf(.C(stats:::C_multi_yw,1L,NAOK=TRUE)),
              "Incorrect number of arguments (1), expecting 10 for 'multi_yw'"),
    identical(messageOf(.Fortran(.F_dtrco,1L,DUP=FALSE)),
              "Incorrect number of arguments (1), expecting 6 for 'dtrco'"),
    identical(messageOf(.External(stats:::C_optim,1L)),
              "Incorrect number of arguments (1), expecting 7 for 'optim'"),
    identical(messageOf(.External2(stats:::C_optim,1L)),
              "Incorrect number of arguments (1), expecting 7 for 'optim'"),
    identical(messageOf(.Call(list("R_identC"),"x","x")),
              "first argument must be a string (of length 1) or native symbol reference"),
    identical(messageOf(.Call(unserialize(serialize(s,NULL)),"x","x")),
              "NULL value passed as symbol address"),
    identical(messageOf(.Call(.F_dtrco,1L)), "NULL value passed as symbol address"),
    identical(messageOf(.C(s,1L)), "NULL value passed as symbol address"),
    identical(messageOf(.External(s,1L)), "NULL value passed as symbol address"),
    identical(messageOf(.Fortran(s,1L)), "NULL value passed as symbol address"))
invisible(gc())
stopifnot(.Call(s$address,"x","x"))
"#).unwrap();
}

#[test]
fn loaded_providers_expose_registered_symbols_without_host_loading() {
    Session::new()
        .eval_script(
            r#"
dlls <- getLoadedDLLs()
dll <- dlls[["methods"]]
s <- getNativeSymbolInfo("R_identC", PACKAGE=dll, withRegistrationInfo=TRUE)
stopifnot(inherits(dlls,"DLLInfoList"), inherits(dll,"DLLInfo"),
          inherits(dll[["info"]],"DLLInfoReference"), inherits(dll[["handle"]],"DLLHandle"),
          inherits(s$address,"RegisteredNativeSymbol"), identical(s$numParameters,2L),
          .Call(s,"typed symbol","typed symbol"))
plain <- getNativeSymbolInfo("R_identC", PACKAGE=dll)
stopifnot(inherits(plain$address,"NativeSymbol"), .Call(plain$address,"x","x"))
syms <- getNativeSymbolInfo(c("R_identC","R_hasSlot"), PACKAGE=dll)
stopifnot(identical(names(syms),c("R_identC","R_hasSlot")))
regs <- getDLLRegisteredRoutines(dll)
stopifnot(identical(names(regs), c(".C",".Call",".Fortran",".External")),
          .Call(regs$.Call$R_identC,"x","x"))
fails <- function(expr) tryCatch({force(expr); FALSE}, error=function(e) TRUE)
stopifnot(fails(getNativeSymbolInfo("R_identC",PACKAGE="methods")),
          fails(getNativeSymbolInfo("R_identC",PACKAGE=dlls[["stats"]])),
          fails(getNativeSymbolInfo("R_identC",PACKAGE=unserialize(serialize(dll,NULL)))))
"#,
        )
        .unwrap();
}

#[test]
fn registered_native_controls_follow_eager_argument_evaluation() {
    Session::new().eval_script(r#"
messageOf <- function(expr) tryCatch({force(expr); "unexpected success"}, error=conditionMessage)
s <- methods:::C_R_identC
stopifnot(
    identical(messageOf(.Call(s,PACKAGE=3,stop("side"))),"side"),
    identical(messageOf(.Call(s,PACKAGE=3,"x","x")),"PACKAGE argument must be a single character string"),
    identical(messageOf(.C(stats:::C_multi_yw,1L,PACKAGE=1L)),"incorrect type (integer) of PACKAGE argument\n"),
    identical(messageOf(.C(stats:::C_multi_yw,1L,NAOK=NA)),"invalid 'naok' value"),
    identical(messageOf(.Fortran(.F_dtrco,1L,NAOK=NA)),"invalid 'naok' value"),
    identical(messageOf(.Fortran(.F_dtrco,NAOK=NA,stop("side"))),"side"))
warningsSeen <- character()
result <- withCallingHandlers(messageOf(.C(stats:::C_multi_yw,1L,ENCODING="unknown")),
    warning=function(w) { warningsSeen <<- c(warningsSeen,conditionMessage(w)); invokeRestart("muffleWarning") })
stopifnot(identical(warningsSeen,"ENCODING is defunct and will be ignored"),
          identical(result,"Incorrect number of arguments (1), expecting 10 for 'multi_yw'"))
"#).unwrap();
}
