#![forbid(unsafe_code)]

use r_base::session::Session;

fn import(session: &mut Session, package: &str, directives: &str, source: &str) {
    r_core::vfile::enable_browser_files(&mut session.heap);
    let description = format!("Package: {package}\nVersion: 0.1.1\n");
    for (name, text) in [
        ("DESCRIPTION", description.as_str()),
        ("NAMESPACE", directives),
        ("R/main.R", source),
    ] {
        let imported = r_core::vfile::import_browser_file(
            &mut session.heap,
            &format!("probe/{package}/{name}"),
            text.as_bytes().to_vec(),
        );
        assert!(imported.is_ok(), "import {name} failed: {imported:?}");
    }
}

#[test]
fn export_patterns_match_local_names_including_explicit_hidden_names() {
    let mut session = Session::try_new().expect("initialize session");
    import(
        &mut session,
        "patternlab",
        r#"exportPattern("^(pub|Visible)[[:alpha:]]+$")
exportPattern("^[.]also$")
export(pubOne)"#,
        r#"pubOne <- function() 1L
pubTwo <- function() 2L
VisibleX <- 3L
pub4 <- 4L
.also <- 5L
private <- function() 6L"#,
    );
    session
        .eval_script(
            r#"
        .libPaths("/probe")
        ns <- loadNamespace("patternlab")
        stopifnot(setequal(getNamespaceExports(ns),c(".also","VisibleX","pubOne","pubTwo")),
                  patternlab::pubTwo()==2L,patternlab::.also==5L,
                  inherits(try(patternlab::pub4,silent=TRUE),"try-error"))
    "#,
        )
        .unwrap();
}

#[test]
fn s4_exports_and_selected_imports_include_the_matching_metadata() {
    let mut session = Session::try_new().expect("initialize session");
    import_classlab(&mut session);
    import(
        &mut session,
        "uselab",
        r#"importClassesFrom(classlab, Pebble)
importMethodsFrom(classlab, weightOf)
importFrom(classlab, makeStone)
export(readStone)"#,
        r#"readStone <- function() weightOf(makeStone())"#,
    );
    session.eval_script(r#"
        .libPaths("/probe")
        ns <- loadNamespace("uselab")
        stopifnot(setequal(getNamespaceExports("classlab"),
                           c(".__C__GravelBag",".__C__Pebble",".__T__weightOf:classlab","makeStone","weightOf")),
                  setequal(ls(parent.env(ns),all.names=TRUE),
                           c(".__C__Pebble",".__T__weightOf:classlab","makeStone","weightOf")))
        invisible(gc())
        stopifnot(identical(uselab::readStone(),3))
    "#).unwrap();
}
fn import_classlab(session: &mut Session) {
    import(
        session,
        "classlab",
        r#"importFrom(methods, setClass, setGeneric, setMethod, new)
exportClasses(Pebble)
exportClassPattern("^Gravel")
exportMethods(weightOf)
export(makeStone)"#,
        r#"setClass("Pebble", slots=c(weight="numeric"))
setClass("GravelBag", slots=c(count="integer"))
setClass("PrivateStone", slots=c(code="integer"))
setGeneric("weightOf",function(x) standardGeneric("weightOf"))
setMethod("weightOf","Pebble",function(x) x@weight)
makeStone <- function() new("Pebble",weight=3)"#,
    );
}

#[test]
fn two_providers_extend_the_same_generic_without_losing_methods() {
    let mut session = Session::try_new().expect("initialize session");
    import_classlab(&mut session);
    import(
        &mut session,
        "extraweight",
        r#"importFrom(methods, setClass, setMethod, new)
importFrom(classlab, weightOf)
exportClasses(Sand)
exportMethods(weightOf)
export(makeSand)"#,
        r#"setClass("Sand", slots=c(weight="numeric"))
setMethod("weightOf","Sand",function(x) x@weight*2)
makeSand <- function() new("Sand",weight=10)"#,
    );
    import(
        &mut session,
        "bothweights",
        r#"importMethodsFrom(classlab, weightOf)
importMethodsFrom(extraweight, weightOf)
importFrom(classlab, makeStone)
importFrom(extraweight, makeSand)
export(readBoth)"#,
        r#"readBoth <- function() c(weightOf(makeStone()), weightOf(makeSand()))"#,
    );
    session
        .eval_script(
            r#"
        .libPaths("/probe")
        ns <- loadNamespace("bothweights")
        invisible(gc())
        stopifnot(setequal(ls(parent.env(ns)[[".__T__weightOf:classlab"]],all.names=TRUE),
                           c("Pebble","Sand")),
                  identical(bothweights::readBoth(),c(3,20)))
    "#,
        )
        .unwrap();
}

#[test]
fn a_private_class_is_rejected_and_an_ordinary_function_is_not_a_method() {
    let mut session = Session::try_new().expect("initialize session");
    import_classlab(&mut session);
    import(
        &mut session,
        "plainlab",
        r#"exportClasses(Unknown)
exportMethods(unknownMethod)
importMethodsFrom(classlab,makeStone)
exportPattern(".*")"#,
        r#"value <- 4L"#,
    );
    import(
        &mut session,
        "badclass",
        r#"importClassesFrom(classlab,PrivateStone)"#,
        r#"value <- 4L"#,
    );
    session
        .eval_script(
            r#"
        .libPaths("/probe")
        ns <- suppressMessages(loadNamespace("plainlab"))
        stopifnot(setequal(getNamespaceExports(ns),"value"),
                  length(ls(parent.env(ns),all.names=TRUE))==0L)
        msg <- tryCatch(loadNamespace("badclass"), error=conditionMessage)
        stopifnot(identical(msg, "class \"PrivateStone\" is not exported by 'namespace:classlab'"))
    "#,
        )
        .unwrap();
}
