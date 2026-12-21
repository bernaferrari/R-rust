use super::*;

/// GNU's installed datasets package carries morley.tab as a real
/// resource below system.file's package root. The baked installation
/// exposes the same bytes through the session filesystem: the probe
/// path exists, readLines sees all 102 installed lines verbatim, and
/// missing resources/package names still answer the empty string.
#[test]
fn baked_system_file_morley_resource_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r##"
mor <- system.file('data/morley.tab', package='datasets')
stopifnot(nchar(mor) > 0, file.exists(mor))
ll <- readLines(mor)
stopifnot(length(ll) == 102L)
stopifnot(identical(ll[1], '    Expt  Run  Speed'))
stopifnot(identical(ll[2], '001    1    1    850'))
stopifnot(identical(ll[101], '100    5   20    870'))
stopifnot(identical(ll[102], ''))
stopifnot(system.file('no-such-resource', package='datasets') == '')
stopifnot(system.file('data/morley.tab', package='no_such_package') == '')
"##,
        )
        .expect("baked system.file morley resource regression");
}

/// GNU read.table's missing-header inference: one fewer field on the
/// first line means that line names the data columns and the first data
/// field is the row-name column. Leading whitespace is separator, never
/// an empty field. morley.tab thereby round-trips into the identical
/// dataset object, including integer columns and character row names.
#[test]
fn read_table_infers_row_name_header_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r##"
mor <- system.file('data/morley.tab', package='datasets')
x <- read.table(mor)
stopifnot(identical(x, morley))
stopifnot(identical(dim(x), c(100L, 3L)))
stopifnot(identical(names(x), c('Expt', 'Run', 'Speed')))
stopifnot(identical(row.names(x)[1:3], c('001', '002', '003')))
txt <- '  a b\n1 2\n'
y <- read.table(text = txt, header = TRUE)
stopifnot(identical(names(y), c('a', 'b')), identical(dim(y), c(1L, 2L)))
tf <- tempfile()
writeLines(c('\"B1', 'B2\"', 'B3'), tf)
z <- read.table(tf, header = TRUE)
stopifnot(identical(z, data.frame(B1.B2 = 'B3')))
"##,
        )
        .expect("read.table row-name header oracle regression");
}

/// GNU compressed connections encode complete gzip/bzip2/xz members
/// on close. The oracle byte streams are exact for the small probe —
/// including gzip's mtime-zero Unix header and xz's CRC32 check — and
/// morley.tab's compressed sizes are GNU's 582/482/476 bytes while
/// transparent read.table inflation round-trips the identical frame.
/// A write through a closed connection is transiently open exactly as
/// GNU's connection layer arranges.
#[test]
fn compressed_file_connections_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r##"
tf <- tempfile()
writeLines(c('a','bb'), con <- gzfile(tf))
stopifnot(!isOpen(con))
close(con)
bytes <- readBin(tf, 'raw', 100)
stopifnot(identical(bytes, as.raw(c(
    0x1f,0x8b,0x08,0x00,0x00,0x00,0x00,0x00,0x00,0x03,
    0x4b,0xe4,0x4a,0x4a,0xe2,0x02,0x00,0xf1,0xb6,0x80,
    0xf1,0x05,0x00,0x00,0x00))))
