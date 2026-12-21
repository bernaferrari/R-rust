#![forbid(unsafe_code)]

use r_base::session::Session;
use r_core::locale::NativeEncoding;

#[test]
fn names_setters_match_gnu() {
    macro_rules! check {
        ($name:literal) => {{
            let mut session = Session::try_new().expect("initialize session");
            session.heap.io.native_encoding = NativeEncoding::Utf8;
            let script = include_str!(concat!(
                "../../r-runtime/tests/fixtures/names-",
                $name,
                "/controls.R"
            ));
            let expected = include_str!(concat!(
                "../../r-runtime/tests/fixtures/names-",
                $name,
                "/controls.out"
            ));
            assert_eq!(session.eval_script(script).unwrap(), expected, "{}", $name);
        }};
    }
    check!("atomic");
    check!("length");
    check!("1d");
    check!("matrix");
    check!("pairlist");
    check!("pairlist-target");
    check!("metadata");
    check!("attribute-metadata");
    check!("replacement-metadata");
    check!("classed-attribute");
    check!("factor-evidence");
}

#[test]
fn names_metadata_aliases_and_failed_writes() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = NativeEncoding::Utf8;
    let output = session.eval_script(r#"
v <- structure(c("TRUE", "FALSE", NA_character_), names=1:3, class="unknown")
stopifnot(identical(names(v),c("1","2","3")),identical(as.logical(v),c(TRUE,FALSE,NA)))
v <- structure(1:2, names=c("é","日本"), marker="m")
for (x in list(1:2,array(1:2,dim=2),matrix(1:2,1))) {
    old <- x
    attr(x,"names") <- v
    stopifnot(identical(names(x),structure(c("1","2"),names=c("é","日本"),marker="m")))
    names(x) <- v
    stopifnot(identical(names(x),c("1","2")),is.null(names(old)),identical(attr(v,"marker"),"m"))
}
z <- structure(1:3,names=v)
stopifnot(identical(names(z),structure(c("1","2",NA_character_), names=c("é","日本",""))))
z <- structure(1:2,names=v,dim=2L)
stopifnot(identical(dimnames(z),list(names(z))),identical(attr(names(z),"marker"),"m"))
x <- structure(1:2, names=c("a","b"))
old <- x
stopifnot(identical(tryCatch({names(x) <- 1:3; FALSE},error=function(e) TRUE),TRUE),identical(old,x))
z <- structure(1:3,names=pairlist(1,2))
stopifnot(identical(names(z),c("1","2","")))
names(z) <- pairlist(1,2)
stopifnot(identical(names(z),c("1","2",NA_character_)))
x <- 1
stopifnot(identical(tryCatch({attr(x,"names") <- pairlist(1,1:2);FALSE},error=function(e) conditionMessage(e)),"incompatible 'names' argument"),is.null(names(x)))
attr(x,"names") <- pairlist(1,integer())
stopifnot(identical(names(x),"1"))
x <- structure(1:2,names={invisible(gc());c("p","q")})
stopifnot(identical(names(x),c("p","q")))
cat("names controls passed\n")
"#).unwrap();
    assert_eq!(output, "names controls passed\n");
}

#[test]
fn names_calls_as_character_in_the_caller() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"
as.character.custom <- function(x,...) {
    invisible(gc())
    structure(c("u","v"), names=c("p","q"), marker=TRUE)
}
x <- 1:2
names(x) <- structure(c("a","b"),class="custom")
stopifnot(identical(names(x),structure(c("u","v"),names=c("p","q"),marker=TRUE)))
attr(x,"names") <- structure(c("a","b"),class="custom")
stopifnot(identical(names(x),structure(c("a","b"),class="custom")))
prior <- x
as.character.custom <- function(x,...) stop("conversion refused")
err <- tryCatch({names(x)<-structure(1:2,class="custom");NULL},error=function(e)conditionMessage(e))
stopifnot(identical(err,"conversion refused"),identical(prior,x))
v <- c("left","right")
names(x) <- quote(v)
stopifnot(identical(names(x),v))
names(x) <- quote(c("here","there"))
stopifnot(identical(names(x),c("here","there")))
as.character <- function(x,...) c("mask","called")
names(x) <- 1:2
stopifnot(identical(names(x),c("mask","called")))
names(x) <- v
stopifnot(identical(names(x),v))
cat("names dispatch passed\n")
"#,
        )
        .unwrap();
    assert_eq!(output, "names dispatch passed\n");
}

#[test]
fn invalid_names_targets_are_rejected_before_length_checks() {
    let mut session = Session::try_new().expect("initialize session");
    session.eval_script(r#"
        for (x in list(quote(s), function(x) x, new.env())) {
            for (v in list(character(), "a", 1:2)) {
                expected <- "names() applied to a non-vector"
                stopifnot(identical(tryCatch(names(x) <- v, error=conditionMessage), expected),
                          identical(tryCatch(attr(x, "names") <- v, error=conditionMessage), expected),
                          identical(tryCatch(structure(x, names=v), error=conditionMessage), expected))
            }
        }
        x <- NULL
        names(x) <- NULL
        expected <- "attempt to set an attribute on NULL"
        stopifnot(is.null(x),
                  identical(tryCatch(names(x) <- "a", error=conditionMessage), expected),
                  identical(tryCatch(structure(NULL), error=conditionMessage), expected))
    "#).unwrap();
}

#[test]
fn symbol_attributes_follow_setter_order_without_mutating_the_symbol() {
    Session::try_new().expect("initialize session")
        .eval_script(
            r#"
            check <- function(v) {
                x <- quote(s)
                tryCatch({ attributes(x) <- v; attributes(x) }, error=conditionMessage)
            }
            stopifnot(
                is.null(check(list(names=NULL))),
                identical(check(list(names=1, other=1)), "names() applied to a non-vector"),
                identical(check(list(other=1, names=1)), "cannot set an attribute on a 'symbol'"),
                identical(check(list(names=1, dim=1)), "invalid first argument, must be vector (list or atomic)"),
                identical(check(list(dimnames=list("foo"))), "'dimnames' applied to non-array"),
                identical(check(list(class=1)), "attempt to set invalid 'class' attribute"),
                is.null(attributes(quote(s)))
            )
        "#,
        )
        .unwrap();
}
