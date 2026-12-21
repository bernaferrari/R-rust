use super::*;

/// GNU match.c's three-pass argument matching exactly — exact tags
/// first, partial prefixes over pre-dots formals only, positional
/// filling last, every malformed invocation erroring before any
/// promise is forced.
#[test]
fn closure_argument_matching_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
f <- function(alpha, alpine, ...) list(alpha, alpine, ...)
r <- f(al = 1, alpha = 2)
stopifnot(identical(r[[1]], 2), identical(r[[2]], 1))
# ambiguous partial errors before the value expression is forced
err <- tryCatch(f(al = stop('not forced')), error = function(e) conditionMessage(e))
stopifnot(err == 'argument 1 matches multiple formal arguments')
# duplicate exact tags error even with dots present
err <- tryCatch(f(alpha = 1, alpha = 2), error = function(e) conditionMessage(e))
stopifnot(err == 'formal argument \"alpha\" matched by multiple actual arguments')
err <- tryCatch(f(alp = 1, al = 2, alpine = 3), error = function(e) conditionMessage(e))
stopifnot(err == 'formal argument \"alpha\" matched by multiple actual arguments')
# formals after dots are exact-only — partial tags land in the dots
g <- function(..., version = 9) list(version, list(...))
r2 <- g(ver = 3)
stopifnot(identical(r2[[1]], 9), identical(names(r2[[2]]), 'ver'))
r3 <- g(version = 4)
stopifnot(identical(r3[[1]], 4), length(r3[[2]]) == 0)
# a tag exactly matching one formal is not partial for its longer sibling
h <- function(alpha, alpine) list(alpha, alpine)
r4 <- h(alpine = 1, alpha = 2)
stopifnot(identical(r4[[1]], 2), identical(r4[[2]], 1))
# exact matching wins over partial ordering regardless of position
r5 <- h(al = 1, alpha = 2)
stopifnot(identical(r5[[1]], 2), identical(r5[[2]], 1))
# positional filling still follows the unmatched formals in order
p <- function(x, y) list(x, y)
r6 <- p(1, 2)
stopifnot(identical(r6[[1]], 1), identical(r6[[2]], 2))
r7 <- p(y = 2, 1)
stopifnot(identical(r7[[1]], 1), identical(r7[[2]], 2))
# unused tagged arguments still error without dots
err <- tryCatch(p(bogus = 1), error = function(e) conditionMessage(e))
stopifnot(startsWith(err, 'unused argument'))
"#;
    session
        .eval_script(script)
        .expect("closure argument matching regression");
}

/// GNU's model-selection behavior exactly — step genuinely selects
/// changed models in both directions over supplied data frames,
/// the AIC path and final formula matching the oracle rather than
/// returning the input untouched.

#[test]
fn baked_namespace_lazy_force_shape_and_serialization_identity() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
ns <- asNamespace('stats')
stopifnot(identical(environmentName(ns), 'stats'))
stopifnot(identical(environmentName(parent.env(ns)), 'imports:stats'))
stopifnot(identical(environmentName(parent.env(parent.env(ns))), 'base'))
md <- get('.__NAMESPACE__.', ns, inherits=FALSE)
stopifnot(is.environment(md), all(c('spec','imports','exports','lazydata','S3methods') %in% ls(md, all.names=TRUE)))
stopifnot(exists('.__S3MethodsTable__.', ns, inherits=FALSE))
acf.fn <- stats::acf
stopifnot(is.function(acf.fn), identical(environment(acf.fn), ns))
roundtrip <- .rbg_unserialize(.rbg_serialize(acf.fn, NULL, FALSE, TRUE, NULL, NULL), NULL)
stopifnot(is.function(roundtrip), identical(environment(roundtrip), ns))
stopifnot(identical(names(formals(roundtrip)), names(formals(acf.fn))))
fit <- acf(1:10, plot=FALSE)
stopifnot(inherits(fit, 'acf'), abs(fit$acf[2] - 0.7) < 1e-8)
tab <- get('.__S3MethodsTable__.', ns, inherits=FALSE)
stopifnot(exists('add1.default', tab, inherits=FALSE), exists('AIC.default', tab, inherits=FALSE))
method <- get('add1.default', tab, inherits=FALSE)
stopifnot(is.function(method), identical(environment(method), ns))
stopifnot(!identical(as.environment(2), ns))
"#;
    session
        .eval_script(script)
        .expect("baked namespace lazy/serialization regression");
}

#[test]
fn model_selection_changed_model_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
y <- c(1, 2, 1, 4, 6, 5, 8, 7, 9)
x <- 1:9
z <- c(1, 0, 0, 1, 1, 0, 1, 0, 1)
df <- data.frame(y = y, x = x, z = z)
fwd <- step(lm(y ~ 1, data = df), scope = ~ x + z, direction = 'forward', trace = 0)
stopifnot(identical(deparse(formula(fwd)), 'y ~ x + z'))
stopifnot(abs(AIC(fwd) - 24.21724) < 1e-4)
bwd <- step(lm(y ~ x + z, data = df), direction = 'backward', trace = 0)
stopifnot(identical(deparse(formula(bwd)), 'y ~ x + z'))
both <- step(lm(y ~ 1, data = df), scope = list(lower = ~ 1, upper = ~ x + z), direction = 'both', trace = 0)
stopifnot(identical(deparse(formula(both)), 'y ~ x + z'))
a1 <- add1(lm(y ~ 1, data = df), scope = ~ x + z, test = 'F')
stopifnot(identical(rownames(a1), c('<none>', 'x', 'z')))
d1 <- drop1(lm(y ~ x + z, data = df), test = 'F')
stopifnot(identical(rownames(d1), c('<none>', 'x', 'z')))
noise <- c(0, 1, 0, 1, 0, 1, 0, 1, 0)
df2 <- data.frame(y = y, x = x, z = z, noise = noise)
bwd2 <- step(lm(y ~ x + z + noise, data = df2), direction = 'backward', trace = 0)
stopifnot(!grepl('noise', deparse(formula(bwd2))))
## the changed-model oracle exactly — starting above the noise floor,
## backward selection genuinely drops the noise column.
stopifnot(identical(deparse(formula(bwd2)), 'y ~ x + z'))
uneval <- update(lm(y ~ x), formula. = . ~ . + z, evaluate = FALSE)
stopifnot(is.call(uneval))
"#;
    session
        .eval_script(script)
        .expect("model selection regression");
}

/// GNU's regression cases for the selection-batch repairs exactly —
/// logical matrix masks read as linear element masks rather than
/// coordinate matrices, factor extraction with drop re-factors through
/// the method path, .Internal-wrapped primitives attribute warnings
/// to the enclosing wrapper call, dispatched methods resolve caller
/// locals through the transparent parent frame, and latin1 identity
/// compares translated text rather than bytes.
#[test]
fn selection_batch_repairs_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
## logical matrix masking exactly — comparisons stamp dim, the mask
## reading linearly over elements rather than as coordinate rows.
m <- matrix(1:6, 2, 3)
mask <- m > 3
stopifnot(identical(dim(mask), c(2L, 3L)))
stopifnot(identical(m[mask], 4:6))
m2 <- m
m2[mask] <- 0L
stopifnot(identical(as.vector(m2), c(1L, 2L, 3L, 0L, 0L, 0L)))
## genuine numeric coordinate matrices still read as coordinates.
coords <- matrix(c(1, 2, 1, 2), 2, 2)
stopifnot(identical(m[coords], c(1L, 4L)))
## factor extraction with drop re-factors exactly as [.factor arranges.
f <- factor(c('a', 'b', 'a'), levels = c('a', 'b', 'c'))
fd <- f[1:2, drop = TRUE]
stopifnot(identical(levels(fd), c('a', 'b')))
fn <- f[1:2]
stopifnot(identical(levels(fn), c('a', 'b', 'c')))
fall <- f[, drop = TRUE]
stopifnot(identical(levels(fall), c('a', 'b')))
## ordinary vectors ignore the drop control entirely, missing subscript
## spanning the whole extent.
v <- c(10, 20, 30)
stopifnot(identical(v[, drop = TRUE], v))
stopifnot(identical(v[1, drop = TRUE], 10))
## .Internal wrapper attribution exactly — the warning observes the
## user's own wrapper call, never the .Internal framing; direct and
## aliased primitives keep their invocation verbatim.
seen <- NULL
withCallingHandlers(pbeta(2.5e-312, 1e-15, 1),
    warning = function(w) { seen <<- conditionCall(w); invokeRestart("muffleWarning") })