stopifnot(identical(readLines(tf), c('a', 'bb')))
writeLines(c('a','bb'), con <- bzfile(tf)); close(con)
stopifnot(file.info(tf)$size == 41, identical(readLines(tf), c('a', 'bb')))
writeLines(c('a','bb'), con <- xzfile(tf, compression=-9)); close(con)
stopifnot(file.info(tf)$size == 60, identical(readLines(tf), c('a', 'bb')))
bytes <- readBin(tf, 'raw', 100)
stopifnot(identical(bytes[1:12], as.raw(c(0xfd,0x37,0x7a,0x58,0x5a,0x00,0x00,0x01,0x69,0x22,0xde,0x36))))
mor <- system.file('data/morley.tab', package='datasets')
ll <- readLines(mor)
writeLines(ll, con <- gzfile(tf)); close(con)
stopifnot(file.info(tf)$size == 582, identical(read.table(tf), morley))
writeLines(ll, con <- bzfile(tf)); close(con)
stopifnot(file.info(tf)$size == 482, identical(read.table(tf), morley))
writeLines(ll, con <- xzfile(tf, compression=-9)); close(con)
stopifnot(file.info(tf)$size == 476, identical(read.table(tf), morley))
for (ctor in c(gzfile, bzfile, xzfile)) {
    con <- ctor(tf, "w"); writeLines(as.character(1:50), con); close(con)
    con <- ctor(tf, "a"); writeLines(as.character(51:70), con); close(con)
    stopifnot(length(readLines(tf)) == 70)
}
unlink(tf)
"##,
        )
        .expect("compressed file connection GNU oracle regression");
}

/// GNU memCompress/memDecompress codec behavior. The compressed bytes
/// are exact oracle streams: gzip is zlib's RFC1950 level-6 stream,
/// bzip2 level 9, xz liblzma preset 9|EXTREME with CRC32. Character
/// input collapses with newlines, explicit and unknown-type decoding
/// round-trip, and asChar materializes the character payload.
#[test]
fn mem_compress_memdecompress_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r##"
char <- paste(replicate(200, '1234567890'), collapse='')
raw.driver <- charToRaw(char)
gz <- memCompress(raw.driver, 'gzip')
stopifnot(identical(gz, as.raw(c(
    0x78,0x9c,0x33,0x34,0x32,0x36,0x31,0x35,0x33,0xb7,0xb0,0x34,
    0x30,0x1c,0x65,0x8d,0xb2,0x46,0x59,0xa3,0xac,0x51,0xd6,0x28,
    0x6b,0x94,0x35,0x44,0x59,0x00,0x41,0xc5,0x9a,0x38))))
bz <- memCompress(raw.driver, 'bzip2')
stopifnot(identical(bz, as.raw(c(
    0x42,0x5a,0x68,0x39,0x31,0x41,0x59,0x26,0x53,0x59,0xf1,0xa2,
    0xf7,0xf4,0x00,0x00,0xc7,0x88,0x00,0x7f,0xe0,0x20,0x00,0x50,
    0x80,0x18,0x05,0x2a,0x86,0x13,0x38,0x22,0xf0,0x45,0xe8,0x8b,
    0xe1,0x16,0x04,0x59,0x11,0x68,0x45,0xb1,0x17,0xe2,0x2e,0x08,
    0xba,0x2e,0xe4,0x8a,0x70,0xa1,0x21,0xe3,0x45,0xef,0xe8))))
xz <- memCompress(raw.driver, 'xz')
stopifnot(identical(xz, as.raw(c(
    0xfd,0x37,0x7a,0x58,0x5a,0x00,0x00,0x01,0x69,0x22,0xde,0x36,
    0x02,0x00,0x21,0x01,0x1c,0x00,0x00,0x00,0x10,0xcf,0x58,0xcc,
    0xe0,0x07,0xcf,0x00,0x1c,0x5d,0x00,0x18,0x8c,0x82,0xb6,0xc4,
    0x11,0x34,0x5c,0x4e,0xe1,0xdd,0x73,0xb3,0x3f,0x62,0x14,0x77,
    0xb7,0x5a,0x65,0x2b,0x05,0x70,0xb3,0x4b,0x45,0xde,0x00,0x00,
    0x9b,0x88,0xb9,0x10,0x00,0x01,0x34,0xd0,0x0f,0x00,0x00,0x00,
    0x69,0xfe,0x28,0x8d,0x3e,0x30,0x0d,0x8b,0x02,0x00,0x00,0x00,
    0x00,0x01,0x59,0x5a))))
