#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn seq_int_respects_explicit_length_and_zero_step() {
    Session::try_new().expect("initialize session").eval_script(r#"
## seq.default() w/ integer overflow in border cases: -- PR#17497, Suharto Anggono
stopifnot(is.integer(iMax <- .Machine$integer.max), iMax == 2^31-1,
          is.integer(iM2 <- iMax-1L), # = 2^31 - 2
          (t30 <- 1073741824L) == 2^30 ,
          is.integer(i3t30 <- c(-t30, 0L, t30)))
for(seq in c(seq, seq.int)) # seq() -> seq.default() to behave as seq.int() :
  stopifnot(exprs = {
    seq(iM2, length=2L) == iM2:(iM2+1L) # overflow warning and NA
    seq(iM2, length=3L) == iM2:(iM2+2 ) # Error in if (from == to) ....
              seq(-t30, t30, length=3) == i3t30 # overflow warning and NA
    ## Next two ok for the "seq.cumsum-patch" (for "seq.double-patch", give "double"):
    identical(seq(-t30, t30, length=3L),  i3t30)# Error in if(is.integer(del <- to - from)
    identical(seq(-t30, t30, t30)      ,  i3t30)# Error .. invalid '(to-from)/by'+NA warn.
  })
## each of these gave integer overflows  errors  or  NA's + warning in  R <= 3.5.x
stopifnot(identical(7:10, seq.default(7L, along.with = 4:1) ))
## errored for almost a day after r76062


## seq.int(*, by=<int.>, length = n) for non-integer 'from' or 'to'
stopifnot(exprs = {
    identical(seq.int(from = 1.5, by = 2, length = 3),
              s <- seq(from = 1.5, by = 2, length = 3))
    s == c(1.5, 3.5, 5.5)
    identical(seq.int(to = -0.1, by = -2, length = 2),
              s <- seq(to = -0.1, by = -2, length = 2))
    all.equal(s, c(1.9, -0.1))
    identical(seq.int(to = pi, by = 0, length = 1), pi)
})
## returned integer sequences in all R versions <= 3.5.1

stopifnot(identical(seq.int(from=2,by=0,length.out=3), c(2L,2L,2L)),
          identical(seq.int(to=1.5,by=0,along.with=letters[1:3]), c(1.5,1.5,1.5)),
          identical(seq.int(3L,3L,by=0),3L),
          identical(seq.int(0L,0,by=0),0),
          identical(seq.int(1,2,by=0,length.out=0),integer()),
          identical(seq.int(to=0.1,by=-0.2,length.out=4)[4L],0.1),
          identical(seq.int(-1e308,1e308,length.out=3), c(-1e308,0,1e308)),
          identical(tryCatch(seq.int(1,2,by=0),error=conditionMessage), "invalid '(to - from)/by'"),
          identical(tryCatch(seq.int(1,2,by=0,length.out=3),error=conditionMessage), "too many arguments"))
 "#).unwrap();
}

#[test]
fn seq_int_checks_step_direction_and_computes_endpoints_by_index() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
err <- function(expr) tryCatch(expr, error=conditionMessage)
stopifnot(identical(err(seq.int(1.2,1,by=1)),"wrong sign in 'by' argument"),
          identical(err(seq.int(1,1.2,by=-1)),"wrong sign in 'by' argument"),
          identical(err(seq.int(1:2,5,by=1)),"'from' must be of length 1"),
          identical(err(seq.int(1,Inf)),"'to' must be a finite number"),
          identical(err(seq.int(1,2,by=1e-30)),"'by' argument is much too small"),
          identical(seq.int(0,.3,by=.1), c(0,.1,.2,.3)),
          identical(seq.int(0,-.3,by=-.1), c(0,-.1,-.2,-.3)),
          identical(seq.int(1e16,1e16-2,by=1), 1e16),
          identical(seq.int(1,0,by=1e12), 1),
          identical(seq.int(-1e308,1e308,by=1e308), c(-1e308,0,1e308)),
          identical(seq.int(9L,1L,by=-2L),c(9L,7L,5L,3L,1L)),
          identical(seq.int(9,1,by=-2),c(9,7,5,3,1)),
          identical(seq.int(0),1:0),identical(seq.int(-2),1:-2),
          identical(seq.int(8:12),1:5),
          identical(seq.int(-2147483648,-2147483646), c(-2147483648,-2147483647,-2147483646)),
          identical((-2147483646):(-2147483648),c(-2147483646,-2147483647,-2147483648)))
"#,
        )
        .expect("seq int checks step direction and computes endpoints by index");
}

#[test]
fn seq_interpolates_when_finite_endpoints_have_an_infinite_span() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
## more systematically: ------------------------------------------------------
## test a series
B <- .Machine$double.xmax; B. <- 1.79769e308
Lby  <- lapply(1:25, function(N)     seq.int(-.99*B, B ,   by = N*2e306) / B)
LbyR <- lapply(1:25, function(N) seq.default(-.99*B, B ,   by = N*2e306) / B)
Llen <- lapply(2:26, function(N)     seq.int(- B,    B., length.out = N) / B)
LleR <- lapply(2:26, function(N) seq.default(- B,    B., length.out = N) / B)
## first diff  should be constant
relE <- function(x) { m <- mean(x); max(abs(x - m) / m) }
relEdiff <- function(L) vapply(lapply(L, diff), relE, 1.23)
by <- 1e307
stopifnot(exprs = {
    ## C = R :  seq.int() <==> seq.default :
    all.equal(Lby , LbyR, tol=1e-15)
    all.equal(Llen, LleR, tol=1e-15)
    ## by :
    abs(diff(s <- seq.int(-1.5e308, 1e308, by=by))/by - 1) < 1e-14
    is.matrix(rng <- vapply(Lby, range, numeric(2)))
    all.equal(rep(-.99, 25), rng[1,])
    0.79 <= rng[2,] ; rng[2,] <= 0.991
    ## length.out
    is.matrix(rng <- vapply(Llen, range, numeric(2)))
    all.equal(rep( -1,  25), rng[1,])
    all.equal(rep(B./B, 25), rng[2,])
    ## first diff s:
    abs(relEdiff(Llen) / lengths(Llen)^1.5) < 2e-16 # see max ~3e-17
    abs(relEdiff(Llen) / lengths(Llen)^1.5) < 2e-16 #   (ditto)
})
for (sign in c(-1, 1)) {
    start <- sign * B
    end <- -sign * B.
    for (n in c(1L, 2L, 3L, 4L, 33L, 101L)) {
        s <- seq.default(start, end, length.out = n)
        stopifnot(length(s) == n, is.finite(s), identical(s[1L], start),
                  n == 1L || identical(s[n], end),
                  identical(s, seq(start, end, along.with = seq_len(n))))
    }
}
stopifnot(identical(seq(-1e308, 1e308, length.out = 3), c(-1e308, 0, 1e308)))
"##,
        )
        .unwrap();
}

#[cfg(all(target_arch = "aarch64", target_os = "macos"))]
#[test]
fn seq_int_matches_arm64_rounding_at_a_cut_boundary() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- c(-0.999908447265625, 2^-15, 0.999969482421875)
stopifnot(seq.int(x[1], x[3], length.out=21)[11] == 2^-15 - 2^-55,
          identical(as.integer(cut(x, breaks=20)), c(1L,11L,20L)))
"#,
        )
        .unwrap();
}
