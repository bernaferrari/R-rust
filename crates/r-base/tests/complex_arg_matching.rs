#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn complex_group_primitives_match_the_z_formal_like_gnu() {
    let mut session = Session::new();
    let output = session
        .eval_script("try(Arg(zZ=NULL),silent=TRUE); cat(geterrmessage())\n")
        .expect("Arg matching probe");
    assert_eq!(
        output,
        "Error in Arg(zZ = NULL) : unused argument (zZ = NULL)\n"
    );
}

#[test]
fn match_call_ignores_diagnostic_frames_when_selecting_its_default_definition() {
    Session::new()
        .eval_script(
            r#"f <- function(x, payload) UseMethod("f")
f.default <- function(x, payload) {
    call <- match.call()
    stopifnot(identical(call, match.call()))
    eval(quote(match.call()))
}
g <- function(x) stopifnot(identical(match.call(), quote(g(x=1))))
g(1)
stopifnot(identical(f(1, stop("must stay lazy")),
                    quote(f.default(x=1, payload=stop("must stay lazy")))))
stopifnot(identical(f(2), quote(f.default(x=2))))
"#,
        )
        .unwrap();
}

#[test]
fn top_level_match_call_retains_its_head_and_matches_its_own_formals() {
    Session::new()
        .eval_script(
            r#"m <- match.call
stopifnot(identical(m(), quote(m())))
stopifnot(identical(m(NULL), quote(m(definition=NULL))))
stopifnot(identical(m(expand.dots=FALSE), quote(m(expand.dots=FALSE))))
stopifnot(identical(m(call=quote(test(1, 2))), quote(test(definition=1, call=2))))
stopifnot(identical(m(match.call, quote(test(1, 2))), quote(test(definition=1, call=2))))
stopifnot(identical(tryCatch(m(1),error=conditionMessage),"invalid 'definition' argument"))
"#,
        )
        .unwrap();
}