stopifnot(identical(memCompress(raw.driver, 'none'), raw.driver))
for (codec in c('gzip', 'bzip2', 'xz', 'none')) {
    compressed <- memCompress(raw.driver, codec)
    stopifnot(identical(memDecompress(compressed, codec), raw.driver))
    stopifnot(identical(memDecompress(compressed, 'unknown'), raw.driver))
    stopifnot(identical(memDecompress(compressed, codec, asChar=TRUE), char))
}
hello <- charToRaw('hello')
stopifnot(identical(memCompress(hello, 'gzip'), as.raw(c(
    0x78,0x9c,0xcb,0x48,0xcd,0xc9,0xc9,0x07,0x00,0x06,0x2c,0x02,0x15))))
stopifnot(identical(memCompress(c('a', 'b'), 'none'), charToRaw('a\nb')))
err <- tryCatch(memCompress(1, 'gzip'), error=function(e) conditionMessage(e))
stopifnot(identical(err, "'from' must be raw or character"))
"##,
        )
        .expect("memCompress/memDecompress GNU oracle regression");
}

/// GNU's ls/objects closure behavior and missing-formal forwarding:
/// ls.str forwards its omitted name through ls without forcing it,
/// print.ls_str renders the frame's missing binding through the classed
/// getMissingError path, unsorted frame scans are newest-first, and the
/// variadic extreme treats NULL as integer(0). Package attachments expose
/// exports only, so registered non-exported S3 methods keep their GNU
/// visibility stars in methods()/.S3methods().
#[test]
fn ls_missing_forwarding_and_print_ls_str_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r##"
E <- environment((function(miss)function(){})())
E$i <- 2:4
E$o <- as.name('foobar')
E$cl <- expression(sin(x))[[1]]
x <- ls.str(E)
stopifnot(identical(as.character(x), c('cl','i','miss','o')))
stopifnot(identical(capture.output(print(x)), c(
    'cl :  language sin(x)',
    'i :  int [1:3] 2 3 4',
    'miss : <missing>',
    'o :  symbol foobar')))
stopifnot(identical(ls(E), c('cl','i','miss','o')))
stopifnot(identical(ls(envir=E, sorted=FALSE), c('cl','o','i','miss')))
stopifnot(identical(ls(envir=E, pattern='^i'), 'i'))
stopifnot(identical(ls, objects), !is.primitive(ls))
f <- function(x) missing(x)
g <- function(y) f(y)
stopifnot(identical(g(), TRUE))
e <- tryCatch(get('miss', envir=E), error=function(e)e)
stopifnot(inherits(e, 'getMissingError'), inherits(e, 'missingArgError'),
          identical(conditionMessage(e), 'argument "miss" is missing, with no default'))
e0 <- tryCatch((function(x)x)(), error=function(e)e)
stopifnot(inherits(e0, 'evalError'), inherits(e0, 'missingArgError'))
stopifnot(identical(typeof(max(1, NULL)), 'double'),
          identical(typeof(max(1L, NULL)), 'integer'),
          identical(typeof(sum(NULL)), 'integer'),
          identical(typeof(prod(NULL)), 'double'))
m1 <- methods(na.omit)
setClass('bla')
setMethod('na.omit', 'bla', function(object, ...) 'na.omit(<bla>)')
stopifnot(identical(m1, .S3methods('na.omit')))
stopifnot(!exists('na.omit.data.frame', envir=as.environment('package:stats'), inherits=FALSE))
"##,
        )
        .expect("ls missing-forwarding GNU oracle regression");
}

/// GNU regression cases around the compressed-file block:
/// weighted.mean accepts na.rm with weighted.mean.default's missingness
/// propagation, zero-column frames measure compact automatic row names
/// in complete.cases, and ls never enumerates unreachable empty names
/// produced from partially unnamed list environments.
#[test]
fn weighted_mean_zero_column_and_unnamed_environment_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r##"
stopifnot(identical(101.5, weighted.mean(c(101, 102, NA), na.rm=TRUE)))
stopifnot(identical(NA_real_, weighted.mean(c(101, 102, NA))))
stopifnot(identical(NA_real_, weighted.mean(c(1, 2), w=c(1, NA), na.rm=TRUE)))
stopifnot(identical(NaN, weighted.mean(0[0])))
stopifnot(identical(NaN, weighted.mean(rep(NA_real_, 2), na.rm=TRUE)))
cc <- complete.cases(data.frame(1:10)[-1])
stopifnot(identical(length(cc), 10L), all(cc), is.null(names(cc)))
stopifnot(identical(with(list(a=1, 2), ls()), 'a'))
"##,
        )
        .expect("weighted.mean/zero-column/unnamed environment oracle regression");
}

