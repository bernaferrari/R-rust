#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn charclass_gnu_utf8_integer_errors_and_warning_reentry() {
    Session::try_new().expect("initialize session").eval_script(r#"
        cl <- utils::charClass
        text <- "Aá١²́😀9"
        Encoding(text) <- "UTF-8"
        stopifnot(
            identical(cl(text, "alpha"), c(TRUE, TRUE, TRUE, FALSE, FALSE, FALSE, FALSE)),
            identical(cl(text, "digit"), c(FALSE, FALSE, FALSE, FALSE, FALSE, FALSE, TRUE)),
            identical(cl(text, "alnum"), c(TRUE, TRUE, TRUE, FALSE, FALSE, FALSE, TRUE)),
            identical(cl("", "alpha"), logical()),
            identical(cl(NA_character_, "alpha"), c(TRUE, TRUE)),
            identical(cl(c(-1L, NA_integer_, 55296L, 1114112L, 65L), "alpha"), c(NA, NA, FALSE, FALSE, TRUE)),
            identical(cl(48:57, "digit"), rep(TRUE, 10)),
            identical(cl(c(65.9, 57, NaN), "alpha"), c(TRUE, FALSE, NA)),
            identical(cl(pairlist(65L, "57"), "alpha"), c(TRUE,FALSE)),
            identical(cl(NULL, "alpha"), logical()),
            identical(cl(as.raw(c(65, 48)), "upper"), c(TRUE, FALSE)))
        for (name in c("upper","lower","alpha","digit","xdigit","space","print","graph","blank","cntrl","punct","alnum")) {
            stopifnot(identical(cl(text, name), cl(c(65L,225L,1633L,178L,769L,128512L,57L), name)))
        }
        err <- function(x, class) tryCatch(cl(x,class), error=conditionMessage)
        stopifnot(
            identical(err(c("a","b"), "bogus"), 'character class "bogus" is invalid'),
            identical(err(1L, NA_character_), 'character class "NA" is invalid'),
            identical(err(c("a","b"), "alpha"), "argument 'x' must be a length-1 character vector"),
            identical(err("a", character()), "argument 'class' must be a character string"),
            nchar(err("a", strrep("x", 1100)), type="bytes") == 999)
        op <- options(warning.length=100L)
        stopifnot(nchar(err("a", strrep("x", 1100)), type="bytes") == 99)
        options(op)
        warn <- NULL
        out <- withCallingHandlers(cl(c(65, Inf, 48), "alpha"), warning=function(w) {
            warn <<- conditionMessage(w)
            invisible(gc())
            invokeRestart("muffleWarning")
        })
        stopifnot(identical(out, c(TRUE,NA,FALSE)), warn == "NAs introduced by coercion to integer range")
    "#).unwrap();
}

#[test]
fn charclass_records_bounded_errors_across_handler_gc() {
    Session::try_new().expect("initialize session").eval_script(r#"
        for (n in c(100L,1000L)) {
            options(warning.length=n)
            for (class in list(strrep("本",700),"invalid",NA_character_,character(),c("alpha","digit"))) {
                .Internal(seterrmessage("old"))
                z <- tryCatch(utils::charClass(65L,class),error=function(e) { invisible(gc()); conditionMessage(e) })
                stopifnot(identical(z,geterrmessage()), validUTF8(z))
                if (length(class) == 1 && !is.na(class) && nchar(class) == 700) stopifnot(nchar(z,"bytes") == n - 2L)
            }
        }
        x <- tryCatch(utils::charClass(c("a","b"),"alpha"),error=conditionMessage)
        stopifnot(identical(x,geterrmessage()))
    "#).unwrap();
}

#[test]
fn bounded_character_class_matches_caught_and_top_level_paths() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(include_str!("fixtures/charclass-bounded.R"))
        .unwrap();
    session
        .eval_script(r#"options(warning.length=100L);bad <- strrep("本",10000L)"#)
        .unwrap();
    let expr = "utils::charClass(65L,bad)";
    let full = session.eval_full(expr);
    let body = format!("character class \"{}", "本".repeat(27));
    let rendered = format!(
        "Error in utils::charClass(65L, bad) : \n  character class \"{}\n",
        "本".repeat(24)
    );
    assert_eq!(full.error.as_deref(), Some(body.as_str()));
    assert_eq!(full.stderr, rendered);
    assert_eq!(session.heap.error_message_bytes(), rendered.as_bytes());
    assert!(session.eval_value(expr).is_err());
    assert_eq!(session.uncaught_error_text(), Some(rendered.as_str()));
    assert!(session.eval_script(expr).is_err());
    assert_eq!(session.uncaught_error_text(), Some(rendered.as_str()));
    session
        .eval_script("invisible(gc()); stopifnot(identical(utils::charClass(65L,'upper'),TRUE))")
        .unwrap();
}
