use r_runtime::embed::PureSession;

/// GNU's mathlib warning discipline exactly — a NaN produced from
/// non-NaN input signals "NaNs produced" through the condition system
/// immediately: tryCatch catches it, the condition call reads the
/// primitive's own invocation, suppressWarnings and muffleWarning both
/// silence it, and warn>=2 escalates with the conversion prefix exactly
/// as the oracle arranges, unhandled warnings deferring into the
/// end-of-task print exactly as PrintWarnings arranges.
#[test]
fn math_nan_warnings_signal_through_conditions() {
    let mut session = PureSession::try_new().expect("initialize session");
    let script = r#"cat(tryCatch(sqrt(-1), warning=function(x) paste("WARN", conditionMessage(x))), "\n")
cat(tryCatch(sqrt(-1), warning=function(x) paste(deparse(conditionCall(x)), collapse="")), "\n")
cat(tryCatch(log(-1), warning=function(x) paste("WARN", conditionMessage(x))), "\n")
cat(suppressWarnings(sqrt(-1)), "\n")
cat(withCallingHandlers(sqrt(-1), warning=function(w) invokeRestart("muffleWarning")), "\n")
cat(tryCatch({options(warn=2); sqrt(-1)}, error=function(x) paste("ERR", conditionMessage(x))), "\n")
options(warn=0)
cat(sqrt(c(4, -1, 9)), "\n")
"#;
    let output = session.eval_output(script).unwrap();
    assert_eq!(
        output,
        "WARN NaNs produced \n\
         sqrt(-1) \n\
         WARN NaNs produced \n\
         NaN \n\
         NaN \n\
         ERR (converted from warning) NaNs produced \n\
         2 NaN 3 \n\
         Warning message:\n\
         In sqrt(c(4, -1, 9)) : NaNs produced\n"
    );
}
