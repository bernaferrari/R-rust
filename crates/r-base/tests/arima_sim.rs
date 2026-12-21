#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn arima_sim_rejects_nonpositive_series_lengths() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"msg <- function(n, model) tryCatch({ arima.sim(model, n); 'ok' }, error=function(e) conditionMessage(e))
cat(msg(0, list(order=c(0,0,0))), '\n')
cat(msg(0, list(order=c(1,0,0), ar=0.7)), '\n')
cat(msg(-1, list(order=c(0,0,1), ma=0.7)), '\n')
cat(length(arima.sim(list(order=c(0,0,0)), n=3)), '\n')
"#,
        )
        .expect("arima.sim length validation probe");
    assert_eq!(
        output,
        concat!(
            "'n' must be strictly positive \n",
            "'n' must be strictly positive \n",
            "'n' must be strictly positive \n",
            "3 \n",
        )
    );
}
