use super::*;

#[test]
fn stats_spline_native_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
cs <- get("C_SplineCoef", asNamespace("stats"))
ce <- get("C_SplineEval", asNamespace("stats"))
x <- c(0, .2, .7, 1.4, 2.1, 3.0, 4.3)
y <- sin(x) + x^2 * .1
z <- .Call(cs, 3L, x, y)
stopifnot(identical(names(z), c("method", "n", "x", "y", "b", "c", "d")))
stopifnot(identical(typeof(z$n), "integer"), identical(typeof(z$x), "double"))
stopifnot(identical(sprintf("%.17e", z$b[1:4]),
    c("1.00188138741020927e+00", "1.01937533118799251e+00",
      "9.03059256629103246e-01", "4.51219338995644925e-01")))
stopifnot(identical(sprintf("%.17e", z$c[1:3]),
    c("8.45092795875338476e-02", "2.96043930138212372e-03",
      "-2.35592588419160698e-01")))
u <- c(-.5, 0, .1, .7, 2.0, 4.3, 5)
stopifnot(identical(sprintf("%.17e", .Call(ce, u, z)),
    c("-4.62824032081939563e-01", "0.00000000000000000e+00",
      "1.00897316803086029e-01", "6.93217687237691060e-01",
      "1.30950263017260693e+00", "9.32834063250545076e-01",
      "1.55938261320632909e+00")))
zn <- .Call(cs, 2L, c(0, .3, 1, 2), c(1, 2, 0, 3))
stopifnot(identical(sprintf("%.17e", zn$b),
    c("4.52894121198400157e+00", "9.42117576031997084e-01",
      "-2.08640857293789139e+00", "5.54320428646894570e+00")))
xp <- x; yp <- y; yp[length(yp)] <- yp[1]
zp <- .Call(cs, 1L, xp, yp)
stopifnot(identical(sprintf("%.17e", .Call(ce, c(-1, 0, .7, 4.3, 5), zp)),
    c("6.99613864872479896e-01", "0.00000000000000000e+00",
      "6.93217687237691060e-01", "0.00000000000000000e+00",
      "6.93217687237691282e-01")))
cm <- get("C_monoFC_m", asNamespace("stats"))
stopifnot(identical(sprintf("%.17e", .Call(cm, c(4, 4, 1), c(1, 1))),
    c("2.12132034355964239e+00", "2.12132034355964239e+00",
      "1.00000000000000000e+00")))
## Consuming public lattice: spline, splinefun derivatives, ties, Hyman and
## Fritsch-Carlson all ride the same registered kernels.
sp <- spline(x, y, xout = u, method = "fmm")
stopifnot(identical(sp$x, u), identical(sprintf("%.17e", sp$y), sprintf("%.17e", .Call(ce, u, z))))
fn <- splinefun(x, y, method = "fmm")
stopifnot(identical(sprintf("%.17e", fn(u, deriv = 1)[1:4]),
    c("8.15436057464985820e-01", "1.00188138741020927e+00",
      "1.01470580131340848e+00", "9.03059256629103246e-01")))
fnn <- splinefun(x, y, method = "natural")
stopifnot(identical(sprintf("%.17e", fnn(u, deriv = 1)[1:3]),
    c("1.01216476501383568e+00", "1.01216476501383568e+00",
      "1.01305118173493836e+00")))
xu <- c(3, 1, 2, 2, 4); yu <- c(30, 10, 20, 22, 40)
spt <- spline(xu, yu, xout = c(1, 1.5, 2, 3, 4), ties = mean)
stopifnot(identical(sprintf("%.17e", spt$y),
    c("1.00000000000000000e+01", "1.59375000000000000e+01",
      "2.10000000000000000e+01", "3.00000000000000000e+01",
      "4.00000000000000000e+01")))
xm <- c(0, 1, 2, 4, 7); ym <- c(0, 1, 1.5, 2, 2.2); um <- -1:8
fm <- splinefun(xm, ym, method = "monoH.FC")
stopifnot(identical(sprintf("%.17e", fm(um)[1:5]),
    c("-1.00000000000000000e+00", "0.00000000000000000e+00",
      "1.00000000000000000e+00", "1.50000000000000000e+00",
      "1.80416666666666670e+00")))
sh <- spline(xm, ym, xout = um, method = "hyman")
stopifnot(identical(sprintf("%.17e", sh$y[1:5]),
    c("-1.77392156862745054e+00", "0.00000000000000000e+00",
      "1.00000000000000000e+00", "1.50000000000000000e+00",
      "1.80681372549019614e+00")))
"#;
    session
        .eval_script(script)
        .expect("stats spline native oracle regression");
}

