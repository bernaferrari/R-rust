use r_runtime::embed::{PureSession, RResourceLimits, RValue};

#[test]
fn standard_class_definitions_load_and_instances_keep_independent_slots() {
    let mut session = PureSession::try_new().expect("initialize session");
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
    let mut session = PureSession::try_new().expect("initialize session");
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
    let mut session = PureSession::try_new().expect("initialize session");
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
    let mut session = PureSession::try_new().expect("initialize session");
    let output = session
        .eval_output(include_str!("fixtures/s4-next-method-public-contract.R"))
        .unwrap();
    assert_eq!(
        output,
        include_str!("fixtures/s4-next-method-public-contract.out")
    );
}

// Preserve the original warm workload and resource budget after the
// r-embed migration. Each prefix uses the current package fixture.
#[test]
fn s4_next_method_fits_browser_limits_after_package_workflows() {
    macro_rules! contract {
        ($name:literal) => {
            include_str!(concat!("fixtures/", $name, ".R"))
        };
    }
    let preceding = [
        contract!("complex-print-public-contract"),
        contract!("stats-namespace-public-contract"),
        contract!("get-lazy-mode-public-contract"),
        contract!("correlation-public-contract"),
        contract!("palette-public-contract"),
        contract!("tempfile-public-contract"),
        contract!("bincode-public-contract"),
        contract!("print-gap-public-contract"),
        contract!("arima0-public-contract"),
        contract!("utils-console-public-contract"),
        contract!("mapply-public-contract"),
        contract!("sample-condition-contract"),
        contract!("rep-len-admission-contract"),
        contract!("calling-error-handler-public-contract"),
        contract!("calling-warning-handler-public-contract"),
    ];
    for portable in [false, true] {
        let mut session = if portable {
            PureSession::try_new_with_path_policy(Vec::new(), "tmp")
                .expect("initialize confined session")
        } else {
            PureSession::try_new().expect("initialize session")
        };
        if portable {
            session.enable_browser_files();
        }
        let limits = || RResourceLimits {
            max_eval_depth: 1000,
            max_execution_time_ms: 60_000,
            max_alloc_bytes: 64 * 1024 * 1024,
            max_arena_nodes: 500_000,
        };
        session.set_resource_limits(limits());
        for (phase, code) in preceding.into_iter().enumerate() {
            let result = session.eval(code);
            if let RValue::Error(e) = result.typed {
                panic!("portable={portable}; prefix={phase}; {e}");
            }
        }
        session.set_resource_limits(limits());
        let before = session.arena_stats();
        let start = std::time::Instant::now();
        let result = session.eval(include_str!("fixtures/s4-next-method-public-contract.R"));
        println!(
            "warm S4 portable={portable} elapsed={:?} before={before:?} after={:?}",
            start.elapsed(),
            session.arena_stats()
        );
        if let RValue::Error(e) = result.typed {
            panic!("{e}");
        }
        assert_eq!(
            result.output,
            include_str!("fixtures/s4-next-method-public-contract.out")
        );
        assert_eq!(session.eval("1+1").output, "[1] 2\n");
    }
}