/// GNU's two-sample chisq.test builds the factor contingency table,
/// computes Pearson's statistic and df from the margins, preserves the
/// long-call data.name, and blanks an over-long row dimname exactly as
/// the PR-fixed oracle arranges.
#[test]
fn chisq_test_two_way_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r##"
x <- y <- rep(c(1000, 1001, 1002), each=5)
z <- eval(substitute(chisq.test(x,y), list(x=x)))
stopifnot(abs(as.numeric(z$statistic) - 30) < 1e-12)
stopifnot(abs(as.numeric(z$parameter) - 4) < 1e-12)
stopifnot(abs(z$p.value - 4.8944371280292126e-06) < 1e-12)
stopifnot(identical(z$method, "Pearson's Chi-squared test"))
stopifnot(identical(names(dimnames(z$observed)), c('', 'y')))
stopifnot(identical(as.numeric(rowSums(z$observed)), c(5,5,5)))
"##,
        )
        .expect("two-way chisq.test GNU oracle regression");
}

/// GNU's datetime diff path differences classed datetimes through
/// their subtraction methods, preserving NA cells rather than throwing
/// the modulo probe's missing truth value; mean.difftime forwards na.rm,
/// units conversion rescales exactly, and the cumulative scale vector in
/// units<-.difftime keeps its names exactly as do_cum arranges.
#[test]
fn datetime_diff_mean_units_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r##"
z <- as.POSIXct(c('1980-01-01','1980-02-01',NA,'1980-03-01','1980-04-01'), tz='UTC')
zz <- diff(z)
stopifnot(inherits(zz, 'difftime'))
stopifnot(identical(attr(zz,'units'), 'days'))
stopifnot(identical(as.numeric(zz), c(31, NA, NA, 31)))
mz <- mean(zz, na.rm=TRUE)
stopifnot(inherits(mz, 'difftime'), identical(attr(mz,'units'), 'days'), identical(as.numeric(mz), 31))
d <- as.Date(c('1980-01-01','1980-02-01',NA,'1980-03-01','1980-04-01'))
dd <- diff(d)
stopifnot(inherits(dd, 'difftime'), identical(attr(dd,'units'), 'days'), identical(as.numeric(dd), c(31, NA, NA, 31)))
dh <- diff(d, units='hours')
stopifnot(identical(attr(dh,'units'), 'hours'), identical(as.numeric(dh), c(744, NA, NA, 744)))
err <- tryCatch(diff(z, lag=0), error=function(e) conditionMessage(e))
stopifnot(identical(err, "'lag' and 'differences' must be integers >= 1"))
sc <- cumprod(c(secs=1,mins=60,hours=60,days=24,weeks=7))
stopifnot(identical(names(sc), c('secs','mins','hours','days','weeks')))
"##,
        )
        .expect("datetime diff/mean/units GNU oracle regression");
}

