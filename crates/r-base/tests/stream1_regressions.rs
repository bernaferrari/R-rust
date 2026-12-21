#![forbid(unsafe_code)]

use r_base::session::Session;
use r_core::locale::NativeEncoding;

fn special_name_warning(native: NativeEncoding) -> Result<String, String> {
    let mut session = Session::try_new().map_err(|err| err.to_string())?;
    session.heap.io.native_encoding = native;
    let res = session.eval_script(
        r#"getVaW <- function(expr) {
    W <- NULL
    withCallingHandlers(val <- expr,
                        warning = function(w) {
                            W <<- w
                            invokeRestart("muffleWarning") })
    structure(val %||% quote(._NULL_()), warning = W)
}
w1 <- getVaW(structure(1:4, .Dim = c(2L, 2L), .Dimnames = list(c('A','B'), c('1','2'))))
cat(conditionMessage(attr(w1,'warning')), '\n')
"#,
    );
    res.map_err(|err| format!("{err:?}"))
}

#[test]
fn special_name_warning_quotes_follow_native_encoding() {
    let ascii = special_name_warning(NativeEncoding::Ascii).expect("special-name warning probe");
    assert!(ascii.contains("special names '.Dim', '.Dimnames'"));
    assert!(!ascii.contains('‘'));

    let utf8 = special_name_warning(NativeEncoding::Utf8).expect("special-name warning probe");
    assert!(utf8.contains("special names ‘.Dim’, ‘.Dimnames’"));
}

#[test]
fn expression_is_vector_and_zero_length_extrema_do_not_panic() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"cat('isvec expr', is.vector(expression(1)),
      'mode', is.vector(expression(1), 'expression'),
      'attr', is.vector(structure(expression(1), foo=1)),
      'names', is.vector(structure(expression(1), names='a')), '\n')
cat('pminchar', length(pmin('a', character(0))),
    'pminnum', length(pmin(1, numeric(0))), '\n')
"#,
        )
        .expect("is.vector/pmin probe");
    assert_eq!(
        output,
        "isvec expr TRUE mode TRUE attr FALSE names TRUE \npminchar 0 pminnum 0 \n"
    );
}

#[test]
fn print_dispatch_forwards_user_arguments_and_arrays_splice_into_data_frames() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"obj <- structure(list(), class='foo')
print.foo <- function(x, other=FALSE, digits=0L, ...) {
    cat('digits:', digits, 'other:', other, 'dots:', ...length(), '\n')
}
print(list(obj), digits=4, other=TRUE)
x <- array(1:24, dim=c(2,3,4),
           dimnames=list(NULL,c('a','b','c'),c('u','v','w','x')))
cat('df3', paste(names(data.frame(x)), collapse='|'), '\n')
"#,
        )
        .expect("print forwarding and array data-frame probe");
    assert_eq!(
        output,
        concat!(
            "[[1]]\n",
            "digits: 4 other: TRUE dots: 0 \n",
            "\n",
            "df3 a.u|b.u|c.u|a.v|b.v|c.v|a.w|b.w|c.w|a.x|b.x|c.x \n",
        )
    );
}

#[test]
fn format_info_uses_digits_option_when_digits_is_null() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"for(di in 1:3) {
    options(digits=di)
    cat('fi', di, paste(format.info(c(pi*1e-5,pi*1e5)), collapse=','), '\n')
}
"#,
        )
        .expect("format.info digits probe");
    assert_eq!(output, "fi 1 5,0,1 \nfi 2 7,1,1 \nfi 3 8,2,1 \n");
}