#[test]
fn stats_approx_native_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
ca <- get("C_Approx", asNamespace("stats"))
ct <- get("C_ApproxTest", asNamespace("stats"))
x <- c(0, .2, .7, 1.4, 2.1, 3.0, 4.3)
y <- sin(x) + x^2 * .1
v <- c(-1, 0, .1, .2, .5, .7, 2.0, 4.3, 5, NA)
lin <- .Call(ca, x, y, v, 1L, -9, 8, 0, TRUE)
stopifnot(identical(sprintf("%.17e", lin[1:8]),
    c("-9.00000000000000000e+00", "0.00000000000000000e+00",
      "1.01334665397530610e-01", "2.02669330795061220e-01",
      "4.96998344660639191e-01", "6.93217687237691060e-01",
      "1.28667227569738607e+00", "9.32834063250545076e-01")))
stopifnot(is.na(lin[10]))
con <- .Call(ca, x, y, v, 2L, -9, 8, .25, TRUE)
stopifnot(identical(sprintf("%.17e", con[3:8]),
    c("5.06673326987653050e-02", "2.02669330795061220e-01",
      "3.25306419905718680e-01", "6.93217687237691060e-01",
      "1.21213963915356349e+00", "9.32834063250545076e-01")))
stopifnot(is.null(.Call(ct, x, y, 1L, 0, TRUE)))
stopifnot(identical(conditionMessage(tryCatch(.Call(ct, x, y, 3L, 0, TRUE), error=function(e)e)),
    "approx(): invalid interpolation method"))
stopifnot(identical(conditionMessage(tryCatch(.Call(ct, x, y, 2L, 1.2, TRUE), error=function(e)e)),
    "approx(): invalid f value"))
stopifnot(identical(conditionMessage(tryCatch(.Call(ct, c(1, NA), c(1, 2), 1L, 0, FALSE), error=function(e)e)),
    "approx(x,y, .., na.rm=FALSE): NA values in x are not allowed"))
## Consuming public lattice: approx and approxfun share the registered kernel
## exactly, including rule expansion, NA boundary defaults, constant f and ties.
a2 <- approx(x, y, xout = v, rule = 2)
stopifnot(identical(sprintf("%.17e", a2$y[1:4]),
    c("0.00000000000000000e+00", "0.00000000000000000e+00",
      "1.01334665397530610e-01", "2.02669330795061220e-01")))
af <- approxfun(x, y, rule = 2)
stopifnot(identical(af(v), a2$y))
r21 <- approx(x, y, xout = v, rule = c(2, 1))
stopifnot(r21$y[1] == 0, is.na(r21$y[9]))
ac <- approx(x, y, xout = v, method = "constant", rule = 2, f = .25)
stopifnot(identical(ac$y[2:8], con[2:8]))
afc <- approxfun(x, y, method = "constant", rule = 2, f = .25)
stopifnot(identical(afc(v), ac$y))
xu <- c(3, 1, 2, 2, 4); yu <- c(30, 10, 20, 22, 40)
at <- approx(xu, yu, xout = c(1, 1.5, 2, 3, 4), ties = mean)
stopifnot(identical(sprintf("%.17e", at$y),
    c("1.00000000000000000e+01", "1.55000000000000000e+01",
      "2.10000000000000000e+01", "3.00000000000000000e+01",
      "4.00000000000000000e+01")))
ad <- approx(x, y, n = 7, rule = 2)
stopifnot(identical(sprintf("%.17e", ad$y),
    c("0.00000000000000000e+00", "7.04842259684137940e-01",
      "1.18729542697228929e+00", "1.28959329117170673e+00",
      "1.08009620933231276e+00", "9.92530161030043212e-01",
      "9.32834063250545076e-01")))
"#;
    session
        .eval_script(script)
        .expect("stats approx native oracle regression");
}

#[test]
fn stats_holtwinters_native_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
hw <- get("C_HoltWinters", asNamespace("stats"))
level0 <- structure(double(9), dim = c(3L, 3L), foo = "kept")
trend0 <- double(9)
season0 <- double(12)
z <- .C(hw, as.double(1:12), 12L, .3, .1, .2, 5L, 1L, 4L, 1L, 1L,
    2, 1, double(4), SSE = 0, level = level0, trend = trend0, seasonal = season0)
stopifnot(identical(length(z), 17L))
stopifnot(identical(paste(names(z), collapse = "|"),
    "|||||||||||||SSE|level|trend|seasonal"))
stopifnot(identical(sprintf("%.17e", z$SSE), "6.78200046714108939e+00"))
stopifnot(identical(sprintf("%.17e", z$level),
    c("2.00000000000000000e+00", "3.59999999999999964e+00",
      "5.06200000000000028e+00", "6.41353999999999935e+00",
      "7.67721180000000025e+00", "8.78746570599999899e+00",
      "9.89033946901999883e+00", "1.09811053190633992e+01",
      "1.20575098025218761e+01")))
stopifnot(identical(sprintf("%.17e", z$seasonal[5:8]),
    c("2.80000000000000082e-01", "1.87599999999999961e-01",
      "1.17292000000000132e-01", "6.45576399999999578e-02")))
stopifnot(identical(dim(z$level), c(3L, 3L)), identical(attr(z$level, "foo"), "kept"))
stopifnot(identical(level0, structure(double(9), dim = c(3L, 3L), foo = "kept")))