/// GNU's R-level quantile path preserves classed order statistics:
/// ordered factors answer factors for types 1/3, Dates answer Dates
/// rather than epoch-day numerics, and all nine numeric interpolation
/// types retain GNU's exact values including NA probability propagation.
#[test]
fn quantile_classed_and_numeric_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r##"
x <- c(9, 1, 4, 7, 2, 8, 3, 6, 5, 0)
pr <- c(0, 0.1, 0.25, 0.5, 0.75, 0.9, 1, NA)
expected <- list(
    c(0, 0, 2, 4, 7, 8, 9, NA),
    c(0.0, 0.5, 2.0, 4.5, 7.0, 8.5, 9.0, NA),
    c(0, 0, 1, 4, 7, 8, 9, NA),
    c(0.0, 0.0, 1.5, 4.0, 6.5, 8.0, 9.0, NA),
    c(0.0, 0.5, 2.0, 4.5, 7.0, 8.5, 9.0, NA),
    c(0.00, 0.10, 1.75, 4.50, 7.25, 8.90, 9.00, NA),
    c(0.00, 0.90, 2.25, 4.50, 6.75, 8.10, 9.00, NA),
    c(0, 11/30, 23/12, 4.5, 85/12, 8.633333333333333, 9, NA),
    c(0.0, 0.4, 1.9375, 4.5, 7.0625, 8.6, 9.0, NA)
)
for (tp in 1:9) {
    qs <- quantile(x, probs=pr, type=tp, names=FALSE)
    stopifnot(isTRUE(all.equal(as.numeric(qs), expected[[tp]], tolerance=1e-12)))
}
ll <- seq(as.Date('2000-1-7'), as.Date('1997-12-17'), by='-1 month')
q1 <- quantile(ll, type=1)
q3 <- quantile(ll, type=3)
stopifnot(inherits(q1, 'Date'), inherits(q3, 'Date'))
stopifnot(identical(unname(format(q1)), c('1998-01-07','1998-07-07','1999-01-07','1999-07-07','2000-01-07')))
stopifnot(identical(unname(format(q3)), c('1998-01-07','1998-06-07','1998-12-07','1999-07-07','2000-01-07')))
stopifnot(identical(names(q1), c('0%','25%','50%','75%','100%')))
xo <- ordered(1:11, labels=letters[1:11])
stopifnot(is.ordered(quantile(xo, type=1)), is.ordered(quantile(xo, type=3)))
err <- tryCatch(quantile(x, type=0), error=function(e) conditionMessage(e))
stopifnot(identical(err, "'type' must be an integer in 1..9"))
"##,
        )
        .expect("classed/numeric quantile GNU oracle regression");
}

/// GNU's asymptotic Wilcox confidence intervals invert the continuity-corrected
/// rank statistic through Brent's uniroot arrangement, giving identical
/// point estimates across alternatives exactly as the PR-fixed oracle.
#[test]
fn wilcox_asymptotic_and_uniroot_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r##"
alt <- eval(formals(stats:::wilcox.test.default)$alternative)
Z <- c(-2, 0, 1, 1, 2, 2, 3, 5, 5, 5, 7)
E1 <- sapply(alt, function(a.) wilcox.test(Z, conf.int=TRUE, alternative=a., exact=FALSE)$estimate)
stopifnot(identical(names(wilcox.test(Z, conf.int=TRUE, exact=FALSE)$estimate), '(pseudo)median'))
stopifnot(max(abs(E1 - 2.500088)) < 1e-4)
X <- c(6.5, 6.8, 7.1, 7.3, 10.2)
Y <- c(5.8, 5.8, 5.9, 6, 6, 6, 6.3, 6.3, 6.4, 6.5, 6.5)
E2 <- sapply(alt, function(a.) wilcox.test(X,Y, conf.int=TRUE, alternative=a., exact=FALSE)$estimate)
stopifnot(identical(names(wilcox.test(X,Y, conf.int=TRUE, exact=FALSE)$estimate), 'difference in location'))
stopifnot(max(abs(E2 - 0.9000572)) < 1e-4)
w <- wilcox.test(Z, conf.int=TRUE, exact=FALSE)
stopifnot(abs(w$p.value - 0.015789428614746) < 1e-12)
stopifnot(abs(w$conf.int[1] - 0.999983358339658) < 1e-8)
stopifnot(abs(w$conf.int[2] - 4.999959448117009) < 1e-8)
u <- uniroot(function(x) x^2 - 2, c(0,2))
stopifnot(abs(u$root - sqrt(2)) < 1e-4)
stopifnot(u$iter == 6, is.na(u$init.it), abs(u$estim.prec - 6.103516e-05) < 1e-8)
"##,
        )
        .expect("asymptotic wilcox/uniroot GNU oracle regression");
}

