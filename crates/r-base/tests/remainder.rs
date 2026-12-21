#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn real_remainders_preserve_payloads_and_signal_per_quotient() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
bytes <- function(x) paste(as.character(writeBin(as.double(x),raw(),endian="little")),collapse="")
signalNA <- "a20700000000f07f"
quietNA <- "a20700000000f87f"
notNumber <- "000000000000f87f"
stopifnot(identical(bytes(NA_real_),signalNA),
          identical(bytes(NA_integer_),signalNA),
          identical(bytes(0^NA_real_),signalNA),
          identical(bytes(NA_real_+0),quietNA),
          identical(bytes(NaN %% NA_real_),quietNA),
          identical(bytes(NA_real_ %% 0),notNumber),
          identical(bytes(NA_real_ %/% NaN),quietNA),
          identical(c(3L,NA_integer_) %% c(2L,0L),c(1L,NA_integer_)),
          identical(c(3L,NA_integer_) %/% c(2L,0L),c(1L,NA_integer_)))
stopifnot(identical(c(-1,0,1) %% Inf,c(Inf,0,1)),
          identical(c(-1,0,1) %/% Inf,c(-1,0,0)),
          identical(c(-1,0,1) %% -Inf,c(-1,0,-Inf)),
          identical(c(-1,0,1) %/% -Inf,c(0,0,-1)))
warnings <- character()
ans <- withCallingHandlers(setNames(2^(66:68),letters[1:3]) %% 3,warning=function(w){
    warnings <<- c(warnings,conditionMessage(w))
    gc()
    invokeRestart("muffleWarning")
})
stopifnot(identical(warnings,rep("probable complete loss of accuracy in modulus",3)),
          identical(ans,setNames(c(1,2,1),letters[1:3])))
"#,
        )
        .unwrap();
    if !r_core::support::extended::USE_EXTENDED {
        session
            .eval_script(
                r#"
stopifnot(
          identical(bytes(NaN %% (NA_real_+0)),notNumber),
          identical(bytes(0 %% (NA_real_+0)),"a20700000000f8ff"),
          identical(bytes(Inf %% Inf),"000000000000f8ff"),
          identical(bytes(NA_real_ %% 0),notNumber),
          identical(bytes(NaN %/% NA_real_),quietNA),
          identical(bytes(NaN %/% (NA_real_+0)),notNumber))
"#,
            )
            .unwrap();
    }
}