## The multiplicative branch and its pinned fused multiply-add ordering.
xm <- c(2, 2.7, 3.4, 4.1, 4.8, 5.5, 6.2, 6.9, 7.6, 8.3, 9, 9.7)
zm <- .C(hw, xm, 12L, .3, .1, .2, 5L, 0L, 4L, 1L, 1L,
    2, 1, c(1.1, .9, 1.2, .8), SSE = 0, level = double(9),
    trend = double(9), seasonal = double(12), NAOK = TRUE, DUP = TRUE,
    PACKAGE = "stats")
stopifnot(identical(sprintf("%.17e", zm$SSE), "2.16258618605065074e+01"))
stopifnot(identical(sprintf("%.17e", zm$level[1:4]),
    c("2.00000000000000000e+00", "3.40909090909090873e+00",
      "4.94833333333333236e+00", "5.77735303030302916e+00")))
stopifnot(identical(sprintf("%.17e", zm$seasonal[5:8]),
    c("1.16160000000000019e+00", "9.42297069720444691e-01",
      "1.17463116300770021e+00", "8.27071813276796131e-01")))
stopifnot(identical(length(zm), 17L))

## Conditional unread buffers still participate exactly as GNU's copies:
## trend is not initialized when dotrend is zero, but the level recurrence
## reads the copied first value; untouched output tails survive copy-back.
zt <- .C(hw, as.double(1:12), 12L, .3, .1, .2, 5L, 1L, 4L, 0L, 1L,
    2, 1, double(4), SSE = 0, level = double(9), trend = rep(9, 9),
    seasonal = double(12))
stopifnot(identical(sprintf("%.17e", zt$level[1:3]),
    c("2.00000000000000000e+00", "9.19999999999999929e+00",
      "1.45399999999999991e+01")))
stopifnot(identical(zt$trend, rep(9, 9)))

## GNU's control arguments are controls rather than native arguments, and
## the default NAOK=FALSE admission scan has its exact error text.
xn <- as.double(1:12); xn[2] <- NA
nak <- tryCatch(.C(hw, xn, 12L, .3, .1, .2, 5L, 1L, 4L, 1L, 1L,
    2, 1, double(4), SSE = 0, level = double(9), trend = double(9),
    seasonal = double(12)), error = function(e) e)
stopifnot(identical(conditionMessage(nak), "NA/NaN/Inf in foreign function call (arg 1)"))
okna <- .C(hw, xn, 12L, .3, .1, .2, 5L, 1L, 4L, 1L, 1L,
    2, 1, double(4), SSE = 0, level = double(9), trend = double(9),
    seasonal = double(12), NAOK = TRUE)
stopifnot(identical(okna$SSE, z$SSE))
count <- tryCatch(.C(hw, as.double(1)), error = function(e) e)
stopifnot(identical(conditionMessage(count),
    "Incorrect number of arguments (1), expecting 17 for 'HoltWinters'"))
typed <- tryCatch(.C(hw, as.double(1:12), as.double(12), .3, .1, .2,
    5L, 1L, 4L, 1L, 1L, 2, 1, double(4), SSE = 0, level = double(9),
    trend = double(9), seasonal = double(12)), error = function(e) e)
stopifnot(identical(conditionMessage(typed), "HoltWinters argument 2 must be an integer vector"))
shape <- tryCatch(.C(hw, as.double(1:12), 12L, .3, .1, .2,
    5L, 1L, 4L, 1L, 1L, 2, 1, double(4), SSE = 0, level = double(1),
    trend = double(9), seasonal = double(12)), error = function(e) e)
stopifnot(identical(conditionMessage(shape), "HoltWinters level needs at least 9 elements, received 1"))
"#;
    session
        .eval_script(script)
        .expect("stats HoltWinters native oracle regression");
}

#[test]
fn stats_multi_burg_native_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
mb <- get("C_multi_burg", asNamespace("stats"))
numeq <- function(x, y, tol = 1e-13) length(x) == length(y) && max(abs(x - y)) < tol
x1 <- c(1,-2,3,.5,-1,4,2,-3,1.5,0,2.5,-.5)
z <- .C(mb, 12L, resid = as.double(x1), 2L, 1L,
    coefs = rep(55.5, 3), pacf = rep(66.5, 3), var = rep(77.5, 3),
    aic = rep(88.5, 3), order = 99L, 0L, 1L)
stopifnot(identical(sprintf("%.17e", z$coefs),
    c("1.00000000000000000e+00", "3.42725664939107832e-01",
      "2.16966556012594874e-01")))
stopifnot(identical(sprintf("%.17e", z$pacf),
    c("6.65000000000000000e+01", "-2.81622911694510702e-01",
      "-2.16966556012594874e-01")))
stopifnot(identical(sprintf("%.17e", z$var),
    c("4.41666666666666696e+00", "4.06637436560511745e+00",
      "3.87495188072040886e+00")))
stopifnot(identical(sprintf("%.17e", z$aic),
    c("1.78246231651694593e+01", "1.88330213981310379e+01",
      "2.02543989381952443e+01")))
