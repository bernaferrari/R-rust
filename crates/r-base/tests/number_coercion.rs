#![forbid(unsafe_code)]

use r_base::session::Session;
use r_core::support::extended::USE_EXTENDED;

#[test]
fn public_numeric_coercion_values_and_warnings_match_gnu() {
    let output = Session::try_new().expect("initialize session").eval_script(r#"
inputs <- c("", " ", "\t\n", "0", "-0", "+0", "1", "-2.5", ".5", "1.",
            "  +1.25e2 ", "3.141592653589793", "0.99999999999999978",
            "0.99999999999999977", "0.99999999999999979", "1e-308", "5e-324", "1e309",
            "1e999999999999", "0e999999999999", "-0e999999999999", "1e-999999999999",
            "NaN", "nan", "NAN", "-NaN", "+NaN", "Inf", "infinity", "-INF", "+Infinity",
            "NA", "nan(payload)", "NaNx", "Infinityx", "1e", "1e+", "1e-", "1junk", ".", "+", "-",
            "0x1", "0Xf", "0x1p3", "0x1.8", "0x.8", "0x1.8p-1", "0x1p-1074",
            "0x1p1024", "0x0p99999999", "0xg", "0x.", "0x1p", "0x1p+", "0x1.2.3",
            "2147483647", "2147483648", "-2147483648", "3.9", "1\v", "1\f",
            "3i", "1+2i", "1-2i", "1e-2+3e+2i", "1+0x1p-3i", "i", "+i", "1+i")
hex <- function(x) paste(sprintf("%02x", as.integer(x)), collapse="")
encode <- function(x, mode) {
  if(mode == "integer") return(hex(writeBin(x, raw(), size=4L, endian="little")))
  hex(writeBin(x, raw(), size=if(mode == "complex") 16L else 8L, endian="little"))
}
for(s in inputs) for(mode in c("double", "integer", "complex")) {
  warnings <- character()
  answer <- withCallingHandlers(switch(mode, double=as.double(s), integer=as.integer(s), complex=as.complex(s)),
       warning=function(w) {warnings <<- c(warnings, conditionMessage(w)); invokeRestart("muffleWarning")})
  cat(hex(charToRaw(s)), mode, encode(answer,mode), paste(warnings,collapse=";"), sep="|")
  cat("\n")
}
"#).unwrap();
    let oracle = include_str!("../../r-core/src/support/fixtures/number-coercion.tsv");
    assert_eq!(output.lines().count(), oracle.lines().count());
    for (actual, expected) in output.lines().zip(oracle.lines()) {
        let mut fields = expected.split('|');
        let key = fields.next().unwrap();
        let kind = fields.next().unwrap();
        let bits = fields.next().unwrap();
        // The fixture is from the pinned binary64 arm64 build. x87
        // decimal evaluation changes four mantissas; the imaginary part
        // is a separate field and remains an exact zero.
        let mut want = expected.to_string();
        if USE_EXTENDED && kind != "integer" {
            let rounded = match key {
                "302e3939393939393939393939393939393738"
                | "302e3939393939393939393939393939393737"
                | "302e3939393939393939393939393939393739" => Some("feffffffffffef3f"),
                "31652d333038" => Some("d2e81978d6300700"),
                _ => None,
            };
            if let Some(rounded) = rounded {
                want = format!("{key}|{kind}|{rounded}{}|", &bits[16..]);
            }
        }
        if cfg!(target_arch = "x86_64")
            && kind == "integer"
            && matches!(
                key,
                "4e614e" | "6e616e" | "4e414e" | "2d4e614e" | "2b4e614e"
            )
        {
            want = format!("{key}|integer|00000080|");
        }
        assert_eq!(actual, want);
    }
}

#[test]
fn list_coercion_validates_before_per_element_warnings() {
    Session::try_new().expect("initialize session").eval_script(r#"for (mode in c("double","integer","complex")) {
    cast <- function(v) switch(mode,double=as.double(v),integer=as.integer(v),complex=as.complex(v))
    notes <- character()
    probe <- function(x) withCallingHandlers(cast(x),warning=function(w){
        invisible(gc()); notes <<- c(notes,conditionMessage(w)); invokeRestart("muffleWarning")
    })
    msg <- tryCatch(probe(list("bad",1:2)),error=function(e)conditionMessage(e))
    stopifnot(length(notes)==0L,identical(msg,paste0("'list' object cannot be coerced to type '",mode,"'")))
    stopifnot(identical(probe(list(1,integer(),list(1))),cast(c("1",NA,NA))))
    z <- probe(list("bad","bad"))
    stopifnot(all(is.na(z)),identical(notes,rep("NAs introduced by coercion",2)))
}
"#).unwrap();
}

#[test]
fn vector_and_storage_modes_signal_before_publication() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"x <- c("1","bad","",NA_character_)
notes <- character()
hook <- function(w) {
    invisible(gc())
    notes <<- c(notes,paste(deparse(conditionCall(w)),conditionMessage(w),sep=":"))
    invokeRestart("muffleWarning")
}
v <- withCallingHandlers(as.vector(x, "double"),warning=hook)
stopifnot(identical(v,c(1,NA,NA,NA)))
storage <- x
withCallingHandlers(storage.mode(storage) <- "integer",warning=hook)
stopifnot(identical(storage,c(1L,NA,NA,NA)))
stopifnot(identical(notes,c('as.vector(x, "double"):NAs introduced by coercion',
                           'storage.mode(storage) <- "integer":NAs introduced by coercion')))
x <- c("NaN","",NA_character_)
withCallingHandlers(storage.mode(x)<-"double",warning=hook)
stopifnot(identical(x,c(NaN,NA,NA)),length(notes)==2L)
stopifnot(identical(as.vector(c("1+2i","0x1p1"),"complex"),c(1+2i,2+0i)))
"#,
        )
        .unwrap();
}

#[test]
fn coercion_preserves_scipen_and_outdec_after_option_restore() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        op <- options(scipen=-5, OutDec=",")
        xx <- as.character(123.456)
        z <- as.character(c(1.2+3.4i,1+1e6i))
        options(scipen=10)
        fixed <- as.character(c(1e6,1e-8,NA_real_))
        options(op)
        stopifnot(identical(xx,"1,23456e+02"),
                  identical(z,c("1,2e+00+3,4e+00i","1e+00+1e+06i")),
                  identical(fixed,c("1000000","0,00000001",NA_character_)),
                  identical(as.character(123.456),"123.456"))
    "#,
        )
        .unwrap();
}