/// GNU's exact two-sample Smirnov probabilities use the path-counting
/// recursions after rounding the statistic onto the 1/(m*n) grid;
/// utf8 conversion propagates scalar NA inputs exactly.
#[test]
fn exact_smirnov_and_utf8_na_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r##"
ks5 <- ks.test(1:5, c(2.5,4.5))
stopifnot(all.equal(20/21, ks5$p.value, tol=1e-15))
stopifnot(abs(ks.test(1:5, c(2.5,4.5), alternative='greater')$p.value - 0.571428571428571) < 1e-12)
stopifnot(abs(ks.test(c(1,2), c(3,4))$p.value - 1/3) < 1e-12)
stopifnot(identical(utf8ToInt(NA_character_), NA_integer_))
stopifnot(identical(intToUtf8(NA_integer_), NA_character_))
stopifnot(identical(intToUtf8(NA_integer_, multiple=TRUE), NA_character_))
"##,
        )
        .expect("exact smirnov/utf8 GNU oracle regression");
}

/// GNU matrix multiplication promotes a dimensionless operand in whichever
/// orientation is conformable against a matrix, while det's zero-column
/// shortcut only applies when a finite zero was actually present.
#[test]
fn matrix_vector_promotion_and_det_na_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r##"
u <- 1:3 ; v <- 1:5
U <- as.matrix(u)
stopifnot(identical(tcrossprod(u,v), tcrossprod(U,v)))
stopifnot(identical(tcrossprod(u,v), u %*% t(v)))
stopifnot(identical(tcrossprod(v,u), tcrossprod(v,U)))
stopifnot(identical(tcrossprod(v,u), v %*% t(u)))
m <- matrix(c(0, NA, 0, NA, NA, 0, 0, 0, 1), 3,3)
m0 <- rbind(0, cbind(0, m))
stopifnot(identical(c(det.m=det(m), det.m0=det(m0)), c(det.m=0, det.m0=0)))
stopifnot(is.na(det(matrix(c(1,NA,0,1),2))))
"##,
        )
        .expect("matrix-vector promotion/det GNU oracle regression");
}

/// Round-20 reg-tests-1b cases: the resident GNU splines package loads
/// through its NAMESPACE, NextMethod preserves named optional arguments,
/// model.frame drops unused factor levels, and expression replacement
/// preserves EXPRSXP type.
#[test]
fn splines_nextmethod_modelframe_expression_regression() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r##"
h <- function(object, x, nseg=50, deriv=0, ...) UseMethod("h")
h.a <- function(object, x, nseg=50, deriv=0, ...) NextMethod("h")
h.b <- function(object, x, nseg=50, deriv=0, ...) deriv
stopifnot(identical(h(structure(1,class=c("a","b")),2,deriv=3), 3))

f <- factor(c(NA, 1, 2), levels = 1:3, labels = 1:3)
mf <- model.frame(~ f, na.action = na.pass, drop.unused.levels = TRUE)
stopifnot(identical(mf$f, f[,drop=TRUE]))

x1 <- x2 <- x3 <- expression(a = pi, b = pi^2)
x1["b"] <- expression(pi^3)
stopifnot(is.expression(x1))
x1["a"] <- NULL
stopifnot(is.expression(x1))
x2[["b"]] <- quote(pi^3)
stopifnot(is.expression(x2))
x2[["a"]] <- NULL
stopifnot(is.expression(x2))
x3$a <- NULL
stopifnot(is.expression(x3))

stopifnot(require(splines))
d1 <- c(616.1, 570.1, 523.7, 477.3, 431.3, 386.2, 342.4, 300.4, 260.4,
        222.7, 187.8, 155.7, 126.7, 100.8,  78.1,  58.6,  42.2,  28.7,
         18.1,  10.2)
r1 <- c(104.4, 110  , 115.5, 121,   126.6, 132.1, 137.7, 143.2, 148.8,
        154.3, 159.9, 165.4, 170.9, 176.5, 182,   187.6, 193.1, 198.7,
        204.2, 209.8)