stopifnot(identical(z$order, 2L))
stopifnot(identical(sprintf("%.17e", z$resid[3:6]),
    c("2.53151522613437940e+00", "1.09424388279213392e+00",
      "-1.77737499492661488e-01", "3.76575761306718970e+00")))
stopifnot(identical(z$resid[1:2], c(0, 0)))

## Sentinels beyond the native extents survive copy-back, including the
## unread first PACF cuboid face that GNU never initializes.
zs <- .C(mb, 12L, resid = c(as.double(x1), 901.25, 902.5), 2L, 1L,
    coefs = c(rep(55.5, 3), 903), pacf = c(rep(66.5, 3), 904),
    var = c(rep(77.5, 3), 905), aic = c(rep(88.5, 3), 906),
    order = c(99L, 98L), 1L, 1L)
stopifnot(identical(zs$resid[13:14], c(901.25, 902.5)))
stopifnot(identical(zs$coefs[4], 903), identical(zs$pacf[4], 904))
stopifnot(identical(zs$var[4], 905), identical(zs$aic[4], 906))
stopifnot(identical(zs$order, c(0L, 98L)), identical(zs$pacf[1], 66.5))

## The multivariate Burg solve agrees with the pinned GNU neighbor; dense
## Householder arithmetic is compared numerically because the C compilation
## contracts a few floating operations differently by instruction selection.
xm <- c(1,-.5,2,.3,-1,1.5,0,.7,-.2,.9, .2,1,-.3,1.2,.5,-.8,1.7,.1,-.4,.6)
zm <- .C(mb, 10L, resid = as.double(xm), 2L, 2L,
    coefs = double(12), pacf = double(12), var = double(12),
    aic = double(3), order = integer(1), 1L, 1L)
stopifnot(identical(zm$order, 2L))
stopifnot(numeq(zm$coefs[5:12], c(.4194719519278076, -.6005906072977849,
    -.8079965300194567, .3745500568284361, .2528040142083884,
    -.5589894740709417, -.2443391587925382, .4206357756342279), 2e-14))
stopifnot(numeq(zm$aic, c(-4.167904989231057, -9.886374145523503,
    -9.977840225743108), 2e-13))

## Order zero never reads the variance-method value inside burg0.
z0 <- .C(mb, 10L, resid = as.double(xm), 0L, 2L,
    coefs = double(4), pacf = double(4), var = double(4),
    aic = double(1), order = integer(1), 1L, 99L)
stopifnot(identical(z0$order, 0L), identical(z0$coefs, c(1,0,0,1)))
errm <- tryCatch(.C(mb, 10L, resid = as.double(xm), 1L, 2L,
    coefs = double(8), pacf = double(8), var = double(8),
    aic = double(2), order = integer(1), 1L, 99L), error = function(e) e)
stopifnot(identical(conditionMessage(errm), "Invalid vmethod"))
count <- tryCatch(.C(mb, 12L), error = function(e) e)
stopifnot(identical(conditionMessage(count),
    "Incorrect number of arguments (1), expecting 11 for 'multi_burg'"))
shape <- tryCatch(.C(mb, 12L, resid = as.double(x1), 2L, 1L,
    coefs = double(2), pacf = double(3), var = double(3),
    aic = double(3), order = integer(1), 1L, 1L), error = function(e) e)
stopifnot(identical(conditionMessage(shape),
    "multi_burg argument 5 needs at least 3 elements, received 2"))
"#;
    session
        .eval_script(script)
        .expect("stats multi_burg native oracle regression");
}

#[test]
fn stats_stl_native_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
cs <- get("C_stl", asNamespace("stats"))
x37 <- 1:37/3 + ((1:37) %% 6)/8 + ((1:37)^2 %% 11)/20
n <- 37L
runstl <- function(ns, nt, nl, sd, td, ld, sj, tj, lj, ni, no) {
    .Fortran(cs, as.double(x37), n, 6L, as.integer(ns), as.integer(nt), as.integer(nl),
        as.integer(sd), as.integer(td), as.integer(ld),
        nsjump = as.integer(sj), ntjump = as.integer(tj), nljump = as.integer(lj),
        ni = as.integer(ni), no = as.integer(no),
        weights = double(n), seasonal = double(n), trend = double(n))
}
w0 <- double(n); s0 <- double(n); t0 <- double(n)
vis <- withVisible(.Fortran(cs, as.double(x37), n, 6L, 9L, 5L, 5L, 0L, 1L, 1L,
    nsjump = 1L, ntjump = 1L, nljump = 1L, ni = 1L, no = 6L,
    weights = w0, seasonal = s0, trend = t0))
z14 <- vis$value
stopifnot(vis$visible)
stopifnot(identical(w0, double(n)), identical(s0, double(n)), identical(t0, double(n)))
stopifnot(identical(length(z14), 17L))
stopifnot(identical(paste(names(z14), collapse = "|"),
    "|||||||||nsjump|ntjump|nljump|ni|no|weights|seasonal|trend"))
stopifnot(identical(paste(vapply(z14, typeof, ""), collapse = ","),
    "double,integer,integer,integer,integer,integer,integer,integer,integer,integer,integer,integer,integer,integer,double,double,double"))
