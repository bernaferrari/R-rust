#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn graphics_annotation() {
    let mut session = Session::try_new().expect("initialize session");
    session.eval_script(r#"
plot(1)
err <- tryCatch(strwidth(plot), error=identity)
stopifnot(identical(conditionCall(err), quote(strwidth(plot))),
          identical(conditionMessage(err), "cannot coerce type 'closure' to vector of type 'character'"))
msg <- function(x) tryCatch(force(x), error=conditionMessage)
stopifnot(identical(msg(strheight(sum)), "cannot coerce type 'builtin' to vector of type 'character'"),
          identical(msg(strwidth(`if`)), "cannot coerce type 'special' to vector of type 'character'"),
          identical(msg(strheight(new.env())), "environments cannot be coerced to other types"),
          identical(strwidth(NULL), 0), identical(strheight(integer()), numeric()),
          identical(strwidth(1:3), strwidth(c("1","2","3"))),
          identical(strheight(c(TRUE,FALSE)), strheight(c("TRUE","FALSE"))),
          identical(strwidth(list("abc", 1)), strwidth(c("abc", "1"))),
          identical(strwidth(pairlist(x=1)), strwidth("1")))
"#).unwrap();
}