sp1 <- interpSpline(r1,d1)
psp1 <- predict(sp1)
bsp1 <- backSpline(sp1)
dy <- diff(predict(bsp1, .5 + 18:30)$y)
stopifnot(-.9 < dy, dy < -.35)
stopifnot(identical(sprintf('%a', dy), c(
'-0x1.2cea3d280d3p-1', '-0x1.202083f625cp-1', '-0x1.1356cac43e6p-1',
'-0x1.068d119256ep-1', '-0x1.f386b0c0dfp-2', '-0x1.d9f33e5d102p-2',
'-0x1.c05fcbf9414p-2', '-0x1.a6cc5995726p-2', '-0x1.8d38e731a38p-2',
'-0x1.73a574cdd4ap-2', '-0x1.be9c99f2944p-1', '-0x1.d3e3b8d92c6p-2')))
detach("package:splines")
"##,
        )
        .expect("splines/model.frame/expression GNU regression");
}

#[test]
fn multivariate_acf_and_ccf_print_gnus_lag_lattice() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"
set.seed(99)
z <- matrix(rnorm(50),,2); z[6,] <- NA; z <- ts(z)
acf(z, na.action=na.pass, plot = FALSE)
ccf(z[,1], z[,2], na.action=na.pass, plot=FALSE)
"#,
        )
        .expect("multivariate acf/ccf regression");
    assert_eq!(
        output,
        "\nAutocorrelations of series ‘z’, by lag\n\n, , Series 1\n\n Series 1     Series 2    \n  1.000 (  0) -0.137 (  0)\n  0.266 (  1) -0.001 ( -1)\n -0.278 (  2)  0.156 ( -2)\n  0.031 (  3)  0.383 ( -3)\n  0.238 (  4)  0.223 ( -4)\n -0.072 (  5)  0.294 ( -5)\n -0.307 (  6)  0.030 ( -6)\n -0.213 (  7)  0.057 ( -7)\n  0.077 (  8)  0.008 ( -8)\n  0.077 (  9) -0.290 ( -9)\n -0.090 ( 10) -0.152 (-10)\n\n, , Series 2\n\n Series 1     Series 2    \n -0.137 (  0)  1.000 (  0)\n -0.050 (  1)  0.129 (  1)\n -0.439 (  2)  0.040 (  2)\n -0.034 (  3) -0.137 (  3)\n  0.192 (  4) -0.100 (  4)\n  0.076 (  5) -0.380 (  5)\n -0.003 (  6)  0.038 (  6)\n  0.194 (  7)  0.054 (  7)\n -0.005 (  8) -0.009 (  8)\n -0.350 (  9)  0.082 (  9)\n -0.168 ( 10)  0.088 ( 10)\n\n\nAutocorrelations of series ‘X’, by lag\n\n   -10     -9     -8     -7     -6     -5     -4     -3     -2     -1      0 \n-0.152 -0.290  0.008  0.057  0.030  0.294  0.223  0.383  0.156 -0.001 -0.137 \n     1      2      3      4      5      6      7      8      9     10 \n-0.050 -0.439 -0.034  0.192  0.076 -0.003  0.194 -0.005 -0.350 -0.168 \n",
        "multivariate acf/ccf byte lattice changed: {output:?}"
    );
}

#[test]
fn finalizer_warnings_flush_after_finalizer_output_and_main_warnings() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script("fin <- function(x) { cat('fin\\n'); warning('wfin') }")
        .expect("finalizer definition");
    queue_dead_key_finalizer(&mut session, "fin");

    let output = session
        .eval_script("{ cat('statement\\n'); warning('wmain') }")
        .expect("statement");
    let statement = output.find("statement\n").expect("statement output");
    let main_warning = output.find("wmain").expect("main warning");
    let finalizer_output = output.find("fin\n").expect("finalizer output");
    let finalizer_warning = output.find("wfin").expect("finalizer warning");
    assert!(
        statement < main_warning
            && main_warning < finalizer_output
            && finalizer_output < finalizer_warning,
        "unexpected ordering: {output:?}"
    );
}