stopifnot(identical(paste(sprintf("%.17e", z14$weights), collapse = " "),
    "0.00000000000000000e+00 1.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 1.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 9.45216049382715973e-01 1.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 9.02453560245242925e-01 1.00000000000000000e+00 0.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 1.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 1.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 0.00000000000000000e+00 1.00000000000000000e+00 0.00000000000000000e+00 0.00000000000000000e+00 0.00000000000000000e+00"))
stopifnot(identical(paste(sprintf("%.17e", z14$seasonal), collapse = " "),
    "-9.26233071821718906e-02 -1.93347514064529769e-01 -2.06653429758244828e-01 5.26986728896100057e-02 4.13388899975568436e-01 2.65487760838833790e-02 -9.25820360013632632e-02 -1.93422490936690117e-01 -2.06635126925722140e-01 5.26833769391012174e-02 4.13417914129570796e-01 2.65731564485043592e-02 -9.25226019426239471e-02 -1.93571688612452275e-01 -2.06602862328117587e-01 5.26652260220627846e-02 4.13469158760677635e-01 2.66132523139159874e-02 -9.24101781258827720e-02 -1.93799778283914814e-01 -2.06552769629976513e-01 5.25613864115012930e-02 4.13531010183398717e-01 2.66400793500468740e-02 -9.23370532899913249e-02 -1.93832845054514868e-01 -2.06537862792455340e-01 5.24882303044243922e-02 4.13550036869340221e-01 2.66465797477351621e-02 -9.22865958427203509e-02 -1.93847985907478371e-01 -2.06532646901467221e-01 5.24438810969677927e-02 4.13559740284329236e-01 2.66482994276183681e-02 -9.22483862255013415e-02"))
stopifnot(identical(paste(sprintf("%.17e", z14$trend), collapse = " "),
    "9.49703940874933261e-01 1.31001418073119691e+00 1.67032442058745967e+00 2.03063466044372376e+00 2.02827776669109916e+00 2.41459656801289757e+00 2.80091536933469687e+00 3.29127524813020944e+00 3.78163512692571535e+00 3.83023481115346609e+00 3.87824875253709944e+00 4.31455234390652631e+00 4.75085593527595673e+00 5.29122939880203713e+00 5.83160286232810954e+00 5.93020924944808403e+00 6.02819750790598174e+00 6.02819750790598974e+00 7.31046644495058207e+00 7.31046644495058207e+00 7.54561919593620711e+00 7.78077194692182328e+00 7.92813565648326080e+00 8.46440302155329682e+00 9.00067038662331420e+00 9.36049951172117112e+00 9.64567230737504566e+00 9.93084510302890955e+00 1.01770992616405866e+01 1.04233534202522637e+01 1.07919340364132044e+01 1.11605146525741450e+01 1.14957020524052567e+01 1.18308894522363666e+01 1.18308894522363666e+01 1.18308894522363666e+01 1.18308894522363666e+01"))
z15 <- runstl(19, 9, 7, 0, 2, 1, 2, 1, 1, 1, 15)
stopifnot(identical(paste(sprintf("%.17e", z15$weights), collapse = " "),
    "9.96145725849355568e-01 9.97175085397639216e-01 0.00000000000000000e+00 2.83246994916863726e-01 9.96733966270546445e-01 8.40637568851757777e-01 9.93179804753777984e-01 7.04087466280393093e-01 9.45014120729218199e-01 9.91438200223774380e-01 8.18434827176470203e-01 6.74655969753679363e-01 9.98444830749020018e-01 7.08408763573495470e-01 9.42039155536270600e-01 9.99259359552795212e-01 9.89180455674537829e-01 9.45216049382715973e-01 0.00000000000000000e+00 9.39384127376218681e-01 9.97565769962482474e-01 9.96138625939671618e-01 9.88529730474280721e-01 9.51165968014540897e-01 0.00000000000000000e+00 9.43264583958061897e-01 9.98888073333945470e-01 9.95672655393356587e-01 8.92626909809983937e-01 1.61974374450479519e-01 9.95298134653724742e-01 1.59083218717593677e-01 7.91640302880484703e-01 9.82556802705846111e-01 9.47625408211717257e-01 3.38855971786515942e-01 9.55126501182912757e-01"))
stopifnot(identical(paste(sprintf("%.17e", z15$seasonal), collapse = " "),
    "-1.73300847833082361e-01 7.28192271370955158e-02 2.82022974551794127e-02 1.00138694197129077e-01 2.60625594297320795e-01 -2.86542353089221991e-01 -1.73679222242442477e-01 7.14146326302193823e-02 2.68023589166442588e-02 9.96017964862820487e-02 2.61817295076030132e-01 -2.84039909272028379e-01 -1.74047556848848789e-01 7.00190169845495702e-02 2.54104726176545836e-02 9.90723268021157372e-02 2.63015248313389127e-01 -2.81535829456256215e-01 -1.74554410595202630e-01 6.87504027022235176e-02 2.40392629241580544e-02 9.81821825221026595e-02 2.64048560520879994e-01 -2.78212496288193112e-01 -1.75153547524464132e-01 6.73949062317595327e-02 2.25891244055392744e-02 9.72192049866451719e-02 2.65012414258641416e-01 -2.74956575079756738e-01 -1.75599332457883089e-01 6.58841159524116565e-02 2.14685300772323902e-02 9.65281161718842817e-02 2.65864266628483059e-01 -2.72109783756939061e-01 -1.75996920493979137e-01"))