stopifnot(!is.null(seen), identical(deparse(seen[[1]]), 'pbeta'))
seen2 <- NULL
f <- dpois
withCallingHandlers(f(1.5, 1),
    warning = function(w) { seen2 <<- conditionCall(w); invokeRestart("muffleWarning") })
stopifnot(!is.null(seen2), identical(deparse(seen2[[1]]), 'f'))
## dispatched methods resolve caller locals exactly as GNU's transparent
## parent frame arranges — function-scoped shadowing included.
y <- c(100, 200)
x <- 1:2
fitsub <- function() {
    y <- c(1, 2, 2, 4, 5)
    x <- 1:5
    u <- update(lm(y ~ x))
    coef(u)
}
cc <- fitsub()
stopifnot(abs(cc[1] - (-0.2)) < 1e-9, abs(cc[2] - 1) < 1e-9)
## sys.parent inside dispatch counts exactly as the transparent lattice.
sp <- NULL
g <- function(x) UseMethod('g')
g.default <- function(x) sys.parent()
sp <- g(1)
stopifnot(is.numeric(sp))
## latin1 translation identity exactly — the same text through different
## bytes compares equal, invalid sequences comparing exact only.
a <- 'é'
la <- rawToChar(as.raw(c(0xe9)))
Encoding(la) <- 'latin1'
stopifnot(identical(la, a))
iv1 <- rawToChar(as.raw(c(0xff, 0xfe)))
iv2 <- rawToChar(as.raw(c(0xff, 0xfd)))
stopifnot(!identical(iv1, iv2))
"#;
    session
        .eval_script(script)
        .expect("selection batch repairs regression");
}

#[test]
fn cdqrls_lm_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let residuals = if SEPARATE_BLAS {
        "c(0, 0, 0)"
    } else {
        "c(5.1438645666656156e-16, -7.9136377948701767e-17, -1.1870456692305265e-16)"
    };
    let script = format!(
        r#"
x <- matrix(c(0,0,0,1,2,3),3,2)
colnames(x) <- c("a", "b")
z <- .Call(stats:::C_Cdqrls, x, c(1,2,3), 1e-7, FALSE)
stopifnot(z$rank == 1L, identical(z$pivot, c(2L, 1L)), z$pivoted)
stopifnot(abs(z$coefficients[1] - 1.0000000000000002) < 1e-15)
stopifnot(z$coefficients[2] == 0)
stopifnot(max(abs(z$residuals - {residuals})) < 1e-18)
fit <- lm.fit(x, c(1,2,3))
stopifnot(is.na(fit$coefficients[1]), abs(fit$coefficients[2] - 1.0000000000000002) < 1e-15)
stopifnot(identical(colnames(fit$qr$qr), c("b", "a")))
xm <- matrix(c(1,1,1,1,2,3,2,4,6,1,0,1),4,3)
colnames(xm) <- c("a", "b", "c")
mf <- lm.fit(xm, matrix(c(1,2,3,4,2,4,6,8),4,2))
stopifnot(max(abs(as.vector(mf$coefficients) - c(1.40776699029126284, .60194174757281538, -.28155339805825252, 2.81553398058252569, 1.20388349514563076, -.56310679611650505))) < 1e-14)
wf <- lm.wfit(xm, c(1,2,3,4), c(1,1,0,2))
stopifnot(max(abs(wf$coefficients - c(-4.19999999999999929, 2, .20000000000000012))) < 1e-14)
q0 <- .Call(stats:::C_getQ0, c(.5), c(.2))
stopifnot(identical(dim(q0), c(2L, 2L)))
stopifnot(max(abs(as.vector(q0) - c(1.653333333333333321, .200000000000000011, .200000000000000011, .040000000000000036))) < 1e-15)
"#
    );
    session
        .eval_script(&script)
        .expect("Cdqrls lm oracle regression");
}

#[test]
fn state_space_native_registration_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
y <- c(1.2, 2.1, 1.7, 2.8, 3.2, 2.6)
numeq <- function(x, y) length(x) == length(y) && all(is.na(x) == is.na(y)) && max(abs(x[!is.na(x)] - y[!is.na(y)])) < 1e-12
mod0 <- stats:::makeARIMA(phi=c(.4), theta=c(.2), Delta=c(1), kappa=1e6)
r0 <- .Call(stats:::C_ARIMA_Like, y, mod0, 0L, FALSE)
stopifnot(numeq(r0, c(3.99057263402991014, .36909700376440058, 5)))
stopifnot(is.null(attributes(r0)))
stopifnot(numeq(mod0$a, c(-.59999999999999987, -.13892479500958810, 3.20000000000000018)))
stopifnot(numeq(as.numeric(mod0$P), c(2.2204460492503131e-16, 2.7755575615628914e-17, -9.2725821021801355e-17, 2.7755575615628914e-17, 3.0340712588172725e-08, -2.9435313662032466e-17, -9.6136426153444138e-17, -2.9435313662032466e-17, 9.2725821021801392e-17)))
stopifnot(numeq(as.numeric(mod0$Pn), c(1.0000007585183899, .20000000000000001, 5.4450858924494586e-17, .20000000000000001, .040000000000000008, 0, 5.1040253792851803e-17, 0, 9.2725821021801417e-17)))
mod1 <- stats:::makeARIMA(phi=c(.4), theta=c(.2), Delta=c(1), kappa=1e6)
r1 <- .Call(stats:::C_ARIMA_Like, y, mod1, 0L, TRUE)
stopifnot(is.list(r1), length(r1) == 3L, is.null(names(r1)), is.null(attributes(r1)), is.null(r1[[3L]]))
stopifnot(numeq(r1[[1L]], c(3.99057263402991014, .36909700376440058, 5)))
stopifnot(numeq(r1[[2L]], c(.0011999991428580613, .7529934062104260972, -.8807312989507344314, 1.4347585827191569052, -.3268805896614273565, -.6946242384904200984)))

km0 <- list(Z=as.numeric(c(1,0)), a=as.numeric(c(0,0)), P=matrix(as.numeric(c(1,0,0,1)),2), T=matrix(as.numeric(c(1,1,0,1)),2), V=matrix(as.numeric(c(.2,0,0,.1)),2), h=as.numeric(.3), Pn=matrix(as.numeric(c(1,0,0,1)),2))
ky <- as.numeric(c(1,1.4,.8,NA,1.8))
k <- .Call(stats:::C_KalmanLike, ky, km0, 0L, TRUE, TRUE)
stopifnot(identical(names(k), c("values", "resid", "states")))
stopifnot(identical(names(attributes(k)), c("names", "mod")))
stopifnot(numeq(k$values, c(.57913901345291485, -.14607319391196577)))
stopifnot(numeq(k$resid, c(.87705801930702920, .73787088389198985, -.41455076517549411, NA_real_, .91160271301579388)))
stopifnot(identical(dim(k$states), c(5L, 2L)))
stopifnot(numeq(as.numeric(k$states), c(.76923076923076916, 1.14105263157894732, .95116640746500769, .95116640746500769, 1.50629596412556044, 0, .96842105263157885, 1.97262830482115059, 2.92379471228615806, 4.51565919282511175)))
stopifnot(numeq(attr(k, "mod")$a, c(1.5062959641255604, 4.5156591928251117)))
stopifnot(numeq(as.numeric(attr(k, "mod")$P), c(.19619730941704033, .22643946188340813, .22643946188340813, 2.67088789237668189)))
stopifnot(numeq(as.numeric(attr(k, "mod")$Pn), c(.56702954898911351, .65443234836702957, .65443234836702957, 3.16485225505443246)))
stopifnot(identical(km0$a, c(0, 0)), identical(as.numeric(km0$P), c(1,0,0,1)), identical(as.numeric(km0$Pn), c(1,0,0,1)))
f <- .Call(stats:::C_KalmanFore, 3L, km0, TRUE)
stopifnot(identical(names(f), c("pred", "var")), identical(names(attributes(f)), c("names", "mod")))
stopifnot(numeq(f$pred, c(0,0,0)), numeq(f$var, c(1.5,1.7,1.8999999999999999)))
stopifnot(numeq(as.numeric(attr(f, "mod")$P), c(1.5999999999999999, 3.6000000000000001, 3.6000000000000001, 11.3000000000000007)))
sm <- .Call(stats:::C_KalmanSmooth, ky, km0, 0L)
stopifnot(identical(names(sm), c("smooth", "var")), identical(dim(sm$smooth), c(5L, 2L)), is.null(dim(sm$var)))
stopifnot(numeq(as.numeric(sm$smooth), c(.9617937219730941, 1.1286816143497758, 1.1146905829596412, 1.3104932735426009, 1.5062959641255604, 0, .9617937219730941, 2.0904753363228696, 3.2051659192825106, 4.5156591928251117)))
stopifnot(numeq(sm$var, c(.142600896860986537, .123551569506726480, .134852017937219709, .211659192825112141, .196197309417040389, 0, .066188340807174895, .097183856502242136, .165739910313901340, .226439461883408133, 0, .066188340807174909, .097183856502242150, .165739910313901367, .226439461883408105, 1, 1.242600896860986737, 1.598529147982063137, 2.027748878923766984, 2.670887892376681894)))

