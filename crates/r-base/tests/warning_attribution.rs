use r_base::session::Session;

#[test]
fn nested_handler_warning_uses_its_own_call_after_collection() {
    let mut session = Session::try_new().expect("initialize session");
    session.eval_script(r#"
        options(warn=2)
        original <- tryCatch(warning(simpleWarning("boom", call=quote(origin(1)))), error=identity)
        blank <- tryCatch(warning(simpleWarning("boom", call=NULL)), error=identity)
        stopifnot(identical(conditionCall(original), quote(origin(1))), is.null(conditionCall(blank)))
        options(warn=0)
        g <- function() warning("nested")
        seen <- character()
        invisible(withCallingHandlers(withCallingHandlers(sqrt(-1), warning=function(w) {
            seen <<- c(seen, deparse(conditionCall(w)))
            invisible(gc())
            g()
            invokeRestart("muffleWarning")
        }), warning=function(w) {
            seen <<- c(seen, deparse(conditionCall(w)))
            invokeRestart("muffleWarning")
        }))
        stopifnot(identical(seen, c("sqrt(-1)", "g()")))
        invisible(tryCatch(withCallingHandlers(sqrt(-1), warning=function(w) stop("exit")), error=identity))
        withCallingHandlers(g(), warning=function(w) {
            stopifnot(identical(conditionCall(w), quote(g())))
            invokeRestart("muffleWarning")
        })
    "#).unwrap();
}

#[test]
fn numeric_literal_warning_has_only_the_renderer_separator() {
    let result = Session::try_new()
        .expect("initialize session")
        .eval_full("0x110p-5L\n1e-3L\nwarning('preserved ',call.=FALSE)\n");
    assert!(result.error.is_none());
    assert_eq!(
        result.stderr,
        concat!(
            "Warning message:\nnon-integer value 0x110p-5L qualified with L; using numeric value \n",
            "Warning message:\nnon-integer value 1e-3L qualified with L; using numeric value \n",
            "Warning message:\npreserved  \n",
        )
    );
}

#[test]
fn warning_handler_and_default_action_use_separate_limits() {
    Session::try_new().expect("initialize session").eval_script(r#"
        options(warning.length=100L, warn=2L)
        seen <- NULL
        capture <- function(expr) withCallingHandlers(expr, warning=function(e) {
            invisible(gc())
            seen <<- conditionMessage(e)
            invokeRestart("muffleWarning")
        })
        text <- capture(warning(NA_integer_, "x", NA_character_, "\n\n"))
        stopifnot(identical(text, "NAxNA\n\n"), identical(seen, text))
        text <- capture(warning(simpleWarning("test\n",call=quote(origin()))))
        stopifnot(identical(text,"test\n"),identical(seen,text))
        text <- strrep("x",8191L)
        stopifnot(identical(capture(warning(text)),text),nchar(seen)==8190L)
        msg <- tryCatch(warning(strrep("你",34L)), error=conditionMessage)
        stopifnot(identical(msg,paste0("(converted from warning) ",strrep("你",33L)," [... truncated]")))
        options(warning.length=8170L)
        stopifnot(nchar(tryCatch(warning(text),error=conditionMessage))==8190L)
    "#).unwrap();
}

#[test]
fn native_warning_bytes_survive_handlers_escalation_and_deferred_output() {
    let result = Session::try_new().expect("initialize session").eval_full(r#"
        s <- rawToChar(as.raw(c(97,233,98)))
        warning(s,call.=FALSE)
        stopifnot(identical(charToRaw(names(warnings())),charToRaw(s)))
        options(warn=1L)
        warning(s,call.=FALSE)
        options(warn=2L)
        v <- withCallingHandlers(warning(s), warning=function(w) {
            invisible(gc())
            stopifnot(identical(charToRaw(conditionMessage(w)),charToRaw(s)))
            invokeRestart("muffleWarning")
        })
        stopifnot(identical(v,s))
        e <- tryCatch(warning(s),error=conditionMessage)
        stopifnot(identical(charToRaw(e),c(charToRaw("(converted from warning) "),charToRaw(s))))
        Encoding(s) <- "bytes"
        explicit <- simpleWarning(s)
        v <- withCallingHandlers(warning(explicit), warning=function(w){
            invisible(gc())
            stopifnot(identical(w,explicit))
            invokeRestart("muffleWarning")
        })
        stopifnot(identical(v,s),identical(tryCatch(warning(explicit),error=conditionMessage),'translating strings with "bytes" encoding is not allowed'))
        stopifnot(identical(tryCatch(warning(s),error=conditionMessage),'translating strings with "bytes" encoding is not allowed'))
    "#);
    assert!(result.error.is_none(), "{}", result.output);
    assert_eq!(
        result.output_bytes,
        b"Warning message:\na\xe9b \nWarning: a\xe9b\n"
    );
}
