#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn registered_native_symbols_preserve_authority_across_argument_evaluation() {
    Session::try_new().expect("initialize session").eval_script(r#"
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
    Session::try_new()
        .expect("initialize session")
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
    Session::try_new().expect("initialize session").eval_script(r#"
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

#[test]
fn source_routines_share_one_provider_without_sharing_declarations() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
library(splines)
dll <- getLoadedDLLs()[["splines"]]
regs <- getDLLRegisteredRoutines(dll)$.Call
stopifnot(identical(names(regs), c("spline_basis", "spline_value")),
          identical(unname(vapply(regs, function(x) x$numParameters, integer(1L))), 4:5))
for (routine in regs) {
    stopifnot(identical(routine$dll[["info"]], dll[["info"]]),
              identical(routine$dll[["handle"]], dll[["handle"]]))
}
invisible(gc())
s <- getNativeSymbolInfo("spline_value", PACKAGE=regs$spline_basis$dll, withRegistrationInfo=TRUE)
stopifnot(identical(s$numParameters, 5L),
          identical(tryCatch(.Call(s, 1L), error=conditionMessage),
                    "Incorrect number of arguments (1), expecting 5 for 'spline_value'"))
"#,
        )
        .unwrap();
}

#[test]
fn empty_arguments_and_control_tags_are_checked_before_invocation() {
    Session::try_new().expect("initialize session").eval_script(r#"
s <- methods:::C_R_identC
msg <- function(x) tryCatch({force(x); "unexpected success"}, error=conditionMessage)
stopifnot(identical(msg(.Call()), "'.NAME' is missing"),
          identical(msg(.Call(, "x", "x")), "argument 1 is empty"),
          identical(msg(.Call(s, "x", )), "argument 3 is empty"),
          identical(msg(.Call(s, , stop("later"))), "argument 2 is empty"),
          identical(msg(.Call(s, stop("first"), )), "first"),
          identical(msg(.Call(.NAME=s, "x", "x")), "the first argument should not be named"),
          identical(msg(.Call(.NAME=s, stop("side"))), "side"),
          identical(msg(.Fortran(.F_dtrco, )), "argument 2 is empty"),
          identical(msg(.External(stats:::C_optim, )), "argument 2 is empty"),
          identical(msg(.C(stats:::C_multi_yw, )), "argument 2 is empty"),
          identical(msg(do.call(.Call, c(list(s), as.list(1:66)))),
                    "too many arguments in foreign function call"),
          identical(msg(.Call(s, PACKAGE="a", PACKAGE="b", "x", "x")),
                    "Incorrect number of arguments (3), expecting 2 for 'R_identC'"))
warned <- character()
withCallingHandlers({
    stopifnot(identical(msg(.Call(s, "x", "x", PACKAGE="a", PACKAGE="b")),
                        "Incorrect number of arguments (0), expecting 2 for 'R_identC'"),
              .Call(s, PACKAGE="a", "x", PACKAGE="b", "x"),
              identical(msg(.C(stats:::C_multi_yw, NAOK=NA, NAOK=TRUE)),
                        "Incorrect number of arguments (0), expecting 10 for 'multi_yw'"),
              identical(msg(.Fortran(.F_dtrco, DUP=TRUE, DUP=TRUE)),
                        "Incorrect number of arguments (0), expecting 6 for 'dtrco'"))
}, warning=function(w) {
    warned <<- c(warned, conditionMessage(w))
    invokeRestart("muffleWarning")
})
stopifnot(identical(warned, paste0("'", c("PACKAGE","PACKAGE","NAOK","DUP"), "' used more than once")))
"#).unwrap();
}

#[test]
fn registered_double_adapters_refuse_float_buffers_before_projection() {
    // Only the valid doubles are GNU oracle cases. Passing float storage
    // to an actual double* routine would violate the native ABI.
    Session::try_new().expect("initialize session").eval_script(r#"
f <- function(x,out) .Fortran(.F_dtrco,x,1L,1L,out,0,1L)[[4L]]
lloyd <- function(x,work) .C(stats:::C_kmeans_Lloyd,x,2L,1L,0,1L,integer(2L),10L,integer(1),work)[[9L]]
msg <- function(expr) tryCatch({ force(expr); "accepted" }, error=conditionMessage)
denied <- function(i) paste0("unsupported single-precision buffer in foreign function call (arg ",i,")")
stopifnot(identical(msg(f(as.single(1),0)),denied(1L)),
          identical(msg(f(1,single(1))),denied(4L)),
          identical(msg(f(structure(1,Csingle=2L),0)),denied(1L)),
          identical(msg(f(structure(1,Csingle="TRUE"),0)),denied(1L)),
          identical(msg(.Fortran(.F_dtrco,as.single(1),1L,1L,0,0,1L,NAOK=TRUE)),denied(1L)),
          identical(msg(lloyd(as.single(c(1,3)),0)),denied(1L)),
          identical(msg(lloyd(c(1,3),single(1))),denied(9L)),
          identical(msg(.Fortran(.F_dtrco,as.single(NA_real_),1L,1L,0,0,1L)),
                    "NA/NaN/Inf in foreign function call (arg 1)"),
          identical(msg(.Fortran(.F_dtrco,as.single(1))),
                    "Incorrect number of arguments (1), expecting 6 for 'dtrco'"))
stopifnot(identical(f(1,0),1),identical(f(structure(1,Csingle=FALSE),0),1),
          identical(f(structure(1,Csingle=NA),0),1),
          identical(lloyd(c(1,3),0),2),
          identical(lloyd(structure(c(1,3),Csingle=FALSE),0),2))
"#).unwrap();
}