stopifnot(identical(paste(sprintf("%.17e", z15$trend), collapse = " "),
    "6.91162147143841388e-01 1.05939275857576076e+00 1.42577571500558320e+00 1.79193460420195194e+00 2.16881053743740848e+00 2.52430206831832660e+00 2.86317929361865442e+00 3.18916222888536049e+00 3.50198320222580417e+00 3.80173412154899770e+00 4.11549378678358657e+00 4.45982444800583000e+00 4.82224117976243960e+00 5.19191441851533231e+00 5.55218342821780464e+00 5.88865021222868190e+00 6.19580838559317471e+00 6.48959392497813337e+00 6.79202982089874396e+00 7.09979626569734545e+00 7.40849406658448029e+00 7.74559002588473966e+00 8.09517629174776943e+00 8.43907384794786708e+00 8.79172380917657392e+00 9.14961574421586832e+00 9.50717443639234006e+00 9.87414283652867475e+00 1.02154501932165225e+01 1.05254755665695185e+01 1.08251584758634927e+01 1.11319389318188264e+01 1.14525361469189804e+01 1.18185041418670487e+01 1.21845402318065918e+01 1.25553558045076947e+01 1.29291357391710200e+01"))
## The consuming public lattice rides the same registered Fortran kernel,
## including robustness iteration counts and mutated jump scalars.
xp <- ts(x37, frequency = 6)
zp <- stl(xp, s.window = 9, t.window = 5, l.window = 5,
    s.degree = 0, t.degree = 1, l.degree = 1,
    s.jump = 1, t.jump = 1, l.jump = 1, inner = 1, outer = 6)
stopifnot(identical(as.numeric(zp$time.series[, "seasonal"]), z14$seasonal))
stopifnot(identical(as.numeric(zp$time.series[, "trend"]), z14$trend))
stopifnot(identical(zp$weights, z14$weights))
stopifnot(identical(zp$win, c(s = 9L, t = 5L, l = 5L)))
stopifnot(identical(zp$deg, c(s = 0L, t = 1L, l = 1L)))
stopifnot(identical(zp$jump, c(s = 1L, t = 1L, l = 1L)))
stopifnot(identical(zp$inner, 1L), identical(zp$outer, 6L))
stopifnot(identical(conditionMessage(tryCatch(stl(xp, s.window = 7, s.degree = 2), error = function(e) e)),
    "s.degree must be 0 or 1"))
## The registered entry consumes exactly n series elements and copy-backs
## only the first n output elements; caller tails are unread and preserved.
xpre <- c(as.double(rep(1:4, 3)), 901, 902, 903)
rw0 <- c(double(12), 991, 992, 993); se0 <- rw0; tr0 <- rw0
zp <- .Fortran(cs, xpre, 12L, 4L, 7L, 5L, 5L, 1L, 1L, 1L,
    1L, 1L, 1L, 2L, 0L, weights = rw0, seasonal = se0, trend = tr0)
stopifnot(identical(zp$weights[13:15], c(991, 992, 993)))
stopifnot(identical(zp$seasonal[13:15], c(991, 992, 993)))
stopifnot(identical(zp$trend[13:15], c(991, 992, 993)))
stopifnot(identical(sprintf("%.17e", zp$seasonal[1:3]),
    c("-1.50000000000000022e+00", "-4.99999999999999944e-01",
      "5.00000000000000555e-01")))
stopifnot(identical(conditionMessage(tryCatch(.Fortran(cs, as.double(1:4)),
    error = function(e) e)),
    "Incorrect number of arguments (1), expecting 17 for 'stl'"))
badtype <- tryCatch(.Fortran(cs, as.double(1:4), as.double(4), 4L, 7L, 5L, 5L,
    1L, 1L, 1L, 1L, 1L, 1L, 2L, 0L, double(4), double(4), double(4)),
    error = function(e) e)
stopifnot(identical(conditionMessage(badtype), "stl argument 2 must be an integer vector"))
badshape <- tryCatch(.Fortran(cs, as.double(1:4), 4L, 4L, 7L, 5L, 5L,
    1L, 1L, 1L, 1L, 1L, 1L, 2L, 0L, double(3), double(4), double(4)),
    error = function(e) e)
stopifnot(identical(conditionMessage(badshape),
    "stl argument 15 needs at least 4 elements, received 3"))
"#;
    session
        .eval_script(script)
        .expect("stats stl native oracle regression");
}