kl <- stats:::KalmanLike(ky, km0)
kr <- stats:::KalmanRun(ky, km0)
kf <- stats:::KalmanForecast(3L, km0)
ks <- stats:::KalmanSmooth(ky, km0)
stopifnot(identical(names(kl), c("Lik", "s2")), identical(names(kr), c("values", "resid", "states")))
stopifnot(identical(names(kf), c("pred", "var")), identical(dim(ks$var), c(5L, 2L, 2L)))
fit <- stats::arima(y, order=c(1,0,1), method="ML")
stopifnot(max(abs(fit$coef - c(.389083750156703212, .021363653894105685, 2.197810011292294696))) < 2e-5)
pr <- predict(fit, 2)
stopifnot(max(abs(as.numeric(pr$pred) - c(2.3542147828390227, 2.2586645663480982))) < 2e-5)
"#;
    session
        .eval_script(script)
        .expect("state-space native registration oracle regression");
}

#[test]
fn arima_transform_css_native_registration_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
numeq <- function(x, y) length(x) == length(y) && max(abs(x - y)) < 1e-12
arma <- as.integer(c(2,1,1,1,4,1,1))
x <- c(.3,-.2,.4,.15,.25,.1)
stopifnot(numeq(.Call(stats:::C_ARIMA_undoPars,x,arma), c(.34881053261977701,-.19737532022490401,.4,.14888503362331798,.25,.1)))
tr <- .Call(stats:::C_ARIMA_transPars,x,arma,TRUE)
stopifnot(is.list(tr), length(tr) == 2L, is.null(attributes(tr)))
stopifnot(numeq(tr[[1L]], c(.348810532619777014,-.197375320224904005,0,.148885033623317981,-.051932667877262952,.029386231188097987)))
stopifnot(numeq(tr[[2L]], c(.4,0,0,.25,.1)))
g <- .Call(stats:::C_ARIMA_Gradtrans,x,arma)
stopifnot(identical(dim(g), c(6L,6L)), numeq(diag(g), c(1.09544293122709746,.96123238610534845,1,.97768735785205840,1,1)))
y <- c(1.2,2.1,1.7,2.8,3.2,2.6,3.4,2.9)
css <- .Call(stats:::C_ARIMA_CSS,y,arma,tr[[1L]],tr[[2L]],6L,TRUE)
stopifnot(is.list(css), length(css) == 2L, is.null(attributes(css)))
stopifnot(numeq(css[[1L]], 6.3955475939998605), numeq(css[[2L]][7:8], c(1.6363454798628885,-3.1801680236320871)))
stopifnot(identical(.Call(stats:::C_ARIMA_CSS,y,arma,tr[[1L]],tr[[2L]],6L,FALSE), css[[1L]]))
stopifnot(identical(.Call(stats:::C_TSconv,c(1,-1),c(1,0,0,-1)), c(1,-1,0,-1,1)))
"#;
    session
        .eval_script(script)
        .expect("ARIMA transform/CSS native registration oracle regression");
}

#[test]
fn getq0bis_rossignol_native_registration_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
numeq <- function(x, y) length(x) == length(y) && max(abs(x - y)) < 1e-12
z <- .Call(stats:::C_getQ0bis, c(.5,-.2), c(.3,.1), .Machine$double.eps)
stopifnot(identical(dim(z), c(3L,3L)))
stopifnot(numeq(as.numeric(z), c(1.735294117647058876,.172058823529411736,.100000000000000006,.172058823529411736,.129411764705882337,.029999999999999999,.100000000000000006,.029999999999999999,.010000000000000002)))
m <- stats:::makeARIMA(c(.5,-.2), c(.3,.1), c(1), SSinit="Rossignol2011")
stopifnot(identical(dim(m$Pn), c(4L,4L)))
stopifnot(numeq(as.numeric(m$Pn)[1:9], c(1.7352941176470589,.17205882352941174,.1,0,.17205882352941174,.12941176470588234,.03,0,.1)))
f <- arima(c(1.2,2.1,1.7,2.8,3.2,2.6,3.4,2.9,3.8,3.1), c(1,0,1), method="ML", SSinit="Rossignol2011")
stopifnot(length(coef(f)) == 3L, is.finite(f$loglik), identical(dim(f$model$Pn), c(2L,2L)))
stopifnot(max(abs(coef(f) - c(.79833864714102210,-.30734519545435335,2.54626792250226108))) < 1e-4)
"#;
    session
        .eval_script(script)
        .expect("getQ0bis/Rossignol native registration oracle regression");
}

#[test]
fn stats_optimizer_arima_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    // Exact platform-specific GNU results from scripts/numerical_oracle.R.
    // Linux x86-64 rounds AS 241 products separately and accumulates
    // the corrected sample mean in extended precision.
    let expected = if r_core::support::extended::USE_EXTENDED {
        r#"
sad.par <- c("-1.1080277926925184", " 1.2581308947870837")
sad.value <- "4.5362294344596465"
quantiles <- c("-0.84162123357291418", " 0.00000000000000000", " 0.84162123357291441",
               " 7.03448691004783555", "-6.36134090240405570", "-4.26489079392282555")
draws <- c("-0.560475646552212603", "-0.230177489483279957", " 1.558708314149124030",
           " 0.070508391424576003", " 0.129287735160946243", " 1.715064986883281017",
           " 0.460916205989202299", "-1.265061234606533969", "-0.686852851893526073",
           "-0.445661970099958060")
corrected.mean <- 0x1.570a3d70a3d71p+1
"#
    } else {
        r#"
sad.par <- c("-1.1080277926925179", " 1.2581308947870831")
sad.value <- "4.536229434459643"
quantiles <- c("-0.84162123357291418", " 0.00000000000000000", " 0.84162123357291441",
               " 7.03448691004783555", "-6.36134090240405659", "-4.26489079392282466")
draws <- c("-0.560475646552212603", "-0.230177489483279984", " 1.558708314149124030",
           " 0.070508391424575989", " 0.129287735160946243", " 1.715064986883281239",
           " 0.460916205989202410", "-1.265061234606533747", "-0.686852851893525962",
           "-0.445661970099958116")
corrected.mean <- 0x1.570a3d70a3d7p+1
"#
    };
    session
        .eval_script(expected)
        .expect("GNU numerical references");
    let script = r#"
