use r_base::session::Session;

#[test]
fn clock_input_supports_character_differences_and_custom_formats() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        x <- as.difftime(c("0:3:20", "11:23:15"))
        stopifnot(identical(units(x), "mins"), identical(as.numeric(x,units="secs"), c(200,40995)),
                  identical(x + x, 2*x), identical(x < 100, c(TRUE, FALSE)))
        y <- as.difftime(c("00:10","03:20"),format="%H:%M",units="mins")
        stopifnot(identical(as.numeric(y), c(10,200)))
        z <- c("00:12:00", "9:7:0", "bad")
        stopifnot(identical(strptime(z,"%X"),strptime(z,"%H:%M:%S")),
                  identical(strptime(z,"%T"),strptime(z,"%H:%M:%S")))
    "#,
        )
        .unwrap();
}

#[test]
fn format_closure_matches_dput_without_truncating_dump() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
op <- options(deparse.max.lines=NULL) # here
oNam <- "simplify2array" # (base function which is not very small)
fn <- get(oNam)
ffn <- format(fn)
dp.1 <- capture.output(dput(fn))
dump(oNam, textConnection("du.1", "w"))
stopifnot(length(ffn) > 3, identical(dp.1, ffn), identical(du.1[-1], dp.1))
options(deparse.max.lines = 2) ## "truncate heavily"
dp.2 <- capture.output(dput(fn))
dump(oNam, textConnection("du.2", "w"))
stopifnot(identical(dp.2, dp.1),
          identical(du.2, du.1))
options(op); rm(du.1, du.2) # connections
    "#,
        )
        .unwrap();
}
