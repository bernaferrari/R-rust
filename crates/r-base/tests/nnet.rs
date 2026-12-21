#![forbid(unsafe_code)]

use r_base::session::Session;

// Minimal namespace for exercising the registered interface directly.
// The everyday analysis workflow separately runs the original CRAN archive.
fn session(version: &str, library: &str) -> Result<Session, r_base::session::BootstrapError> {
    let mut s = Session::try_new()?;
    r_core::vfile::enable_browser_files(&mut s.heap);
    for (name, text) in [
        (
            "DESCRIPTION",
            format!("Package: nnet\nVersion: {version}\nNeedsCompilation: yes\n"),
        ),
        (
            "NAMESPACE",
            format!("useDynLib({library}, .registration=TRUE)\nexport(symbol)\n"),
        ),
        (
            "R/lookup.R",
            "symbol <- function(name) get(name, asNamespace('nnet'))\n".to_string(),
        ),
    ] {
        let imported = r_core::vfile::import_browser_file(
            &mut s.heap,
            &format!("library/nnet/{name}"),
            text.into_bytes(),
        );
        assert!(imported.is_ok(), "import {name} failed: {imported:?}");
    }
    let res = s.eval_script(".libPaths('/library')");
    assert!(res.is_ok(), "set libPaths failed: {res:?}");
    Ok(s)
}

const LOAD: &str = r#"
library(nnet)
reject <- function(expr) inherits(try(expr, silent=TRUE), "try-error")
setup <- symbol("VR_set_net")
predictor <- symbol("VR_nntest")
unset <- symbol("VR_unset_net")
predict_one <- function() .C(predictor,3L,c(1,2,3),result=double(3),c(-2,3))$result
"#;

#[test]
fn model_survives_gc_and_failed_requests_but_does_not_cross_sessions() {
    let mut a = session("7.3-21", "nnet").expect("initialize session");
    let mut b = session("7.3-21", "nnet").expect("initialize session");
    a.eval_script(LOAD).unwrap();
    b.eval_script(LOAD).unwrap();
    a.eval_script(
        r#"
        invisible(.C(setup, c(1L,0L,1L),c(0L,0L,0L,2L),c(0L,1L),c(0,0),2L,0L,0L,0L))
        invisible(gc())
        stopifnot(identical(predict_one(),c(1,4,7)))
    "#,
    )
    .unwrap();
    b.eval_script("stopifnot(reject(predict_one())); invisible(.C(unset))")
        .unwrap();
    a.eval_script(
        r#"
        stopifnot(reject(.C(setup, c(1L,0L,1L),c(0L,0L,0L,2L),c(0L,2L),c(0,0),2L,0L,0L,0L)),
                  reject(.C(predictor,3L,1.0,double(3),c(-2,3))),
                  reject(.C(predictor,3L,c(1,2,3),double(2),c(-2,3))),
                  reject(.C(predictor,3L,c(1,2,3),double(3),c(-2,NA_real_))),
                  reject(.C("VR_unset_net")), reject(.C(unset, 1L)),
                  identical(predict_one(),c(1,4,7)))
        invisible(.C(unset))
        stopifnot(reject(predict_one()))
    "#,
    )
    .unwrap();
}

#[test]
fn only_the_supported_package_and_library_can_register() {
    for (version, library) in [("7.3-20", "nnet"), ("7.3-21", "other")] {
        let mut s = session(version, library).expect("initialize session");
        s.eval_script(
            r#"
            stopifnot(inherits(try(library(nnet), silent=TRUE),"try-error"),
                      !("nnet" %in% loadedNamespaces()))
        "#,
        )
        .unwrap();
    }
}

#[test]
fn package_local_routines_share_a_single_dll() {
    let mut s = session("7.3-21", "nnet").expect("initialize session");
    s.eval_script(
        r#"
library(nnet)
dll <- getLoadedDLLs()[["nnet"]]
regs <- getDLLRegisteredRoutines(dll)$.C
stopifnot(identical(names(regs), c("VR_dfunc", "VR_dovm", "VR_nnHessian", "VR_nntest",
                                    "VR_set_net", "VR_summ2", "VR_unset_net")),
          identical(unname(vapply(regs, function(x) x$numParameters, integer(1L))),
                    c(3L, 12L, 5L, 4L, 8L, 5L, 0L)))
for (routine in regs) {
    stopifnot(identical(routine$dll[["info"]], dll[["info"]]),
              identical(routine$dll[["handle"]], dll[["handle"]]))
}
"#,
    )
    .unwrap();
}