## factanal independent covariance oracle (GNU R 4.x, tol 1e-5).
S <- matrix(c(1,.56,.42,.35,.56,1,.48,.4,.42,.48,1,.3,.35,.4,.3,1), 4)
fa <- factanal(covmat = S, n.obs = 100, factors = 1, rotation = "none")
uexp <- c(.51, .36, .640003, .75)
lexp <- c(.7, .8, .599999, .5)
stopifnot(max(abs(fa$uniquenesses - uexp)) < 1e-5)
stopifnot(max(abs(abs(as.vector(fa$loadings)) - lexp)) < 1e-5)
## 864 fixture oracle exactly.
x <- matrix(c(1, 2, 3, 2, 3, 4, 3, 4, 6, 5, 6, 8), 4, 3)
f8 <- factanal(x, factors = 1)
u8 <- c(1, .770584176725289, .770584176725288)
l8 <- c(0, .478973672108015, .478973672108016)
stopifnot(max(abs(f8$uniquenesses - u8)) < 1e-5)
stopifnot(max(abs(as.vector(f8$loadings) - l8)) < 1e-5)
## factanal scores genuinely differ between regression and Bartlett.
fs <- factanal(x, factors = 1, scores = "regression")
fb <- factanal(x, factors = 1, scores = "Bartlett")
stopifnot(is.matrix(fs$scores), is.matrix(fb$scores))
stopifnot(nrow(fs$scores) == 4, nrow(fb$scores) == 4)
stopifnot(max(abs(fs$scores - fb$scores)) > 1e-3)
## cov.wt preserves weights, cor, center, method, and dimnames; factanal inherits them.
cw <- cov.wt(mtcars[, 1:4], wt = seq_len(nrow(mtcars)), cor = TRUE, method = "ML")
stopifnot(identical(colnames(cw$cov), c("mpg", "cyl", "disp", "hp")))
stopifnot(identical(colnames(cw$cor), c("mpg", "cyl", "disp", "hp")))
stopifnot(identical(names(cw$center), c("mpg", "cyl", "disp", "hp")))
stopifnot(!is.null(cw$wt), abs(sum(cw$wt) - 1) < 1e-12)
fd <- factanal(mtcars[, 1:4], factors = 1)
stopifnot(identical(rownames(fd$loadings), c("mpg", "cyl", "disp", "hp")))
stopifnot(identical(names(fd$uniquenesses), c("mpg", "cyl", "disp", "hp")))
## tools::parse_Rd keeps verbatim blocks unexpanded (no \LaTeX recursion).
rd <- tools::parse_Rd(textConnection(r"(
\newcommand{\foo}{bar}
\out{\foo}
\verb{\foo}
\preformatted{\foo}
\newcommand{\mylongmacro}{
  \LaTeX
}
\mylongmacro
)"), fragment = TRUE)
tools::Rd2txt(rd, out <- textConnection(NULL, "w"), fragment = TRUE)
stopifnot(identical(textConnectionValue(out), c("", "\\foo \\foo", "", "\\foo", "", "LaTeX")))
close(out)
## Missing-formal forwarding into `[` matches GNU evalListKeepMissing.
mf1 <- function(x, i) x[i]
mf2 <- function(x, i) { g <- function(j) x[j]; g(i) }
mfm <- function(x, i, j) x[i, j]
stopifnot(identical(mf1(1:3, ), 1:3))
stopifnot(identical(mf2(1:3, ), 1:3))
mm <- matrix(1:4, 2)
stopifnot(identical(mfm(mm, , 2), c(3L, 4L)))
stopifnot(identical(mfm(mm, 1, ), c(1L, 3L)))
stopifnot(identical(mfm(mm, , ), mm))
dfm <- data.frame(a = 1:2, b = 3:4)
stopifnot(identical(mfm(dfm, , 2), c(3L, 4L)))
stopifnot(identical(mfm(dfm, 1, ), dfm[1, ]))
nv <- numeric_version(c("1.2", "3.4"))
stopifnot(identical(format(nv[, 2]), c("2", "4")))
## Default pkgType matches .Platform$pkgType so contrib.url() works on startup.
stopifnot(identical(getOption("pkgType"), "source"))
stopifnot(identical(contrib.url(character()), character()))
## qqplot() supports unequal-length interpolation and conf.level bands (PR#18570).
qx <- (7:1) / 8
qy <- (1:63) / 64
qr <- qqplot(qx, qy, plot.it = FALSE, conf.level = 0.90)
qr2 <- qqplot(qy, qx, plot.it = FALSE, conf.level = 0.90)
stopifnot(identical(64 * as.data.frame(qr)[, 3:4],
                    data.frame(lwr = c(NA, NA, NA, 6, 15, 24, 33),
                               upr = c(31, 40, 49, 58, NA, NA, NA))))
stopifnot(identical(8 * as.data.frame(qr2[3:4]),
                    data.frame(lwr = c(NA, NA, NA, 1:4 + 0),
                               upr = c(4:7 + 0, NA, NA, NA))))
## format() preserves names (and array geometry) on raw vectors.
rr <- as.raw(c(0, 7, 14))
names(rr) <- c("a", "b", "c")
stopifnot(identical(names(format(rr)), c("a", "b", "c")))
## Chained NextMethod() preserves .GenericDefEnv so non-base S3 tables stay visible.
nm_some <- function(object, ...) NextMethod()
.S3method("str", "nm_some", nm_some)
.S3method("str", "nm_s2", nm_some)
nm_x <- structure(list(a = 1, b = 2), class = c("nm_s2", "nm_some"))
nm_out <- capture.output(str(nm_x))
stopifnot(any(grepl("\\$ a: num 1", nm_out)))
## as.POSIXct() preserves dim/dimnames on Date, numeric, and integer matrices,
## so diff() on Date matrices keeps 2D dimensions (reg-tests-1e.R).
dm_src <- provideDimnames(matrix(0, 10L, 1L))
names(dimnames(dm_src)) <- c("row", "col")
stopifnot(identical(dim(as.POSIXct(dm_src)), c(10L, 1L)))
stopifnot(identical(dim(as.POSIXct(matrix(0L, 2L, 3L))), c(2L, 3L)))
dm_date <- .Date(dm_src)
dm_d0 <- dm_date[0L, , drop = FALSE]
stopifnot(identical(dm_d0 - dm_d0, diff(dm_date, lag = 2L, differences = 5L)))
## do.call() turns NA_character_ list names into symbol `NA`, matching GNU
## do_docall so as.data.frame.list() yields "NA." (reg-tests-1e.R).
na_list <- setNames(list(1), NA_character_)
stopifnot(identical(names(do.call(list, na_list)), "NA"))
stopifnot(identical(names(as.data.frame(na_list)), "NA."))
stopifnot(identical(names(as.data.frame.list(c(na_list, list(row.names = 2)))),
                    c("NA.", "row.names")))
## packageEvent user hooks fire in order for onLoad/attach and reverse for detach.
hk_log <- character()
for (id in c("A", "B")) {
    eval(substitute({
        setHook(packageEvent("stats4", "onLoad"), function(pkgname, ...) hk_log <<- c(hk_log, paste("onLoad", pkgname, id)))
        setHook(packageEvent("stats4", "attach"), function(pkgname, ...) hk_log <<- c(hk_log, paste("attach", pkgname, id)))
        setHook(packageEvent("stats4", "detach"), function(pkgname, ...) hk_log <<- c(hk_log, paste("detach", pkgname, id)))
    }, list(id = id)))
}
loadNamespace("stats4")
library("stats4")
## library()/attachNamespace() cache S4 metadata from the package namespace so
## stats4 show/summary methods dispatch automatically.
mle_fit <- stats4::mle(function(mu = 0) -sum(dnorm(1:5, mu, log = TRUE)))
mle_out <- capture.output(print(summary(mle_fit)))
stopifnot(any(grepl("^Maximum likelihood estimation", mle_out)))
stopifnot(any(grepl("^-2 log L:", mle_out)))
detach("package:stats4")
stopifnot(identical(hk_log, c(
    "onLoad stats4 A", "onLoad stats4 B",
    "attach stats4 A", "attach stats4 B",
    "detach stats4 B", "detach stats4 A"
)))
## PR#18627: standalone package functions like stats::t.test are never S3 methods.
stopifnot(identical(dim(t(structure(matrix(, 3, 2), class = "test"))), 2:3))
## arima() rejects invalid non-list seasonal vectors with the GNU message.
ar_err <- tryCatch(arima(presidents, order = c(2, 0, 1), seasonal = c(1, 0)),
                   error = conditionMessage)
stopifnot(grepl("'seasonal'", ar_err, fixed = TRUE))
stopifnot(grepl("must be a non-negative numeric vector", ar_err, fixed = TRUE))
## PR#15275: terms.formula() matches logical and numeric literals (FALSE/0L/0, NA/NA_integer_/NA_real_).
stopifnot(identical(
    attr(terms(~x + f(FALSE) + f(0L) + f(0) + g(NA) + g(NA_integer_) + g(NA_real_)), "variables"),
    quote(list(x, f(FALSE), g(NA)))
))
stopifnot(identical(
    attr(terms(~x + f(0+0i) + f(0+0i) + g(NA_complex_) + g(NA_complex_)), "variables"),
    quote(list(x, f(0+0i), f(0+0i), g(NA_complex_), g(NA_complex_)))
))
## as.data.frame() dispatches 1D and 3D+ arrays to as.data.frame.array.
y3_arr <- array(1:40, dim = c(10, 2, 2), dimnames = list(NULL, letters[1:2], NULL))
stopifnot(identical(names(as.data.frame(y3_arr)), c("a.1", "b.1", "a.2", "b.2")))
y1_arr <- array(1:10, dim = 10)
stopifnot(identical(names(as.data.frame(y1_arr)), "y1_arr"))
## PR#18860: model.frame()/model.matrix() reject non-atomic variables with the GNU error.
mf_dd2 <- mtcars[-match("mpg", names(mtcars))]
mf_err <- tryCatch(
    local({ mpg <- USJudgeRatings; model.matrix(mpg ~ wt, data = mf_dd2) }),
    error = conditionMessage
)
stopifnot(identical(mf_err, "invalid type (list) for variable 'mpg'"))
## print.default() warns once on illegal OutDec when printing floats.
od_old <- suppressWarnings(options(OutDec = "_._", warn = 0))
od_w1 <- tryCatch(print(pi), warning = conditionMessage)
suppressWarnings(options(OutDec = ""))
od_w2 <- tryCatch(print(pi), warning = conditionMessage)
options(od_old)
stopifnot(grepl("more than one character wide", od_w1, fixed = TRUE))
stopifnot(grepl("less than one character wide", od_w2, fixed = TRUE))
## PR#19001: grid:::str.arrow avoids printing "hidden list of 4".
aa_out <- capture.output(str(grid::arrow(type = "closed"), give.attr = FALSE))
stopifnot(!any(grepl("list of ", aa_out, ignore.case = TRUE)))
stopifnot(identical(length(aa_out), 5L))
stopifnot(identical(aa_out[1L], "\"arrow\" (pkg {grid}) object:"))
## Bounded quadratic through genuine L-BFGS-B with analytic gradient:
## min (x-2)^2 + (y+1)^2 over x in [0,1], y in [-5,5] -> boundary (1,-1).
qf <- function(p) (p[1] - 2)^2 + (p[2] + 1)^2
qg <- function(p) c(2 * (p[1] - 2), 2 * (p[2] + 1))
lb <- optim(c(0.5, 0), qf, qg, method = "L-BFGS-B", lower = c(0, -5), upper = c(1, 5))
stopifnot(lb$convergence == 0)
stopifnot(abs(lb$par[1] - 1) < 1e-6, abs(lb$par[2] - (-1)) < 1e-6)
stopifnot(abs(lb$value - 1) < 1e-6)
## Rosenbrock through BFGS honouring the analytic gradient exactly.
fr <- function(p) 100 * (p[2] - p[1]^2)^2 + (1 - p[1])^2
grr <- function(p) c(-400 * p[1] * (p[2] - p[1]^2) - 2 * (1 - p[1]), 200 * (p[2] - p[1]^2))
rb <- optim(c(-1.2, 1), fr, grr, method = "BFGS")
stopifnot(rb$convergence == 0)
stopifnot(abs(rb$par[1] - 1) < 1e-4, abs(rb$par[2] - 1) < 1e-4)
## The registered vmmin lattice is GNU bit-exact on the Rosenbrock oracle.
## Compare the 17-digit renderings because the decimal spellings of several
## adjacent doubles are not themselves round-trippable literals.
stopifnot(identical(format(rb$par, digits = 17),
                    c("0.99999999690491426", "0.99999999379741933")))
stopifnot(identical(format(rb$value, digits = 17), "9.5949545448136196e-18"))
stopifnot(identical(as.integer(rb$counts), c(110L, 43L)))
## optimHess matches the numerical lattice at the optimum.
hh <- optimHess(c(1, 1), fr, grr)
stopifnot(abs(hh[1, 1] - 802) < 1, abs(hh[2, 2] - 200) < 1, abs(hh[1, 2] + 400) < 1)
hh05 <- optimHess(c(.5, .7), fr, grr)
stopifnot(identical(format(as.numeric(hh05), digits = 17),
                    c("  22.000399999988929", "-199.999999999995737",
                      "-199.999999999995737", " 199.999999999995737")))
## The registered nmmin and cgmin lattices are GNU bit-exact on the same
## Rosenbrock oracle (CG intentionally stops at the default gradient budget).
nm <- optim(c(-1.2, 1), fr, grr, method = "Nelder-Mead")
stopifnot(identical(format(nm$par, digits = 17),
                    c("1.0002601387256695", "1.0005059993037650")))
stopifnot(identical(format(nm$value, digits = 17), "8.8252410967227472e-08"))
stopifnot(identical(as.integer(nm$counts), c(195L, NA_integer_)), identical(nm$convergence, 0L))
cg <- optim(c(-1.2, 1), fr, grr, method = "CG")
stopifnot(identical(format(cg$par, digits = 17),
                    c("-0.76483729573304160", " 0.59275883367186466")))
stopifnot(identical(format(cg$value, digits = 17), "3.1065787964981539"))
stopifnot(identical(as.integer(cg$counts), c(402L, 101L)), identical(cg$convergence, 1L))
## SANN's candidate-generator lattice and uniform-stream consumption are
## GNU bit-exact when the candidate generator is user supplied.
sann.gen <- function(x) x + c(.01, -.02)
set.seed(123)
sa <- optim(c(-1.2, 1), fr, sann.gen, method = "SANN",
            control = list(maxit = 50, temp = 10, tmax = 10))
stopifnot(identical(format(sa$par, digits = 17),
                    c("-0.97999999999999976", " 0.55999999999999961")))
stopifnot(identical(format(sa$value, digits = 17), "19.952415999999992"))
stopifnot(identical(as.integer(sa$counts), c(50L, NA_integer_)), identical(sa$convergence, 0L))
stopifnot(identical(format(runif(1), digits = 17), "0.59414202044717968"))
## The default normal candidate generator now rides a bit-exact qnorm/rnorm
## inversion stream, so the richer stochastic SANN oracle is exact as well.
set.seed(123)
sad <- optim(c(-1.2, 1), fr, method = "SANN",
             control = list(maxit = 200, temp = 10, tmax = 10))
stopifnot(identical(format(sad$par, digits = 17), sad.par))
stopifnot(identical(format(sad$value, digits = 17), sad.value))
stopifnot(identical(as.integer(sad$counts), c(200L, NA_integer_)), identical(sad$convergence, 0L))
stopifnot(identical(format(runif(1), digits = 17), "0.45787679706700146"))
## qnorm's AS241 central and tail rational ladders use GNU floating
## contraction exactly, making the inversion stream bit-exact.
stopifnot(identical(format(qnorm(c(.2, .5, .8, .999999999999, 1e-10, 1e-5)), digits = 17), quantiles))
set.seed(123)
stopifnot(identical(format(rnorm(10), digits = 17), draws))
## GNU's mean correction pass is observable for ordinary decimal series.
ymeancheck <- c(1.2,2.1,1.7,2.8,3.2,2.6,3.4,2.9,3.8,3.1)
stopifnot(identical(mean(ymeancheck), corrected.mean))
stopifnot(identical(sum(ymeancheck)/10, 2.6800000000000002))
## arima0 oracle data exactly (GNU R, tol 1e-5).
xx <- c(2,1,3,1,4,5,8,4,6,4,7,1,3,5,4,7,6,3,8,4,3,1)
a.css <- arima0(xx, order = c(1, 0, 0), method = "CSS")
stopifnot(abs(a.css$coef[1] - .04665557) < 1e-5)
stopifnot(abs(a.css$coef[2] - 4.175108) < 1e-5)
stopifnot(abs(a.css$sigma2 - 4.71661) < 1e-5)
stopifnot(abs(a.css$loglik - (-48.27864)) < 1e-5)
a.ml <- arima0(xx, order = c(1, 0, 0), method = "ML")
stopifnot(abs(a.ml$coef[1] - .121561) < 1e-5)
stopifnot(abs(a.ml$coef[2] - 4.059145) < 1e-5)
stopifnot(abs(a.ml$sigma2 - 4.65309) < 1e-5)
stopifnot(abs(a.ml$loglik - (-48.13694)) < 1e-5)
## var.coef positive definite and matching GNU.
stopifnot(abs(a.ml$var.coef[1, 1] - .04971) < 1e-4)
stopifnot(abs(a.ml$var.coef[2, 2] - .27507) < 1e-4)
## differencing, nontrivial MA, xreg, single fixed term, seasonal oracle.
a.d <- arima0(xx, order = c(1, 1, 0), method = "ML")
stopifnot(abs(a.d$coef[1] - (-.5519884)) < 1e-5, abs(a.d$sigma2 - 5.5046174) < 1e-5)
a.m <- arima0(xx, order = c(0, 0, 1), method = "ML")
stopifnot(abs(a.m$coef[1] - .08443241) < 1e-5, abs(a.m$coef[2] - 4.07347166) < 1e-5)
stopifnot(abs(a.m$sigma2 - 4.67349431) < 1e-5)
a.x <- arima0(xx, order = c(1, 0, 0), xreg = seq_len(length(xx)), method = "ML")
stopifnot(abs(a.x$coef[1] - .07453266) < 1e-5, abs(a.x$coef[2] - 3.35998106) < 1e-5)
stopifnot(abs(a.x$coef[3] - .06192440) < 1e-5, abs(a.x$sigma2 - 4.52924350) < 1e-5)
a.f <- arima0(xx, order = c(1, 0, 0), fixed = c(0.3, NA), method = "ML", transform.pars = FALSE)
stopifnot(abs(a.f$coef[1] - .3) < 1e-9, abs(a.f$coef[2] - 3.993750) < 1e-5)
stopifnot(abs(a.f$sigma2 - 4.772253) < 1e-5)
a.s <- arima0(xx, order = c(1, 0, 0), seasonal = list(order = c(0, 0, 1), period = 3), method = "ML")
stopifnot(abs(a.s$coef[1] - .1172938) < 1e-5, abs(a.s$coef[2] - (-.1640208)) < 1e-5)
stopifnot(abs(a.s$coef[3] - 4.1416888) < 1e-5, abs(a.s$sigma2 - 4.5624971) < 1e-5)
## callback errors must propagate, never swallowed.
bad <- tryCatch(optim(c(1, 1), function(p) stop("boom"), method = "BFGS"),
                error = function(e) conditionMessage(e))
stopifnot(identical(bad, "boom"))
bad2 <- tryCatch(arima0(xx, order = c(1, 0, 0), init0 = c(NA, NA), method = "ML"),
                 error = function(e) "caught")
stopifnot(identical(bad2, "caught"))
"#;
    session
        .eval_script(script)
        .expect("stats optimizer arima oracle regression");
}

