#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn uniroot_replaces_infinite_iteration_values_and_reports_endpoint_iterations_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"g <- function(x) exp(5*sign(x)*abs(x)^2.1)
showroot <- function(label, x) cat(label, 'root', format(x$root, digits=12), 'iter', x$iter, 'init.it', x$init.it, 'estim', format(x$estim.prec, digits=12), 'froot', format(x$f.root, digits=12), '\n')
w <- character()
x <- withCallingHandlers(uniroot(function(x) log(g(x)), c(-90,100)), warning=function(e) { w <<- c(w, paste('W', conditionMessage(e))); invokeRestart('muffleWarning') })
cat('warnings', length(w), paste(w, collapse='|'), '\n')
showroot('main', x)
showroot('zero-end', uniroot(function(x) x, c(0,1)))
showroot('simple', uniroot(function(x) x, c(-1,1)))
"#,
        )
        .expect("uniroot probe");
    assert_eq!(
        output,
        concat!(
            "warnings 2 W -Inf replaced by maximally negative value|W -Inf replaced by maximally negative value \n",
            "main root 2.59102926401e-05 iter 39 init.it NA estim 6.103515625e-05 froot 1.16751341859e-09 \n",
            "zero-end root 0 iter 0 init.it NA estim 0 froot 0 \n",
            "simple root 0 iter 1 init.it NA estim 1 froot 0 \n",
        )
    );
}
