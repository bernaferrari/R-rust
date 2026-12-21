#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn c_posixct_preserves_only_unanimous_tzone_and_aggregates_plain_instants() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"x <- structure(rep(0, 4), class = c('POSIXct', 'POSIXt'))
a <- data.frame(nm = c('a', 'b', 'a', 'b'), time = x)
b <- with(a, aggregate(time, list(nm = nm), max))
cat('agg', inherits(b$x, 'POSIXt'), paste(class(b$x), collapse='|'), length(b$x), is.null(attr(b$x, 'tzone')), '\n')
u <- as.POSIXct('2020-01-01', tz = 'UTC')
same <- c(u, u)
cat('same', paste(class(same), collapse='|'), paste(attr(same, 'tzone'), collapse='|'), length(same), '\n')
mixed <- c(u, x[1])
cat('mixed', paste(class(mixed), collapse='|'), is.null(attr(mixed, 'tzone')), length(mixed), '\n')
plain <- c(x[1], x[2])
cat('plain', paste(class(plain), collapse='|'), is.null(attr(plain, 'tzone')), length(plain), '\n')
"#,
        )
        .expect("POSIXct concatenation probe");
    assert_eq!(
        output,
        concat!(
            "agg TRUE POSIXct|POSIXt 2 TRUE \n",
            "same POSIXct|POSIXt UTC 2 \n",
            "mixed POSIXct|POSIXt TRUE 2 \n",
            "plain POSIXct|POSIXt TRUE 2 \n",
        )
    );
}
