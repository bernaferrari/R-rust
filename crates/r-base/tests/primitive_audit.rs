#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn is_primitive_follows_gnu_baseenv_classification() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"cat('classify|', is.primitive(sum), '|', is.primitive(eval), '|', is.primitive(match), '|', is.primitive(`<-`), '|\n', sep='')
entries <- c('.Call.graphics','.isMethodsDispatchOn','Exec','Tailcall','lazyLoadDBfetch')
cat('presence|', paste(vapply(entries, function(n) exists(n, baseenv(), inherits=FALSE), logical(1)), collapse=','), '|\n', sep='')
cat('exec|', Exec(quote(1+2), baseenv()), '|', Tailcall(sum,1,2), '|\n', sep='')
"#,
        )
        .expect("primitive audit");
    assert_eq!(
        output,
        "classify|TRUE|FALSE|FALSE|TRUE|\npresence|TRUE,TRUE,TRUE,TRUE,TRUE|\nexec|3|3|\n"
    );
}

#[test]
fn return_visibility_matches_gnu_primitive_and_wrapper_contracts() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
visible <- function(expr) withVisible(expr)$visible
stopifnot(!visible(switch("missing",a=1)),!visible(switch(0L,1)),
          !visible(suppressWarnings(switch("a"))),visible(switch("missing",a=1,NULL)),
          !visible(switch("a",a=,b=invisible(2))),visible(switch(invisible(1),1L)),
          visible((switch(0,1))), !visible(Exec(quote(invisible(2)),globalenv())),
          visible(Exec(quote(identity(2)),globalenv())),
          !visible((function() Tailcall(invisible,2))()),
          visible((function() Tailcall(identity,2))()),
          !visible((function(...) ...elt(1))(invisible(2))),
          visible((function(...){...elt(1);...elt(invisible(1))})(invisible(2))),
          visible(forceAndCall(1L,invisible,2)))
f <- function() 42L
stopifnot(!visible(.primTrace(f)),!visible(.primUntrace(f)),!visible(declare()),
          !visible(browser(expr=FALSE)),!visible(.Internal(printDeferredWarnings())),
          !visible(gctorture(FALSE)), visible(gctorture2(0,0)),
          !visible(Sys.chmod(character(),"0600")),
          visible(data()),visible(data(package="datasets")),!visible(data(iris)))
old <- Sys.umask()
stopifnot(visible(Sys.umask()),!visible(Sys.umask("077")),
          visible(Sys.umask(NA)),visible(Sys.umask(NA_integer_)),
          identical(as.integer(Sys.umask()),63L),!visible(Sys.umask(18L)),
          identical(as.integer(Sys.umask()),18L),!visible(Sys.umask(old)),
          identical(Sys.umask(),old))
stopifnot(visible(barplot(1:5,plot=FALSE)),visible(boxplot(1:5,plot=FALSE)),
          visible(hist(1:5,plot=FALSE)))
"#,
        )
        .unwrap();
}

#[test]
fn file_operation_status_vectors_are_visible() {
    let mut session = Session::try_new().expect("initialize session");
    r_core::vfile::enable_browser_files(&mut session.heap);
    session
        .eval_script(
            r#"
visible <- function(expr) withVisible(expr)$visible
a <- tempfile()
b <- tempfile()
d <- tempfile()
stopifnot(file.create(a),visible(file.copy(a,b)),file.exists(b),
          visible(file.rename(b,d)),file.exists(d),
          visible(file.remove(a,d)),!any(file.exists(c(a,b,d))),
          !visible(unlink(d)))
"#,
        )
        .unwrap();
}
