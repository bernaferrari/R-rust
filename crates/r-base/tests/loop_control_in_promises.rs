#![forbid(unsafe_code)]
use r_base::session::Session;
#[test]
fn loop_control_in_promises() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
forward <- function(x) { on.exit(invisible(gc()));force(x) }
visited <- integer()
for(i in 1:5){
    forward({if(i==2)next; if(i==4)break})
    visited<-c(visited,i)
}
stopifnot(identical(visited,c(1L,3L)))
inner <- function(x) {
    for (j in 1:2) {
        if (j==2) force(x)
    }
    stop("jump did not leave the forcing loop")
}
visited <- integer()
for(i in 1:5){
    visited<-c(visited,i)
    inner(if (i==3) break else next)
}
stopifnot(identical(visited,1:3))
detached <- function() break
for (i in 1:2) {
    stopifnot(identical(tryCatch(detached(),error=conditionMessage),
                        "no loop for break/next, jumping to top level"))
}
stopifnot(i==2)
"#,
        )
        .unwrap();
}