#[test]
fn stats_pppred_native_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
cp <- get("C_pppred", asNamespace("stats"))
model <- c(
    2,2,2,6,2,
    .125,-.25,1.5,
    .999107042882139,.123456789123456,-.375125125125,.777777777777777,
    .600000000000001,-.4000000000000004,.2500000000000002,.8999999999999999,
    -1.07688629413251,-1.18120551531693,-1.28844043071873,-1.35641138647845,
    -1.36013773136577,-1.28280038068625,
    .0144356792709859,.130170066960689,.252898692279257,.377878748175369,
    .500299502860849,.61542743761507,
    -1,-.2,0,.7,2,3.5,
    -2,-.5,0,1,1.5,4,
    902.5)
x <- c(-.75,-.2,.1,1.25, .5,-.3,.8,1.1, 901.25)
y0 <- structure(rep(3.5, 9), dim = c(3L, 3L), foo = "kept")
sc0 <- structure(rep(7.75, 13), foo = "scratch")
z <- .Fortran(cp, np = as.integer(c(4L, 991L)), x = x, smod = model,
    y = y0, sc = sc0, NAOK = TRUE, DUP = TRUE, PACKAGE = "stats")
stopifnot(identical(paste(names(z), collapse = "|"), "np|x|smod|y|sc"))
stopifnot(identical(sprintf("%a", z$y),
    c("-0x1.825c68c9ba528p-1", "-0x1.b4fd2a63bafc2p-1",
      "-0x1.dc04009678443p-1", "-0x1.f81aa540baf83p-1",
      "0x1.c009406f1f4b4p-1", "0x1.7d55b69bb8d9fp-1",
      "0x1.f30cbc94dcee7p-1", "0x1.f17f49d742584p-1",
      "0x1.cp+1")))
stopifnot(identical(sprintf("%a", z$sc),
    c("0x1.199999999999ap+0", "0x1.0cccccccccccdp+1", "0x1.8p+1",
      "0x1.0666666666666p+2", "0x1.4666666666666p+2", "0x1.8666666666666p+2",
      "0x1.d907412ea5a0cp-7", "0x1.0a969aa41d43cp-3",
      "0x1.02f7dff2298cep-2", "0x1.82f2a58511075p-2",
      "0x1.002741a5fc1c8p-1", "0x1.3b194e1b3c511p-1", "0x1.fp+2")))
stopifnot(identical(sprintf("%a", z$smod[length(z$smod)]), "0x1.c34p+9"))
stopifnot(identical(dim(z$y), c(3L, 3L)), identical(attr(z$y, "foo"), "kept"))
stopifnot(identical(attr(z$sc, "foo"), "scratch"))
stopifnot(identical(y0, structure(rep(3.5, 9), dim = c(3L, 3L), foo = "kept")))

## GNU's CACM347 permutation temporaries truncate most fractional parts but
## leave the exact tied-projection lattice and both output tails intact.
mt <- c(1,1,1,6,1,0,1,1,1,20,0,10,21,1,11,2,0,1,2,0,1,902.5)
xt <- c(-1,0,.5,1,1.5,2,3,901.25)
zt <- .Fortran(cp, as.integer(c(7L, 991L)), xt, mt, rep(3.5, 8), rep(7.75, 13))
stopifnot(identical(sprintf("%a", zt[[4]]),
    c("0x0p+0", "0x0p+0", "0x1.6p+2", "0x1.4p+3", "0x1p+4",
      "0x1.4p+4", "0x1.4p+4", "0x1.cp+1")))
stopifnot(identical(sprintf("%a", zt[[3]][10:21]),
    c("0x0p+0", "0x1p+0", "0x1.4p+3", "0x1.6p+3", "0x1.5p+4", "0x1.4p+4",
      "0x0p+0", "0x0p+0", "0x1p+0", "0x1p+0", "0x1p+1", "0x1p+1")))
stopifnot(identical(sprintf("%a", zt[[5]]),
    c("0x1p+1", "0x1.4p+2", "0x1.8p+1", "0x1.8p+2", "0x1.0666666666666p+2",
      "0x1p+0", "0x1.4p+4", "0x0p+0", "0x1.4p+3", "0x1.5p+4",
      "0x1p+0", "0x1.6p+3", "0x1.fp+2")))

## A zero-term packed model reads neither x nor the sorting workspace, exactly
## as GNU's shortened-constant-model neighbor does.
zz <- .Fortran(cp, 5L, double(), c(1,1,1,24,0,3,1,902.5), rep(3.5, 6), double())
stopifnot(identical(zz[[4]], c(3,3,3,3,3,3.5)))
stopifnot(identical(length(zz[[2]]), 0L), identical(length(zz[[5]]), 0L))

mnna <- mt; mnna[10] <- NA
naerr <- tryCatch(.Fortran(cp, 7L, xt, mnna, rep(3.5, 8), rep(7.75, 13)),
    error = function(e) e)
stopifnot(identical(conditionMessage(naerr), "NA/NaN/Inf in foreign function call (arg 3)"))
count <- tryCatch(.Fortran(cp, 4L), error = function(e) e)
stopifnot(identical(conditionMessage(count),
    "Incorrect number of arguments (1), expecting 5 for 'pppred'"))
