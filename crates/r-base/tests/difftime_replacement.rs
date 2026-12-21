#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn difftime_replacement_converts_the_rhs_without_mutating_aliases() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
## "difftime" objects pmin() .. & modifications when "units" differ -- PR#18066
x_hr <- as.difftime(1:10, units = "hours")
y_hr <- as.difftime( 5,   units = "hours")
y_mi <- `units<-`(y_hr, "mins")
x_na <- `[<-`(x_hr, 2L, NA_real_)
stopifnot(exprs = { ## these all are FALSE in R <= 4.0.*
    inherits(rep(y_hr, 5L), "difftime")
    identical(`[<-`(x_hr, 1L, y_hr), `[<-`(x_hr, 1L, y_mi))
    identical(pmin(x_hr, y_hr), pmin(x_hr, y_mi))
    identical(pmin(x_na, y_hr, na.rm = TRUE),
              pmin(x_na, y_mi, na.rm = TRUE))
})
## objects became wrong without warning in R <= 4.0.x

stopifnot(identical(pmax(x_hr, y_hr), pmax(x_hr, y_mi)))
original <- as.difftime(c(a = 2, b = 7, c = 4), units = "days")
changed <- original
rhs <- as.difftime(c(12, NA_real_), units = "hours")
changed[c("a", "c")] <- rhs
stopifnot(identical(changed, as.difftime(c(a = 0.5, b = 7, c = NA_real_), units = "days")),
          identical(original, as.difftime(c(a = 2, b = 7, c = 4), units = "days")),
          identical(rhs, as.difftime(c(12, NA_real_), units = "hours")))
changed[] <- y_mi
stopifnot(identical(as.numeric(changed), rep(5/24, 3L)), units(changed) == "days")
"##,
        )
        .unwrap();
}