/// The admission checks exactly as the review arranges — oversized
/// seasonal orders, malformed controls and callback stops refuse
/// through the error path rather than panicking in safe Rust or
/// silently continuing.
#[test]
fn optimizer_arima_admission_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
## Oversized seasonal period rejects rather than overflowing packed
## dimension arithmetic.
err <- tryCatch(.arima0_eval(c(0,0,1,0,100000), 1:10, NULL, 0.2, .01, FALSE, FALSE, 0),
                error = function(e) "caught")
stopifnot(identical(err, "caught"))
## Negative orders reject.
err <- tryCatch(.arima0_eval(c(-1,0,0,0,1), 1:10, NULL, 0.2, .01, FALSE, FALSE, 0),
                error = function(e) "caught")
stopifnot(identical(err, "caught"))
## Empty series rejects.
err <- tryCatch(.arima0_eval(c(1,0,0,0,1), numeric(0), NULL, 0.2, .01, FALSE, FALSE, 0),
                error = function(e) "caught")
stopifnot(identical(err, "caught"))
## Non-integer or non-finite ncond rejects.
err <- tryCatch(.arima0_eval(c(1,0,0,0,1), 1:10, NULL, c(0.2, 5), .01, FALSE, FALSE, NA),
                error = function(e) "caught")