badtype <- tryCatch(.Fortran(cp, as.double(4), xt, mt, rep(3.5, 8), rep(7.75, 13)),
    error = function(e) e)
stopifnot(identical(conditionMessage(badtype), "pppred argument 1 must be an integer vector"))
badshape <- tryCatch(.Fortran(cp, 7L, xt, mt, double(), rep(7.75, 13)),
    error = function(e) e)
stopifnot(identical(conditionMessage(badshape),
    "pppred argument 4 needs at least 7 elements, received 0"))
"#;
    session
        .eval_script(script)
        .expect("stats pppred native oracle regression");
}

#[test]
fn stats_supsmu_native_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
cs <- get("C_supsmu", asNamespace("stats"))
x <- (0:23)/23
y <- sin(x*6)+x*.25+rep(c(.03,-.02),12)
n <- length(x)
smo0 <- structure(rep(3.5, n+2L), foo = "kept")
sc0 <- rep(7.75, 7L*n+2L)
z <- .Fortran(cs, as.integer(c(n,991L)), c(x,901.25,902.5), c(y,903.25,904.5),
    c(rep(1,n),905.25,906.5), as.integer(c(1L,992L)), c(.3,993.25), double(),
    smo = smo0, sc = sc0, edf = c(6.25,995.25))
stopifnot(identical(paste(names(z), collapse="|"), "|||||||smo|sc|edf"))
stopifnot(max(abs(z$smo[1:4] - c(0x1.d839c6be5bccp-3, 0x1.6c80a957cd02ep-2,
    0x1.ece46f506c1fdp-2, 0x1.36a41aa4859e6p-1))) < 2e-14)
stopifnot(max(abs(z$sc[1:4] - c(0x1.4a187c0c2aaep-2, 0x1.290b43bd6a956p-3,
    0x1.56ac8031cafp-4, 0x1.04ad3877cd686p-3))) < 2e-14)
stopifnot(identical(z$smo[(n+1):(n+2)], c(3.5,3.5)))
stopifnot(identical(z$sc[(7*n+1):(7*n+2)], c(7.75,7.75)))
stopifnot(identical(z$edf, c(6.25,995.25)))
stopifnot(identical(attr(z$smo, "foo"), "kept"))
stopifnot(identical(smo0, structure(rep(3.5, n+2L), foo = "kept")))

## Automatic selection writes edf and all seven column-major scratch columns;
## the two caller tail slots remain untouched.
za <- .Fortran(cs, n, x, y, rep(1,n), 1L, 0, 0, rep(3.5,n+2L),
    rep(7.75,7L*n+2L), c(6.25,995.25))
stopifnot(identical(za[[10]], c(0,995.25)))
stopifnot(identical(za[[8]][(n+1):(n+2)], c(3.5,3.5)))
stopifnot(identical(za[[9]][(7*n+1):(7*n+2)], c(7.75,7.75)))
stopifnot(max(abs(za[[8]][1:4] - c(0x1.e1659cf5927acp-5, 0x1.0f55c55be3df1p-2,
    0x1.e27ed719156edp-2, 0x1.4ee86722e1953p-1))) < 7e-14)

## The constant boundary is a weighted mean and genuinely leaves sc/edf
## unread, including GNU's zero-length unused scalar/workspace neighbor.
zc <- .Fortran(cs, 3L, rep(2,3), c(1,3,7), c(1,2,3), integer(), double(), double(),
    rep(3.5,5), double(), double())
stopifnot(identical(zc[[8]], c(14/3,14/3,14/3,3.5,3.5)))
stopifnot(identical(length(zc[[9]]), 0L), identical(length(zc[[10]]), 0L))
zw <- .Fortran(cs, 1L, 2, 3, 0, integer(), double(), double(), rep(3.5,3), double(), double())
stopifnot(identical(zw[[8]], c(0,3.5,3.5)))

xn <- x; xn[2] <- NA
naerr <- tryCatch(.Fortran(cs,n,xn,y,rep(1,n),1L,0,0,rep(0,n),rep(0,7*n),0),
    error=function(e) e)
stopifnot(identical(conditionMessage(naerr), "NA/NaN/Inf in foreign function call (arg 2)"))
count <- tryCatch(.Fortran(cs, 1L), error=function(e) e)
stopifnot(identical(conditionMessage(count),
    "Incorrect number of arguments (1), expecting 10 for 'supsmu'"))
badtype <- tryCatch(.Fortran(cs, as.double(n),x,y,rep(1,n),1L,0,0,rep(0,n),rep(0,7*n),0),
    error=function(e) e)
stopifnot(identical(conditionMessage(badtype), "supsmu argument 1 must be an integer vector"))
short <- tryCatch(.Fortran(cs,n,x,y,rep(1,n),1L,0,0,rep(0,n-1L),rep(0,7*n),0),
    error=function(e) e)
stopifnot(identical(conditionMessage(short),
    "supsmu argument 8 needs at least 24 elements, received 23"))
"#;
    session
        .eval_script(script)
        .expect("stats supsmu native oracle regression");
}
