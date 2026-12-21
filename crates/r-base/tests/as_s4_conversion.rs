#![forbid(unsafe_code)]
use r_base::session::Session;
#[test]
fn basic_and_formal_s4_conversions_match_gnu() {
    let output = Session::try_new()
        .expect("initialize session")
        .eval_script(include_str!(
            "../../r-runtime/tests/fixtures/as-s4-conversion/conversion.R"
        ))
        .unwrap();
    assert_eq!(
        output,
        include_str!("../../r-runtime/tests/fixtures/as-s4-conversion/conversion.out")
    );
}
#[test]
fn complete_validation_reference_aliasing_and_nested_data() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"local({
for (v in list(NA,logical(),NULL,list(1),NaN)) {
    message <- tryCatch(asS4(1L,FALSE,v),error=conditionMessage)
    stopifnot(identical(message,"invalid 'complete' argument"))
}
e <- new.env()
alias <- asS4(e)
stopifnot(isS4(e),identical(alias,e))
plain <- asS3(alias)
stopifnot(!isS4(alias),identical(plain,e))
setClass("OuterS4",slots=c(n="integer"))
x <- new("OuterS4",n=1L)
bare <- asS3(x,complete="0")
stopifnot(!isS4(bare),identical(typeof(bare),"object"),isS4(x))
attr(x,".Data") <- asS4(1L)
stopifnot(identical(asS3(x,complete=c(2L,1L)),x),
          identical(tryCatch(asS3(x),error=conditionMessage),
                    'object of class "OuterS4" does not correspond to a valid S3 object'))
})"#,
        )
        .unwrap();
}

#[test]
fn singleton_markers_are_local_to_each_session() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"local({
for (x in list(NULL,emptyenv())) for (mode in c(0L,1L,2L,-1L)) {
    a <- asS4(x)
    stopifnot(isS4(x),isS4(a),identical(x,a))
    b <- tryCatch(asS3(a,complete=mode),error=conditionMessage)
    if (is.null(x) && mode==1L)
        stopifnot(identical(b,'object of class "NULL" does not correspond to a valid S3 object'))
    else stopifnot(identical(x,b))
    stopifnot(!isS4(a),!isS4(x))
}
})
invisible(asS4(NULL))
invisible(asS4(emptyenv()))
"#,
        )
        .unwrap();
    Session::try_new()
        .expect("initialize session")
        .eval_script("stopifnot(!isS4(NULL), !isS4(emptyenv()))")
        .unwrap();
    session
        .eval_script("stopifnot(isS4(NULL), isS4(emptyenv()))")
        .unwrap();
}
