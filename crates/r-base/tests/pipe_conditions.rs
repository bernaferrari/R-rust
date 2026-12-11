use r_base::session::Session;

#[test]
fn pipe_parse_errors_preserve_the_call_class_and_source_location() {
    let mut session = Session::new();
    session.eval_script(r#"
        for (keep in c(TRUE, FALSE)) {
            e <- tryCatch(parse(text=c('1', 'f(_)'), keep.source=keep), invalidPlaceholder=identity)
            stopifnot(identical(class(e), c('invalidPlaceholder','parseError','error','condition')),
                      identical(names(e), c('message','call','value','filename','lineno','colno')),
                      identical(conditionMessage(e), 'invalid use of pipe placeholder (<input>:2:0)'),
                      identical(conditionCall(e), quote(f('_'))), is.null(e$value),
                      identical(e$filename, '<input>'), identical(e$lineno, 2L), identical(e$colno, 0L))
        }
        e <- tryCatch(parse(text='1 |> f(_)'), parseError=identity)
        stopifnot(inherits(e, 'placeholderNotNamed'), identical(e$colno, 6L))
        e <- tryCatch(parse(text='1 |> f(a=_, b=_)'), parseError=identity)
        stopifnot(inherits(e, 'tooManyPlaceholders'), identical(e$call, quote(f(a='_', b='_'))))
        stopifnot(identical(eval(parse(text='1 |> sum(x=_)')), 1))
    "#).unwrap();
}
