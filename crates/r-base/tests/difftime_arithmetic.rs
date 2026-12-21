#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn difftime_arithmetic_units_attributes_and_errors_follow_gnu() {
    Session::try_new().expect("initialize session").eval_script(r##"
hr <- as.difftime(c(a = 1, b = NA_real_), units = "hours")
minutes <- as.difftime(30, units = "mins")
ints <- structure(c(a = 1L, b = NA_integer_), class = "difftime", units = "hours")
stopifnot(
    identical(hr + minutes, as.difftime(c(a = 5400, b = NA_real_), units = "secs")),
    identical(minutes - hr, as.difftime(c(a = -1800, b = NA_real_), units = "secs")),
    identical(hr + hr, as.difftime(c(a = 2, b = NA_real_), units = "hours")),
    identical(hr + hr, 2 * hr), identical(hr, (hr * 2) / 2),
    identical(1:3 + minutes, as.difftime(31:33, units = "mins")),
    identical(minutes - 1:3, as.difftime(29:27, units = "mins")),
    identical(minutes + numeric(), as.difftime(numeric(), units = "mins")),
    identical(ints + ints, structure(c(a = 2L, b = NA_integer_), class = "difftime", units = "hours")),
    identical(ints - minutes, hr - minutes), identical(ints > minutes, c(a = TRUE, b = NA)),
    identical(units(minutes), "mins"), identical(units(hr), "hours"))
message_of <- function(x) tryCatch(x, error = conditionMessage)
stopifnot(
    identical(message_of(2 / hr), 'second argument of / cannot be a "difftime" object'),
    identical(message_of(hr * minutes), 'both arguments of * cannot be "difftime" objects'),
    identical(message_of(hr ^ 2), "'^' not defined for \"difftime\" objects"),
    identical(message_of(hr %% 2), "'%%' not defined for \"difftime\" objects"))
day <- as.Date("2020-02-03")
offset <- as.difftime(c(12, 36, -12, -36, 60, NA_real_), units = "hours")
whole <- c(0, 2, 0, -2, 2, NA_real_)
stopifnot(identical(day + offset, day + whole),
          identical(offset + day, day + whole),
          identical(day - offset, day - whole),
          identical(day + ints, day + c(0, NA_real_)))
"##).unwrap();
}
