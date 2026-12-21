#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn sys_getenv_coerces_unset_and_honors_names() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"cat(Sys.getenv('__RPORT_NO_SUCH__', FALSE), '\n')
cat(if(Sys.getenv('_R_CHECK_DO_R_TIMING_', FALSE)) 1 else 2, '\n')
cat(Sys.getenv(c('__RPORT_NO_SUCH__','__RPORT_NO_SUCH2__'), 'zz'), '\n')
cat(paste(names(Sys.getenv(c('__RPORT_NO_SUCH__','__RPORT_NO_SUCH2__'), 'zz')), collapse=','), '\n')
cat(is.null(names(Sys.getenv(c('__RPORT_NO_SUCH__','__RPORT_NO_SUCH2__'), 'zz', names=FALSE))), '\n')
cat(paste(names(Sys.getenv('__RPORT_NO_SUCH__', 'zz', names=TRUE)), collapse=','), '\n')
cat(tryCatch(Sys.getenv('__RPORT_NO_SUCH__', NULL), error=function(e) conditionMessage(e)), '\n')
"#,
        )
        .expect("Sys.getenv probe");
    assert_eq!(
        output,
        concat!(
            "FALSE \n",
            "2 \n",
            "zz zz \n",
            "__RPORT_NO_SUCH__,__RPORT_NO_SUCH2__ \n",
            "TRUE \n",
            "__RPORT_NO_SUCH__ \n",
            "wrong type for argument \n",
        )
    );
}
