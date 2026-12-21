#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn backsolve_uses_rhs_row_stride_for_matrix_columns() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            "r <- rbind(c(1,2,3),c(0,1,1),c(0,0,2))\nb <- c(8,4,2,1)\nx <- backsolve(r, cbind(b,b))\ncat(paste(sprintf('%.17g', as.vector(x)), collapse=','), identical(x[,1], x[,2]), '\\n')\n",
        )
        .expect("backsolve probe");
    assert_eq!(output, "-1,3,1,-1,3,1 TRUE \n");
}
