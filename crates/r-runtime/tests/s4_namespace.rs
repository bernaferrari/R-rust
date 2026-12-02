use r_runtime::embed::PureSession;

#[test]
fn standard_class_definitions_load_and_instances_keep_independent_slots() {
    let mut session = PureSession::new();
    let output = session
        .eval_output(
            r#"
        d <- methods:::.__C__standardGeneric
        stopifnot(isS4(d), identical(d@className, attr(d, "className")),
                  is.function(d@prototype))
        first <- new("standardGeneric")
        second <- first
        first@.Data <- function(x) x + 1
        first@generic <- "foo"
        stopifnot(is.function(first), identical(first(1), 2),
                  identical(first@generic, "foo"), !identical(second@generic, "foo"))
        ns <- asNamespace("methods")
        findGeneric <- get("C_R_getGeneric", ns)
        parent <- new.env()
        parent$foo <- first
        child <- new.env(parent=parent)
        child$foo <- function() NULL
        stopifnot(identical(.Call(findGeneric, "foo", TRUE, child, ""), first),
                  is.null(.Call(findGeneric, "foo", FALSE, child, "elsewhere")))
        TRUE
    "#,
        )
        .unwrap();
    assert!(output.ends_with("[1] TRUE\n"), "{output}");
}

#[test]
fn method_tables_use_each_generics_signature_and_survive_registration_errors() {
    let mut session = PureSession::new();
    session
        .eval_output("setGeneric('mix',function(x,y) standardGeneric('mix'))")
        .unwrap();
    let err = session
        .eval_output("setMethod('mix',c(z='numeric'),function(x,y) 'wrong')")
        .unwrap_err();
    assert!(err.to_string().contains("named arguments (‘z’)"));
    let output = session
        .eval_output(
            r#"
        setMethod('mix',c(y='character',x='numeric'),function(x,y) 'matched')
        setGeneric('aa',function(x) standardGeneric('aa'))
        setMethod('aa','numeric',function(x) 'a')
        setGeneric('bb',function(x) standardGeneric('bb'))
        setMethod('bb','numeric',function(x) 'b')
        gc()
        stopifnot(identical(mix(1,'c'), 'matched'), identical(aa(2), 'a'), identical(bb(3), 'b'))
        TRUE
    "#,
        )
        .unwrap();
    assert!(output.ends_with("[1] TRUE\n"), "{output}");
}

#[test]
fn replacing_a_compiled_closure_body_preserves_formals_and_lexical_scope() {
    let mut session = PureSession::new();
    session
        .eval_output(
            r#"
        for (level in 0:3) {
            compiler::enableJIT(level)
            local({
                add <- 4
                f <- compiler::cmpfun(function(x, y = NULL) 42)
                g <- methods::`body<-`(f, value=quote(if(is.null(y)) x + add else y))
                stopifnot(identical(f(1),42), identical(g(2),6), identical(g(1,7),7))
            })
        }
        stopifnot(identical(cumvar(1:3), c(NA_real_, 0.5, 1)))
    "#,
        )
        .unwrap();
}

#[test]
fn primitive_methods_forward_the_original_call_and_missing_arguments() {
    let mut session = PureSession::new();
    let output = session
        .eval_output(include_str!("fixtures/s4-next-method-public-contract.R"))
        .unwrap();
    assert_eq!(
        output,
        include_str!("fixtures/s4-next-method-public-contract.out")
    );
}