stopifnot(identical(err, "caught"))
err <- tryCatch(.arima0_eval(c(1,0,0,0,1), 1:10, NULL, c(0.2, 5), .01, FALSE, FALSE, 1.5),
                error = function(e) "caught")
stopifnot(identical(err, "caught"))
## xreg of conflicting length rejects.
err <- tryCatch(.arima0_eval(c(1,0,0,0,1), 1:10, matrix(1:6, 3, 2), c(0.2, 5), .01, FALSE, FALSE, 0),
                error = function(e) "caught")
stopifnot(identical(err, "caught"))
## A non-finite objective refuses with GNU's exact message rather than
## iterating meaninglessly.
err <- tryCatch(optim(c(1, 1), function(p) NaN, method = "L-BFGS-B", lower = c(-5, -5), upper = c(5, 5)),
                error = function(e) conditionMessage(e))
stopifnot(identical(err, "L-BFGS-B needs finite values of 'fn'"))
## A malformed gradient refuses rather than panicking on the index.
err <- tryCatch(optim(c(1, 1), function(p) sum(p^2), function(p) c(1, 2, 3),
                      method = "L-BFGS-B", lower = c(-5, -5), upper = c(5, 5)),
                error = function(e) "caught")
stopifnot(identical(err, "caught"))
## A callback stop halts the lattice and no further evaluations happen.
evals <- 0
err <- tryCatch(optim(c(1, 1), function(p) { evals <<- evals + 1; if (evals >= 2) stop("halt"); sum(p^2) },
                      method = "L-BFGS-B", lower = c(-5, -5), upper = c(5, 5)),
                error = function(e) conditionMessage(e))
stopifnot(identical(err, "halt"))
stopifnot(evals <= 4)
## Zero fnscale refuses rather than dividing by zero.
err <- tryCatch(optim(c(1, 1), function(p) sum(p^2), method = "L-BFGS-B",
                      lower = c(-5, -5), upper = c(5, 5), control = list(fnscale = 0)),
                error = function(e) "caught")
stopifnot(identical(err, "caught"))
"#;
    session
        .eval_script(script)
        .expect("optimizer arima admission regression");
}

#[test]
fn finalizer_runs_after_statement_effects_with_key_argument() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script("fin <- function(x) { seen <<- x; cat('fin\\n') }")
        .expect("finalizer definition");
    let (_weakref, key) = queue_dead_key_finalizer(&mut session, "fin");

    let output = session
        .eval_script("cat('statement\\n')")
        .expect("statement");
    assert_eq!(output, "statement\nfin\n");
    let seen_sym = session.interner.intern_symbol("seen");
    let seen = r_core::env::lookup(&session.heap, session.global_env, seen_sym)
        .expect("finalizer resurrection binding")
        .1
        .value;
    assert_eq!(seen, key, "the finalizer receives the dying key itself");
}

#[test]
fn exit_finalizers_run_newest_first_through_the_r_surface() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            "e <- new.env()\n\
                 reg.finalizer(e, function(x) cat('fin1\\n'), onexit=TRUE)\n\
                 reg.finalizer(e, function(x) cat('fin2\\n'), onexit=TRUE)\n\
                 f <- new.env()\n\
                 reg.finalizer(f, function(x) cat('noexit\\n'), onexit=FALSE)",
        )
        .expect("registrations");
    let output = session.run_exit_finalizers();
    assert_eq!(output, "fin2\nfin1\n", "newest-first, onexit only");
}

#[test]
fn exit_finalizer_errors_are_contained_and_later_ones_run() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            "e <- new.env()\n\
                 reg.finalizer(e, function(x) cat('ok\\n'), onexit=TRUE)\n\
                 reg.finalizer(e, function(x) stop('boom'), onexit=TRUE)",
        )
        .expect("registrations");
    let result = session.run_exit_finalizers_full();
    assert_eq!(result.stdout_bytes, b"ok\n");
    assert_eq!(result.stderr, "Error in (function (x)  : boom\n");
    assert_eq!(result.output_bytes, b"Error in (function (x)  : boom\nok\n");
    assert!(result.error.is_none());
    assert!(session.run_exit_finalizers_full().output_bytes.is_empty());
}

#[test]
fn finalizer_error_is_contained_and_later_finalizers_still_run() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script("fin_ok <- function(x) cat('ok\\n')\nfin_error <- function(x) { cat('errfin\\n'); stop('boom') }")
        .expect("finalizer definitions");
    // Queue the erroring entry first; its contained error must not
    // suppress the later finalizer when the boundary drain walks the
    // pending queue in order.
    queue_dead_key_finalizer(&mut session, "fin_error");
    queue_dead_key_finalizer(&mut session, "fin_ok");

    let output = session
        .eval_script("cat('statement\\n')")
        .expect("statement");
    assert_eq!(output, "statement\nerrfin\nok\nError in finalizer: boom\n");
}

#[test]
fn wilcox_signrank_public_wrappers_use_registered_nmath_kernels() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
stopifnot(identical(pwilcox(c(-1,0,1),1,1), c(0,0.5,1)))
stopifnot(identical(dwilcox(c(-1,0,1,2),1,2), c(0,1/3,1/3,1/3)))
x <- -1:(3*4+1)
stopifnot(isTRUE(all.equal(pwilcox(x,3,4),cumsum(dwilcox(x,3,4)), tolerance=64*.Machine$double.eps)))
stopifnot(identical(qwilcox(c(.1,.5,1),1,1), c(0,0,1)))
sx <- -1:7
stopifnot(isTRUE(all.equal(psignrank(sx,3),cumsum(dsignrank(sx,3)), tolerance=64*.Machine$double.eps)))
"#;
    session
        .eval_script(script)
        .expect("wilcox/signrank registered-kernel regression");
}

#[test]
fn integrate_finite_range_uses_registered_quadpack_kernel() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
ii <- integrate(dbeta, 0, 1, 0.8, 0.5, ncp=1000)
stopifnot(identical(ii$subdivisions, 10L), abs(ii$value - 1) < 3e-7)
sv <- integrate(function(x) 1/sqrt(x), 0, 1)
stopifnot(identical(sv$subdivisions, 6L), abs(sv$value - 2) < 1e-12)
"#;
    session
        .eval_script(script)
        .expect("integrate QUADPACK regression");
}

