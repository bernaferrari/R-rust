use r_base::session::Session;

#[test]
fn pipe_parse_errors_preserve_the_call_class_and_source_location() {
    let mut session = Session::try_new().expect("initialize session");
    session.eval_script(r#"
        for (keep in c(TRUE, FALSE)) {
            file <- if (keep) "<text>" else "<input>"
            e <- tryCatch(parse(text=c('1', 'f(_)'), keep.source=keep), invalidPlaceholder=identity)
            stopifnot(identical(class(e), c('invalidPlaceholder','parseError','error','condition')),
                      identical(names(e), c('message','call','value','filename','lineno','colno')),
                      identical(conditionMessage(e), paste0("invalid use of pipe placeholder (",file,":2:0)")),
                      identical(conditionCall(e), quote(f('_'))), is.null(e$value),
                      identical(e$filename, file), identical(e$lineno, 2L), identical(e$colno, 0L))
        }
        e <- tryCatch(parse(text='1 |> f(_)'), parseError=identity)
        stopifnot(inherits(e, 'placeholderNotNamed'), identical(e$colno, 6L))
        e <- tryCatch(parse(text='1 |> f(a=_, b=_)'), parseError=identity)
        stopifnot(inherits(e, 'tooManyPlaceholders'), identical(e$call, quote(f(a='_', b='_'))))
        stopifnot(identical(eval(parse(text='1 |> sum(x=_)')), 1))
    "#).unwrap();
}

#[test]
fn warning_expression_runs_after_handlers_and_before_the_default_policy() {
    let mut session = Session::try_new().expect("initialize session");
    let out = session
        .eval_script(
            r#"
        msg <- structure(list(message="message",call=quote(inside()),id=14L),
                         class=c("special","message","condition"))
        warn <- structure(list(message="warning",call=quote(inside()),id=15L),
                          class=c("special","warning","condition"))
        stopifnot(identical(msg,tryCatch(tryCatch(message(msg),warning=identity,
            finally={cat("message-finally\n");gc()}),special=identity)))
        stopifnot(identical(warn,tryCatch(tryCatch(warning(warn),message=identity,
            finally={cat("warning-finally\n");gc()}),special=identity)))
        options(warn=2, warning.expression=quote({
            options(warning.expression=NULL)
            invisible(gc())
            warning("nested", call.=FALSE)
        }))
        suppressWarnings(warning("muffled"))
        print(tryCatch(warning("outer"),error=conditionMessage))
        options(warn=0)
    "#,
        )
        .unwrap();
    assert_eq!(
        out,
        "message-finally\nwarning-finally\n[1] \"(converted from warning) nested\"\n"
    );
}
