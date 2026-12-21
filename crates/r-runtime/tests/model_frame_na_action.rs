use r_runtime::embed::PureSession;

#[test]
fn model_frame_respects_missing_data_policy() {
    let mut session = PureSession::try_new().expect("initialize session");
    let output = session
        .eval_output(
            r#"
            d <- data.frame(v = c(1, NA, 3), g = c("a", "a", "a"))
            stopifnot(identical(aggregate(v ~ g, d, sum)$v, 4))
            frame <- function(action = na.pass) model.frame(v ~ g, d, na.action = action)
            stopifnot(nrow(frame()) == 3L, nrow(frame(na.omit)) == 2L)
            options(na.action = "na.pass")
            stopifnot(is.na(aggregate(v ~ g, d, sum)$v))
            attr(d, "na.action") <- "na.omit"
            stopifnot(nrow(model.frame(v ~ g, d)) == 2L)
            stopifnot(nrow(model.frame(v ~ g, d, na.action = NULL)) == 3L)
            first <- function(frame) frame[1L, , drop = FALSE]
            stopifnot(nrow(model.frame(v ~ g, d, na.action = first)) == 1L)
            attr(d, "na.action") <- 2L
            stopifnot(nrow(model.frame(v ~ g, d)) == 3L)
            options(na.action = NULL)
            stopifnot(inherits(try(model.frame(v ~ g, d), silent = TRUE), "try-error"))
            cat("ok")
            "#,
        )
        .unwrap();
    assert_eq!(output, "ok");
}