#[test]
fn reg_tests_1e_rep_format_active_binding_parity() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
## PR#18926 rep() overflow and mismatch messages
repXerr <- quote({
    rep(1,   times = 4503599627370496, each = 2)
    rep(1:2, times = 4503599627370496)
    rep(1:2^30,                         each = 2^31+2)
    rep(1:(2^31+1),                     each = 2^31+2)
    rep(1:(2^31+1), times = 1:(2^31+3), each = 2^31+2)
    rep(1:3, times = 1:3, each = 0)
    rep(1:3, times = 1:3, each = 2)
    rep(1, times = -1)
    rep(1, times = NA)
    rep(1:3, times = 1:4)
    rep(1:(2^31+1), times = 1:(2^31+3))
})
repE <- vapply(repXerr[-1L], \(xpr) tryCatch(eval(xpr), error = conditionMessage), "<err>")
stopifnot(
    identical(repE, repE[c(rep(1, 4), rep(5, 3), rep(8, 4))]),
    identical(repE[[1]], "length(x) * 'times' * 'each' is too large"),
    identical(repE[[7]], "invalid 'times' argument, given the value of 'each'"),
    identical(repE[[8]], "invalid 'times' argument")
)

## format(pi) OutDec warning comes through prettyNum(.Internal(format(...)))
op <- options(OutDec = ".,", warn = 1)
m <- capture.output(format(pi), type = "message")
options(op)
stopifnot(
    grepl("^Warning in prettyNum\\(\\.Internal\\(format\\(", m[1]),
    grepl("the decimal mark is more than one character wide", m[length(m)])
)

## .Library.site is an active binding in baseenv()
stopifnot(
    identical(.Internal(getBindingType(as.name(".Library.site"), baseenv())), "active"),
    is.function(.Internal(activeBindingFunction(as.name(".Library.site"), baseenv()))),
    is.character(.Library.site)
)
"#;
    session
        .eval_script(script)
        .expect("reg-tests-1e rep/format/active-binding parity");
}

#[test]
fn reg_tests_1e_dcf_utf8_and_closure_wrappers_parity() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
## Sys.info and body are closures so formals(g) <- formals(g) and body(h) <- body(h) work
for (f in c(Sys.info, body, lm)) {
    g <- f; formals(g) <- formals(g)
    h <- f; body(h) <- body(h)
    stopifnot(identical(g, f), identical(h, f))
}

## read.dcf() and write.dcf() always use UTF-8 (r-dev-day issue 156)
eacute <- intToUtf8(0xe9)
ccedil <- intToUtf8(0xe7)
tf <- tempfile()
con <- file(tf, "wb")
writeBin(charToRaw("Package: testpkg\nTitle: caf\xc3\xa9\nAuthor: Fran\xffois\n"), con)
close(con)
dC <- read.dcf(tf)
dR <- read.dcf(tf, all = TRUE)
unlink(tf)
stopifnot(
    dC[1, "Title"] == paste0("caf", eacute),
    Encoding(dC[1, "Title"]) == "UTF-8",
    dC[1, "Author"] == "Fran<ff>ois",
    identical(unname(dC[1, "Title"]), dR$Title),
    identical(unname(dC[1, "Author"]), dR$Author)
)

x <- data.frame(
    Package = "testpkg",
    Author = "Fran\xe7ois",
    Note = "bad\xffbyte",
    stringsAsFactors = FALSE
)
Encoding(x$Author) <- "latin1"
Encoding(x$Note) <- "UTF-8"
tf2 <- tempfile()
write.dcf(x, tf2)
stopifnot(validUTF8(rawToChar(readBin(tf2, "raw", file.size(tf2)))))
y <- read.dcf(tf2)
unlink(tf2)
stopifnot(
    y[1, "Author"] == paste0("Fran", ccedil, "ois"),
    Encoding(y[1, "Author"]) == "UTF-8",
    y[1, "Note"] == "bad<ff>byte"
)
"#;
    session
        .eval_script(script)
        .expect("reg-tests-1e dcf/closure-wrappers parity");
}

#[test]
fn reg_tests_1e_contextstack_overflow_parity() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
nTXT <- 50L
txtL <- list(
    brace = strrep("{", nTXT),
    paren = strrep("(", nTXT),
    brack = strrep("x[", nTXT),
    brac2 = strrep("x[[", nTXT %/% 2L),
    cmpIf = paste0("{", strrep("if(1)", nTXT), "}")
)
E <- lapply(txtL, \(txt) tryCatch(parse(text = txt), error = identity))
isErr <- vapply(E, inherits, NA, what = c("contextstackOverflow", "parseError", "error"))
stopifnot(all(isErr))
"#;
    session
        .eval_script(script)
        .expect("reg-tests-1e contextstackOverflow PR#18458 parity");
}

#[test]
fn reg_tests_2_aggregate_seq_double_and_unload_hooks_parity() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
## aggregate.ts supports ndeltat, nfrequency, ts.eps, and ...
x <- rep(6:10, 1:5)
a1 <- aggregate(as.ts(x), FUN = mean, ndeltat = 5)
a2 <- aggregate(as.ts(x), FUN = mean, nfrequency = 0.2)
stopifnot(
    identical(tsp(a1), c(1, 11, 0.2)),
    isTRUE(all.equal(as.numeric(a1), c(7.2, 8.8, 10.0))),
    identical(a1, a2)
)

## seq.default checks finiteness before '(to - from)/by'
stopifnot(
    identical(tryCatch(seq.default(NaN), error = conditionMessage), "'from' must be a finite number"),
    identical(tryCatch(seq.default(to = NaN), error = conditionMessage), "'to' must be a finite number"),
    identical(tryCatch(seq.default(NaN, NaN), error = conditionMessage), "'from' must be a finite number")
)

## double() validates length (rejects logical, negative, NA, length != 1, NULL)
for (bad in list(FALSE, TRUE, NA, -1, c(1, 2), NULL, integer(0))) {
    stopifnot(identical(tryCatch(double(bad), error = conditionMessage), "invalid 'length' argument"))
}
stopifnot(identical(double("1"), 0))

## unloadNamespace fires packageEvent(..., "onUnload") in reverse order even for predecoded pkgs
events <- character()
setHook(packageEvent("stats4", "onUnload"), function(pkg, path) events <<- c(events, paste("A", pkg)))
setHook(packageEvent("stats4", "onUnload"), function(pkg, path) events <<- c(events, paste("B", pkg)))
loadNamespace("stats4")
unloadNamespace("stats4")
setHook(packageEvent("stats4", "onUnload"), NULL, action = "replace")
stopifnot(identical(events, c("B stats4", "A stats4")))
"#;
    session
        .eval_script(script)
        .expect("reg-tests-2 aggregate/seq/double/unload-hooks parity");
}

#[test]
fn reg_tests_2_list_matrix_na_print_parity() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
m22 <- matrix(list(NA_complex_, 3, "A string", NA_complex_), 2, 2)
out <- capture.output(print(m22, na.print = "<missing value>"))
stopifnot(
    identical(out, c(
        "     [,1]            [,2]           ",
        "[1,] <missing value> \"A string\"     ",
        "[2,] 3               <missing value>"
    ))
)
"#;
    session
        .eval_script(script)
        .expect("reg-tests-2 list matrix na.print parity");
}

#[test]
fn reg_tests_1e_ls_str_missing_arg_parity() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
M <- alist(.=)$.
stopifnot(missing(M))
e <- tryCatch(get("M", envir = environment()), error = identity)
stopifnot(inherits(e, "getMissingError"), inherits(e, "missingArgError"), inherits(e, "error"))
out <- capture.output(ls.str(envir = environment(), pattern = "^M$"))
stopifnot(identical(out, "M : <missing>"))
"#;
    session
        .eval_script(script)
        .expect("reg-tests-1e ls.str missing argument parity");
}

#[test]
fn reg_tests_1e_as_data_frame_closure_and_deprecation_parity() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
## base::as.data.frame is a closure so setGeneric("as.data.frame") works
stopifnot(is.function(as.data.frame), !is.primitive(as.data.frame))
setGeneric("as.data.frame")
f <- as.data.frame(factor(1))
removeGeneric("as.data.frame")
stopifnot(is.data.frame(f), is.factor(f[[1L]]))

## mapply(as.data.frame, ...) must not warn
op <- options(warn = 2)
d2 <- mapply(as.data.frame, x = 1:3, row.names = letters[1:3])
stopifnot(is.list(d2), identical(unlist(unname(d2)), 1:3))
options(op)

