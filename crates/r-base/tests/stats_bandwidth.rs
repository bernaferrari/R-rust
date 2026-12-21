#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn raw_pairs_use_truncation_and_translate_only_for_large_offsets() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
z <- .Call(stats:::C_bw_den,10L,c(-3,0,1,1,7))
stopifnot(identical(z,list(1.01,c(3,0,3,0,0,0,3,0,1,0))))
# Endpoints land in bins 0 and 10. Only distances 0 through 9 fit.
endpoints <- .Call(stats:::C_bw_den,"10",as.double(1:16))
stopifnot(identical(endpoints[[2]],c(5,20,21,16,16,12,11,8,6,4)))
for (x in c(-1e12,1e12)) {
  y <- .Call(stats:::C_bw_den,8L,x+0:3)
  stopifnot(identical(y[[2]],c(0,0,2,1,0,2,0,1)))
}
stopifnot(identical(.Call(stats:::C_bw_den_binned,1:5),c(20,40,26,14,5)),
          identical(.Call(stats:::C_bw_den_binned,65537L),2147516416),
          identical(.Call(stats:::C_bw_den_binned,c(TRUE,FALSE,TRUE)),c(0,0,1)))
"#,
        )
        .unwrap();
}

#[test]
fn cross_validation_scores_and_public_selectors_use_both_binning_paths() {
    Session::try_new().expect("initialize session").eval_script(r#"
x <- c(1,2,1,2)
z <- c(.Call(stats:::C_bw_ucv,4,"0.5",x,c(1.2,2)),
       .Call(stats:::C_bw_bcv,4,0.5,x,1.2),
       .Call(stats:::C_bw_phi4,4,0.5,x,1.2),
       .Call(stats:::C_bw_phi6,4,0.5,x,1.2))
stopifnot(identical(round(z,10),c(-0.1614581669,0.0719496202,0.2287526924,-0.5897770896)),
          is.na(.Call(stats:::C_bw_ucv,4,0.5,x,NA_integer_)),
          !is.nan(.Call(stats:::C_bw_ucv,4,0.5,x,NA_integer_)),
          identical(.Call(stats:::C_bw_phi6,4,10,c(x,NA_real_),1),.Call(stats:::C_bw_phi6,4,10,x,1)))
s <- function(nb) suppressWarnings(c(bw.ucv(1:20,nb),bw.bcv(1:20,nb),bw.SJ(1:20,nb),bw.SJ(1:20,nb,method="dpi")))
stopifnot(identical(round(s(1000),6),c(3.696201,3.702764,3.874882,3.814052)),
          identical(round(s(20),6),c(3.695384,3.702151,3.773801,3.730782)),
          identical(bw.nrd(rep(3,4)),0))
"#).unwrap();
}

#[test]
fn bandwidth_calls_report_gnu_errors_and_guard_empty_bin_storage() {
    Session::try_new().expect("initialize session").eval_script(r#"
err <- function(x) tryCatch(x,error=conditionMessage)
stopifnot(identical(err(.Call(stats:::C_bw_den,4,1:3)), "REAL() can only be applied to a 'numeric', not a 'integer'"),
          identical(err(.Call(stats:::C_bw_den_binned,1)), "INTEGER() can only be applied to a 'integer', not a 'double'"),
          identical(err(.Call(stats:::C_bw_ucv,3,1,1)), "Incorrect number of arguments (3), expecting 4 for 'bw_ucv'"),
          identical(err(bw.SJ(c(NA,2,3))),"non-finite x[1] in bandwidth calculation"),
          identical(err(bw.ucv(c(1,NaN,3,4))),"non-finite x[2] in bandwidth calculation"),
          identical(err(bw.bcv(c(3,3,3))),"data are constant in bandwidth calculation"))
# Never index a zero-length buffer, even on direct calls that bypass the R checks.
stopifnot(identical(.Call(stats:::C_bw_den_binned,integer()),numeric()),
          identical(err(.Call(stats:::C_bw_den,0,c(1,2))),"invalid 'nb'"))
"#).unwrap();
}

#[test]
fn bandwidth_workspaces_respect_the_session_cap() {
    let mut session = Session::try_new().expect("initialize session");
    for expr in [
        ".Call(stats:::C_bw_den,200000L,c(1,2))",
        ".Call(stats:::C_bw_den_binned,1:200000)",
    ] {
        session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 512 * 1024);
        let err = session.eval_script(expr).unwrap_err();
        assert!(err.to_string().contains("memory limit exceeded"), "{err}");
        assert!(!session.heap.limits.memory_cap_tripped);
        session.heap.limits.memory_cap_bytes = None;
    }
    session
        .eval_script("invisible(gc()); stopifnot(identical(.Call(stats:::C_bw_den_binned,2L),1))")
        .unwrap();
}
