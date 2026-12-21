#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn find_package_demos_and_examples_work_on_resident_library() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"
## 1. find.package(NULL), find.package("base"), system.file(), dir.exists()
stopifnot(identical(find.package("base"), "/rport/builtin-library/base"))
stopifnot(identical(system.file(), "/rport/builtin-library/base"))
attached <- find.package(NULL)
stopifnot("/rport/builtin-library/base" %in% attached)
stopifnot("/rport/builtin-library/graphics" %in% attached)
stopifnot("/rport/builtin-library/methods" %in% attached)
stopifnot(dir.exists(file.path(system.file(package = "base"), "demo")))
stopifnot(dir.exists(file.path(system.file(package = "graphics"), "demo")))
stopifnot(dir.exists(file.path(system.file(package = "stats"), "demo")))
demos_base <- list.files(file.path(system.file(package = "base"), "demo"), pattern = "\\.R$")
stopifnot("scoping.R" %in% demos_base, "error.catching.R" %in% demos_base)

## 2. demo() runs resident demo script
demo("scoping", character.only = TRUE, echo = FALSE)

## 3. example(new) resolves from resident methods/help/examples.{index,data}
example(new, echo = FALSE)
stopifnot(exists("t1", envir = .GlobalEnv), exists("t2", envir = .GlobalEnv))

## 4. example(text, give.lines = TRUE) resolves graphics::text examples
lines <- example(text, give.lines = TRUE)
stopifnot(length(lines) > 10L, any(grepl("Latin-1", lines, fixed = TRUE)))

cat("OK\n")
"#,
        )
        .expect("demo/example/find.package regression suite");
    assert!(
        output.contains("Your balance is 120"),
        "output was: {output}"
    );
    assert!(output.ends_with("OK\n"), "output was: {output}");
}