## Direct calls to as.data.frame.<cls>() emit deprecation warnings
w <- tryCatch(as.data.frame.logical(TRUE), warning = conditionMessage)
stopifnot(grepl("deprecated.*as\\.data\\.frame\\.vector", w))
w2 <- tryCatch(as.data.frame.numeric_version(numeric_version("1.0")), warning = conditionMessage)
stopifnot(grepl("deprecated.*as\\.data\\.frame\\.vector", w2))
"#;
    session
        .eval_script(script)
        .expect("reg-tests-1e as.data.frame closure/deprecation parity");
}

#[test]
fn reg_tests_1e_parse_latex_and_bibentry_parity() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
## Conversion of LaTeX accents: \~{n} etc vs. \~{}, accented I and i
stopifnot(identical(
    tools::parseLatex("El\\~{}Ni\\~{n}o") |>
        tools::latexToUtf8() |>
        tools::deparseLatex(dropBraces = TRUE),
    "El~Ni\u00F1o"))
stopifnot(tools:::cleanupLatex(r"(\`{I}\'{I}\^{I}\"{I})")
          == "\u00cc\u00cd\u00ce\u00cf")
stopifnot(tools:::cleanupLatex(r"(\`{i}\'{i}\^{i}\"{i})")
          == "\u00ec\u00ed\u00ee\u00ef")

## tools::deparseLatex() can drop successive LaTeX groups
bib1 <- bibentry("misc", key = "test", year = "2023",
                 author = r"(averig{\"u}{\'e})")
bib2 <- bib1; bib2$author$family <- r"(averig\"{u}\'{e})"
roundtrip <- function (tex, drop = FALSE)
    tex == tools::deparseLatex(tools::parseLatex(tex), dropBraces = drop)
stopifnot(exprs = {
    citeNatbib("test", bib1) == "(averig\u00fc\u00e9 2023)"
    citeNatbib("test", bib2) == citeNatbib("test", bib1)
    roundtrip(r"(\{R\})", TRUE)
    roundtrip(r"(\href{https://bugs.R-project.org/}{Bugs})", TRUE)
    roundtrip(r"(\item text)")
})

## Conversion of LaTeX accents in publisher and series bibentry fields
bib <- bibentry("book", author = person("Anonymous"), title = "Title", year = 1,
                publisher = "Universidad de Ja{\\'e}n",
                series = "Os {Economistas}")
rd <- tools::toRd(bib)
stopifnot(endsWith(rd, "Ja\u00e9n."), grepl("Os Economistas", rd))

## Verbatim environment, math, displaymath, comments, and definitions
v <- tools::parseLatex(r"(\begin{verbatim}x\end{other}\end{verbatim})")
stopifnot(identical(attr(v[[1L]], "latex_tag"), "ENVIRONMENT"),
          identical(v[[1L]][[1L]], "verbatim"),
          identical(attr(v[[1L]][[2L]][[1L]], "latex_tag"), "VERB"))
e <- tryCatch(tools::parseLatex(r"(\end{verbatim})"), error = identity)
stopifnot(inherits(e, "error"), grepl("unexpected END", conditionMessage(e)))

## PR#18855: unbalanced \begin/\end inside definition bodies, nested \Sexpr
stopifnot(inherits(tryCatch(tools::parseLatex("{"), error = identity), "error"))
tools::parseLatex("\\begin{foo}\\end{foo}")
stopifnot(identical(tools::deparseLatex(tools::parseLatex("\\Sexpr{ 1 + {1} }")),
                    "\\Sexpr{ 1 + {1} }"))
stopifnot(inherits(tryCatch(tools::parseLatex("\\begin{foo} abc \\end{bar}"), error = identity),
                   "error"))
d <- tools::parseLatex("\\newcommand{\\test}{\\begin{foo}}")
stopifnot(identical(attr(d[[1L]], "latex_tag"), "DEFINITION"),
          identical(c(d[[1L]][[3L]][[1L]]), "\\begin"),
          identical(attr(d[[1L]][[3L]][[1L]], "latex_tag"), "MACRO"))
tools::parseLatex("\\newenvironment{x}{\\begin{foo}}{\\end{foo}}")
"#;
    session
        .eval_script(script)
        .expect("reg-tests-1e parseLatex/bibentry parity");
}

#[test]
fn reg_tests_2_terms_expand_dots_parens_parity() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
stopifnot(
    identical(deparse(formula(terms(breaks ~ ., data = warpbreaks))),
              "breaks ~ wool + tension"),
    identical(deparse(formula(terms(breaks ~ . - tension, data = warpbreaks))),
              "breaks ~ (wool + tension) - tension"),
    identical(deparse(formula(terms(breaks ~ .^2, data = warpbreaks))),
              "breaks ~ (wool + tension)^2"),
    identical(deparse(formula(terms(breaks ~ . + 1, data = warpbreaks))),
              "breaks ~ wool + tension + 1"),
    identical(deparse(formula(terms(breaks ~ 1 + ., data = warpbreaks))),
              "breaks ~ 1 + (wool + tension)"),
    identical(deparse(formula(terms(breaks ~ (.), data = warpbreaks))),
              "breaks ~ (wool + tension)"),
    identical(deparse(formula(terms(breaks ~ . - tension - wool, data = warpbreaks))),
              "breaks ~ (wool + tension) - tension - wool")
)
"#;
    session
        .eval_script(script)
        .expect("reg-tests-2 terms expandDots parens parity");
}

#[test]
fn namespace_package_name_and_stats4_generic_identity_parity() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
## Bundled namespaces carry .packageName so library(grid)/library(parallel)
## do not trigger getPackageName() warnings when methods is loaded.
op <- options(warn = 2)
library(grid)
library(parallel)
stopifnot(identical(get(".packageName", envir = asNamespace("grid")), "grid"),
          identical(get(".packageName", envir = asNamespace("parallel")), "parallel"))
options(op)

## Caching S4 metadata before attaching keeps stats4::plot and package:stats4's
## plot identical so later setMethod("plot", ...) calls register in the active generic.
library(stats4)
stopifnot(identical(stats4::plot, get("plot", "package:stats4")),
          identical(getGeneric("plot"), stats4::plot))
setClass("MyClass", representation(val = "numeric"))
setMethod("plot", signature(x = "MyClass"), function(x, y, ...) NULL)
stopifnot(identical(as.character(getMethod("plot", "MyClass")@defined), c("MyClass", "ANY")))
"#;
    session
        .eval_script(script)
        .expect("namespace .packageName and stats4 generic identity parity");
}

#[test]
fn reg_tests_1d_and_2_matchvar_pmin_rownames_methods_parity() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
## reg-tests-1d.R:1906: missing-argument symbol inside AST call (y[, 1])
e <- quote(y[, 1])
stopifnot(is.symbol(e[[3L]]), !is.pairlist(e[[3L]]), identical(length(e[[3L]]), 1L))
y <- matrix(1:6, 3, 2)
m2 <- lm(y ~ exp(y[, 1]^2))
stopifnot(inherits(m2, "mlm"))

## reg-tests-2.R:2178-2180: pmin/pmax with NULL and empty/integer inputs
stopifnot(
    identical(pmin(NULL, integer(0)), integer(0)),
    identical(pmax(integer(0), NULL), integer(0)),
    identical(pmin(NULL, 1:3), integer(0)),
    identical(pmin(NULL, 1.5), numeric(0)),
    identical(pmin(NULL, "a"), character(0))
)

## reg-tests-2.R:2115: data.frame(1:4, row.names = 1:4) compacts to c(NA, 4L)
d0 <- d1 <- data.frame(1:4, row.names = 1:4)
row.names(d0) <- NULL
stopifnot(identical(.row_names_info(d0, 0L), c(NA_integer_, -4L)),
          identical(.row_names_info(d1, 0L), c(NA_integer_, 4L)))

## reg-tests-2.R:1025: .S3methods(class = ...) excludes non-generic base functions
m_df <- c(utils::.S3methods(class = "data.frame"))
stopifnot(!("as.data.frame" %in% m_df), !("is.data.frame" %in% m_df),
          "as.data.frame.data.frame" %in% m_df, "is.na.data.frame" %in% m_df,
          "[.data.frame" %in% m_df, "print.data.frame" %in% m_df)
m_ct <- c(utils::.S3methods(class = "POSIXct"))
stopifnot(!("as.POSIXct" %in% m_ct), "print.POSIXct" %in% m_ct)
"#;
    session
        .eval_script(script)
        .expect("reg-tests-1d/2 matchVar, pmin, row.names, methods parity");
}
