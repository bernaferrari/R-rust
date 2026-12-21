#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn adjustcolor_validates_offset_before_forcing_the_transform() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
stopifnot(is.function(grDevices::adjustcolor), !is.primitive(grDevices::adjustcolor))
error <- function(x) tryCatch(x, error=conditionMessage)
stopifnot(
    identical(error(adjustcolor("red", offset=1:2, transform=stop("unused"))),
              "length(offset)%%4L == 0L is not TRUE"),
    identical(error(adjustcolor("red", transform=1:4)),
              "!is.null(d <- dim(transform)) is not TRUE"),
    identical(error(adjustcolor("red", transform=diag(3))),
              "d == c(4L, 4L) are not all TRUE"),
    identical(error(adjustcolor("bogus")), "invalid color name 'bogus'"),
    identical(error(adjustcolor(0)), "numerical color values must be positive")
)
"##,
        )
        .unwrap();
}

#[test]
fn adjustcolor_transforms_channels_and_recycles_column_offsets() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
stopifnot(
    identical(adjustcolor(factor(c("red","blue")), red.f=stop("unused"),
                          transform=diag(4)[c(3,2,1,4),]),
              c("#0000FFFF", "#FF0000FF")),
    identical(adjustcolor(c("red", "green"), offset=c(0,0,.25,-.5,.25,0,0,-1)),
              c("#FF004080", "#40FF0000")),
    identical(adjustcolor(c(NA_character_, "transparent", "#FFF", "#ABC6")),
              c("#FFFFFF00", "#FFFFFF00", "#FFFFFFFF", "#AABBCC66")),
    identical(adjustcolor(1L), "#000000FF")
)
warnings <- character()
withCallingHandlers({
    stopifnot(identical(adjustcolor("red", offset=rep(.5, 8)), "#FF8080FF"),
              identical(adjustcolor(character()), character()))
}, warning=function(w) {
    gc()
    warnings <<- c(warnings, conditionMessage(w))
    invokeRestart("muffleWarning")
})
stopifnot(identical(warnings, c("data length differs from size of matrix: [8 != 4 x 1]",
                                "non-empty data for zero-extent matrix")))
"##,
        )
        .unwrap();
}
