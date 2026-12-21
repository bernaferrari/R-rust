#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn validate_tre_delimiters_and_directory_patterns() {
    let mut session = Session::try_new().expect("initialize session");
    session.eval_script(r#"
error_text <- function(expr) tryCatch(expr, error = conditionMessage)
warn <- character()
msg <- withCallingHandlers(error_text(strsplit(character(), "[")),
    warning = function(w) {warn <<- conditionMessage(w); invokeRestart("muffleWarning")})
stopifnot(identical(warn, "TRE pattern compilation error 'Missing ']''"),
          identical(msg, "invalid regular expression '[', reason 'Missing ']''"),
          identical(error_text(list.files(character(), "[")), "invalid 'pattern' regular expression"),
          identical(error_text(list.files("", NA_character_)), "invalid 'pattern' argument"),
          identical(strsplit("abc", "[", fixed = TRUE), list("abc")),
          identical(strsplit("abc", c("b", "c")), list(c("a","c"))),
          identical(strsplit("abcabc", "^a"), list(c("", "bcabc"))),
          identical(strsplit("aba", "a*"), list(c("", "b", ""))),
          identical(strsplit("abc", "$"), list("abc")),
          identical(strsplit("ab", character()),list(c("a","b"))))
unsafe_pattern <- "((a{255}){255})+"
stopifnot(identical(error_text(list.files("", unsafe_pattern)), "invalid 'pattern' regular expression"),
          grepl("Out of memory", suppressWarnings(error_text(strsplit("abc",unsafe_pattern))),fixed=TRUE))
"#).unwrap();
}
