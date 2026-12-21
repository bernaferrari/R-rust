#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn compose_and_partial_capture_once_and_forward_named_arguments() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
f <- Compose(function(a,b) a+b, "sqrt", function(x) x+1)
stopifnot(identical(f(3,6),4), identical(Compose(identity)(1:5),1:5))
stopifnot(identical(tryCatch(Compose(),error=conditionMessage),"No functions specified"))
keep <- function(x,...) list(x,...)
n <- 0L
g <- Partial(keep, {n<<-n+1L; 10L}, y=2)
invisible(gc())
stopifnot(n==1L,identical(g(z=1),list(10L,y=2,z=1)),identical(g(),list(10L,y=2)),n==1L)
stopifnot(identical(Funcall(sum,1:3,na.rm=TRUE),6L),identical(dontCheck,identity))
stopifnot(identical(Partial("+",3)(4),7))
"#,
        )
        .unwrap();
}
