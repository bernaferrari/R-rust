#![forbid(unsafe_code)]

use r_base::session::Session;

const SETUP: &str = r#"
setClass("ShowFail", slots=c(value="numeric"))
setMethod("show", "ShowFail", function(object) {
    cat("entered\n")
    warning("first", call.=FALSE)
    stop("boom-show")
})
x <- new("ShowFail", value=1)
"#;
const DIAGNOSTIC: &str = concat!(
    "Error in (new(\"standardGeneric\", .Data = function (object)  : boom-show\n",
    "Calls: <Anonymous> -> <Anonymous>\n",
    "In addition: Warning message:\nfirst \n",
);

#[test]
fn automatic_show_reports_errors_and_warnings_in_the_same_statement() {
    let mut session = Session::try_new().expect("initialize session");
    session.eval_script(SETUP).unwrap();
    for script in ["x", "x\ncat('unreached')"] {
        let full = session.eval_full(script);
        assert!(full.error.is_some());
        assert_eq!(full.stdout, "entered\n");
        assert_eq!(full.stderr, DIAGNOSTIC);
    }
    let full =
        session.eval_full("options(catch.script.errors=TRUE)\nx\ncat('continued\\n')\nmissingName");
    assert!(full.error.is_none());
    assert_eq!(
        full.output,
        format!("entered\n{DIAGNOSTIC}continued\nError: object 'missingName' not found\n")
    );
}

#[test]
fn nested_show_errors_still_reach_the_callers_handler() {
    let mut session = Session::try_new().expect("initialize session");
    session.eval_script(SETUP).unwrap();
    let full = session.eval_full(r#"
        setClass("ShowOuter", slots=c(child="ShowFail"))
        z <- new("ShowOuter", child=x)
        tryCatch(suppressWarnings(show(z)), error=function(e) cat("caught",conditionMessage(e),"\n"))
    "#);
    assert!(full.error.is_none());
    assert_eq!(
        full.stdout,
        "An object of class \"ShowOuter\"\nSlot \"child\":\nentered\ncaught boom-show \n"
    );
}
