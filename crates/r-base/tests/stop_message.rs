#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn stop_message_is_bounded_even_when_caught() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        for (n in 8188:8193) for (tail in c("", "é","中","🌐")) {
            x <- paste0(strrep("A",n),tail)
            m <- tryCatch(stop(x,call.=FALSE),error=conditionMessage)
            want <- if (nchar(x,"bytes") <= 8190L) x else strrep("A",min(8190L,n))
            stopifnot(identical(m,want),identical(m,geterrmessage()),validUTF8(m))
        }
        result <- withVisible(.Internal(seterrmessage(strrep("y",9000))))
        stopifnot(is.null(result$value), !result$visible)
        stopifnot(nchar(geterrmessage(),"bytes")==8191L)
    "#,
        )
        .unwrap();
}
