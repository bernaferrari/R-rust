use super::*;

/// GNU's numbered device table exactly as devices.c arranges it:
/// devices occupy the lowest free slot above the null device,
/// dev.off() returns the new current device as a driver-named
/// integer — visibly, so a top-level call auto-prints — invalid
/// numbers close nothing silently, and dev.set/dev.list/dev.next/
/// dev.prev scan the open slots with GNU's wrap discipline.
/// Evidence: oracle bac583951b probe_dev*.R under LC_ALL=C.
#[test]
fn numbered_device_table_close_select_scan_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let dir = std::env::temp_dir();
    let path = |name: &str| dir.join(name).display().to_string();
    let script = format!(
        r#"
pdf("{a}")
pdf("{b}")
stopifnot(identical(as.integer(dev.cur()), 3L))
stopifnot(identical(names(dev.cur()), "pdf"))
x <- dev.off()
stopifnot(identical(as.integer(x), 2L), identical(names(x), "pdf"))
stopifnot(identical(as.integer(dev.cur()), 2L))
y <- dev.off()
stopifnot(identical(as.integer(y), 1L), identical(names(y), "null device"))
stopifnot(inherits(try(dev.off(), silent = TRUE), "try-error"))
err <- tryCatch(dev.off(), error = function(e) conditionMessage(e))
stopifnot(identical(err, "cannot shut down device 1 (the null device)"))

pdf("{a}")
pdf("{b}")
pdf("{c}")
z <- dev.off(99)
stopifnot(identical(as.integer(z), 4L))
stopifnot(identical(as.integer(dev.list()), c(2L, 3L, 4L)))
stopifnot(identical(names(dev.list()), c("pdf", "pdf", "pdf")))
dev.set(2L)
w <- dev.off()
stopifnot(identical(as.integer(w), 3L), identical(names(w), "pdf"))
stopifnot(identical(as.integer(dev.list()), c(3L, 4L)))
stopifnot(identical(as.integer(dev.next()), 4L))
stopifnot(identical(as.integer(dev.prev()), 4L))
stopifnot(identical(as.integer(dev.next(99L)), 3L))
dev.off()
dev.off()
stopifnot(is.null(dev.list()))
stopifnot(identical(as.integer(dev.cur()), 1L))
"#,
        a = path("rport-devtest-a.pdf"),
        b = path("rport-devtest-b.pdf"),
        c = path("rport-devtest-c.pdf"),
    );
    session
        .eval_script(&script)
        .expect("numbered device table regression");
    for name in [
        "rport-devtest-a.pdf",
        "rport-devtest-b.pdf",
        "rport-devtest-c.pdf",
    ] {
        let _ = std::fs::remove_file(dir.join(name));
    }
}

/// duplicated's incomparables handling excludes every matching value
/// rather than treating the argument as a duplicate predicate.
#[test]
fn duplicated_incomparables_regression() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
stopifnot(identical(duplicated(rep("a", 3), "a"), rep(FALSE, 3)))
stopifnot(identical(duplicated(c("a", "b", "a"), incomparables = "a"), rep(FALSE, 3)))
stopifnot(identical(duplicated(c(1, 2, 1), incomparables = 1), rep(FALSE, 3)))
stopifnot(identical(duplicated(c(1, 2, 1)), c(FALSE, FALSE, TRUE)))
"#,
        )
        .expect("duplicated incomparables regression");
}

/// GNU's default nls behavior: numericDeriv uses sqrt(machine-epsilon)
/// forward differences, LINPACK QR supplies increments, step-halving
/// follows C_nls_iter, and weights scale both residuals and gradient.
#[test]
fn nls_weighted_gauss_newton_trace_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let (last, weighted_last) = if SEPARATE_BLAS {
        (
            "13186.62    (1.19e-06): par = (0.4114651 72.89227 182.2622)",
            "1318.666    (6.86e-07): par = (0.4110158 72.95626 182.2772)",
        )
    } else {
        (
            "13186.62    (1.18e-06): par = (0.4114651 72.89226 182.2622)",
            "1318.666    (7.27e-07): par = (0.4110158 72.95626 182.2772)",
        )
    };
    let script = format!(
        r#"
Data <- data.frame(x=c(1,1,1,1,1,2,2,3,3,3,3,3,3,4,4,4,5,5,5,5,6,6,6,6,6,6,
                   7,7,7,7,7,7,7,7,7,8,8,8, 8,8,8,8,8,8,8,9,9,9,9,9,11,12),
                   y=c(73,73,70,74,75,115,105,107,124,107,116,125,102,144,178,
                   149,177,124,157,128, 169,165,186,152,181,139,173,151,138,
                   181,152,188,173,196,180,171,188,174,198, 172, 176,162,188,
                   182,182,141,191,190,159,170,163,197),
                   weight=c(1, rep(0.1, 51)))
G.st <- c(k=0.005, g1=50, g2=550)
Ta <- min(Data$x)
Tb <- max(Data$x)
out <- capture.output(fit <- nls(y~((g1)*exp((log(g2/g1))*(1-exp(-k*(x-Ta)))
                /(1-exp(-k*(Tb-Ta))))), data=Data, start=G.st, trace=TRUE))
stopifnot(identical(out[1], "347023.0    (4.36e+00): par = (0.005 50 550)"))
stopifnot(identical(out[2], "78907.68    (2.04e+00): par = (-0.02991565 93.57375 171.0867)"))
stopifnot(identical(out[8], "{last}"))
stopifnot(identical(fit$convInfo$finIter, 7L))
wout <- capture.output(wfit <- nls(y ~ ((g1)*exp((log(g2/g1))*(1-exp(-k*(x-Ta)))/(1-exp(-k*(Tb-Ta))))),
    data = Data, start = G.st, trace = TRUE, weights = weight))
stopifnot(identical(wout[1], "35178.40    (4.10e+00): par = (0.005 50 550)"))
stopifnot(identical(wout[8], "{weighted_last}"))
stopifnot(identical(wfit$convInfo$finIter, 7L), !is.null(wfit$weights))
"#
    );
    session
        .eval_script(&script)
        .expect("nls weighted Gauss-Newton regression");
}

/// Data-frame bracket indexing follows GNU's exact-match, NA-row-name,
/// and single-margin column-selection rules; Date sequences generated
/// with length.out retain their class; Shapiro's n=3 p-value clamps
/// rounding residue exactly as swilk.
#[test]
fn dataframe_indexing_date_sequence_and_shapiro_boundaries_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
dd <- data.frame(ii = 1:10, xx = pi * -3:6)
t1 <- try(dd[, "x"], silent = TRUE)
t2 <- try(dd[, "C"], silent = TRUE)
stopifnot(inherits(t1, "try-error"), inherits(t2, "try-error"))
stopifnot(identical(dd$x, dd[, "xx"]))

x <- data.frame(x = 1:3, y = 2:4, row.names = c("a", "b", "NA"))
y <- x[c(2:3, NA), ]
y.ok <- data.frame(x = c(2:3, NA), y = c(3:4, NA), row.names = c("b", "NA", "NA.1"))
stopifnot(identical(y, y.ok))

df3 <- data.frame(a = 0:10, b = 10:20, c = 20:30)
names(df3) <- c("A", "B", NA)
stopifnot(identical(df3[-2], df3[, -2]))
stopifnot(identical(df3[c(TRUE, FALSE, TRUE)], df3[, c(TRUE, FALSE, TRUE)]))
stopifnot(identical(names(df3[-2]), c("A", NA)))

today <- structure(20791, class = "Date")
ds <- seq(from = today, by = 1, length = 4)
stopifnot(inherits(ds, "Date"), identical(as.numeric(ds), c(20791, 20792, 20793, 20794)))
stopifnot(identical(shapiro.test(c(0, 0, 1))$p.value, 0))
"#;
    session
        .eval_script(script)
        .expect("data-frame indexing/date/shapiro regression");
}

/// GNU's factor NA-level rules exactly: explicit NA is a level whose
/// placeholder compares equal to itself in Ops.factor, while genuine
/// missing codes still poison equality; derived levels resolve through
/// GNU's Scollate — the UTF-8 locale families' alphabetic collation
/// places string "NA" after lowercase letters exactly as the pinned
/// oracle answers in LC_ALL=en_US.UTF-8.
#[test]
fn factor_na_level_equality_and_locale_level_order_regression() {
    let mut session = Session::try_new().expect("initialize session");
    // Collation order is locale-sensitive exactly as GNU's; pin
    // the en_US.UTF-8 oracle evidence explicitly instead of depending
    // on whichever locale the test process inherited.
    session.heap.io.locale_collate = "en_US.UTF-8".to_owned();
    let script = r#"
f1 <- factor(c(1, 2, NA), levels = 1:2)
f2 <- factor(c(1, 2, NA), exclude = NULL)
stopifnot(identical(as.integer(f2), c(1L, 2L, 3L)))
stopifnot(identical(levels(f2), c("1", "2", NA)))
stopifnot(identical(f2 == f2, c(TRUE, TRUE, TRUE)))
stopifnot(identical(f2 != f2, c(FALSE, FALSE, FALSE)))
stopifnot(identical(f1 == f1, c(TRUE, TRUE, NA)))
stopifnot(identical(f2 == "NA", c(FALSE, FALSE, FALSE)))
stopifnot(identical("2" == f2, c(FALSE, TRUE, FALSE)))

input <- c(letters[c(1:3, 3:1)], "NA", "d", "d", NA)
f <- factor(input, exclude = NULL)
stopifnot(identical(levels(f), c("a", "b", "c", "d", "NA", NA)))
stopifnot(identical(as.integer(f), c(1L, 2L, 3L, 3L, 2L, 1L, 5L, 4L, 4L, 6L)))
stopifnot(identical(sort(c("a", "NA", "b", "B", "z", "Z")),
    c("a", "b", "B", "NA", "z", "Z")))
stopifnot(identical("a" < "NA", TRUE), identical("A" < "a", FALSE))
stopifnot(identical(order(c("a", "NA", "b", "B")), c(1L, 3L, 4L, 2L)))
stopifnot(identical(xtfrm(c("b", "NA", "a")), c(2L, 3L, 1L)))
"#;
    session
        .eval_script(script)
        .expect("factor NA-level regression");
}

/// The pinned oracle in LC_ALL=C answers every collation question in
/// unsigned byte order exactly: string "NA" precedes lowercase letters
/// in factor level derivation, sort/order/xtfrm and the character
/// relational operators, while ==/!= stay byte-exact regardless.
/// Evidence: oracle bac583951b probe_exact.R under LC_ALL=C.
#[test]
fn c_locale_collation_is_unsigned_byte_order_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let mut sibling = Session::try_new().expect("initialize session");
    session.heap.io.locale_collate = "en_US.UTF-8".to_owned();
    sibling.heap.io.locale_collate = session.heap.io.locale_collate.clone();
    let script = r#"
invisible(Sys.setlocale("LC_COLLATE","C"))
stopifnot(identical(Sys.getlocale("LC_COLLATE"),"C"))
input <- c(letters[c(1:3, 3:1)], "NA", "d", "d", NA)
f <- factor(input, exclude = NULL)
stopifnot(identical(levels(f), c("NA", "a", "b", "c", "d", NA)))
stopifnot(identical(as.integer(f), c(2L, 3L, 4L, 4L, 3L, 2L, 1L, 5L, 5L, 6L)))
stopifnot(identical(sort(c("a", "NA", "b", "B", "z", "Z")),
    c("B", "NA", "Z", "a", "b", "z")))
stopifnot(identical("a" < "NA", FALSE), identical("A" < "a", TRUE))
stopifnot(identical("a" > "b", FALSE), identical("b" < "a", FALSE))
stopifnot(identical(order(c("a", "NA", "b", "B")), c(4L, 2L, 1L, 3L)))
stopifnot(identical(xtfrm(c("b", "NA", "a")), c(3L, 1L, 2L)))
stopifnot(identical("a" == "a", TRUE), identical("NA" == "a", FALSE))
"#;
    session
        .eval_script(script)
        .expect("C-locale collation regression");
    assert_eq!(sibling.heap.io.locale_collate, "en_US.UTF-8");
    session
        .eval_script(r#"invisible(Sys.setlocale("LC_COLLATE",""))"#)
        .unwrap();
    assert_eq!(
        session.heap.io.locale_collate,
        r_core::locale::initial_collate_locale()
    );
}

#[test]
fn math_group_preserves_gnu_attribute_chains() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
x <- ts(1:12, frequency = 12)
for (z in list(log10(x), sin(x), sign(x), round(x, 1), signif(x, 2))) {
    stopifnot(inherits(z, "ts"), identical(frequency(z), 12))
}
y <- structure(1:3, foo = "bar", names = c("a", "b", "c"))
for (z in list(abs(y), round(y), atan2(y, 2), beta(y, c(2, 3, 4)))) {
    stopifnot(identical(attr(z, "foo"), "bar"), identical(names(z), c("a", "b", "c")))
}
stopifnot(inherits(try(sign(1+1i), silent = TRUE), "try-error"))
stopifnot(inherits(try(sign("x"), silent = TRUE), "try-error"))
"#;
    session
        .eval_script(script)
        .expect("Math group attribute regression");
}

#[test]
fn tanpi_half_integer_nan_lattice_matches_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
stopifnot(identical(tanpi(c(0, 1, -1, 0.25, -0.25)), c(0, 0, 0, 1, -1)))
stopifnot(identical(1 / tanpi(-0), Inf))
stopifnot(all(is.nan(tanpi(c(0.5, -0.5, 10.5, -10.5,
    123456789.5, -123456789.5, Inf, -Inf)))))
nanout <- tanpi(NaN)
naout <- tanpi(NA_real_)
stopifnot(is.nan(nanout), is.na(nanout), !is.nan(naout), is.na(naout))
stopifnot(is.nan(sqrt(NaN)), !is.nan(sqrt(NA_real_)))
"#;
    session
        .eval_script(script)
        .expect("tanpi half-integer NaN lattice regression");
}

#[test]
fn stats_fft_filter_native_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
cf <- get("C_fft", asNamespace("stats"))
i <- 0:15
z <- complex(real = (i %% 7) * .25 - .5, imaginary = (i %% 5) * .125 + .375)
y <- .Call(cf, z, FALSE)
stopifnot(identical(sprintf("%.17e", Re(y)[1:4]),
    c("2.75000000000000000e+00", "-1.48914558533432340e+00",
      "-4.49632034355964194e+00", "5.81399006909864791e-01")))
stopifnot(identical(sprintf("%.17e", Im(y)[1:4]),
    c("9.75000000000000000e+00", "-2.51907818394777050e-01",
      "2.28553390593273675e-01", "-2.49682901769941301e+00")))
yi <- .Call(cf, z, TRUE)
stopifnot(identical(sprintf("%.17e", Re(yi)[1:3]),
    c("2.75000000000000000e+00", "-1.48572814881859228e+00",
      "-4.45342712474618985e+00")))
xn <- 1:8
names(xn) <- letters[1:8]
stopifnot(identical(names(.Call(cf, xn, FALSE)), letters[1:8]))
cm <- get("C_mvfft", asNamespace("stats"))
mv <- .Call(cm, matrix(1:12 + 0i, 3), FALSE)
stopifnot(identical(sprintf("%.17e", Im(mv)[1:3]),
    c("0.00000000000000000e+00", "8.66025403784438597e-01",
      "-8.66025403784438597e-01")))
cn <- get("C_nextn", asNamespace("stats"))
stopifnot(identical(.Call(cn, c(11L, 12L, 1L), c(2L, 3L, 5L)), c(12L, 12L, 1L)))
cc <- get("C_cfilter", asNamespace("stats"))
cfout <- .Call(cc, as.numeric(1:6), c(.5, .25), 2L, FALSE)
stopifnot(identical(sprintf("%.17e", cfout[1:5]),
    c("1.25000000000000000e+00", "2.00000000000000000e+00",
      "2.75000000000000000e+00", "3.50000000000000000e+00",
      "4.25000000000000000e+00")))
stopifnot(is.na(cfout[6]))
rr <- get("C_rfilter", asNamespace("stats"))
out <- c(.2, .1, double(5))
rfout <- .Call(rr, as.numeric(1:5), c(.5), out)
stopifnot(identical(rfout, out))
stopifnot(identical(sprintf("%.17e", out[1:4]),
    c("2.00000000000000011e-01", "1.10000000000000009e+00",
      "2.54999999999999982e+00", "4.27500000000000036e+00")))
## The consuming public lattice rides the same registrations exactly.
stopifnot(identical(sprintf("%.17e", convolve(1:4, c(1, 2), type = "open")),
    c("2.00000000000000044e+00", "4.99999999999999822e+00",
      "8.00000000000000000e+00", "1.10000000000000000e+01",
      "4.00000000000000178e+00")))
x <- ts(1:8, start = 2000, frequency = 4)
fc <- filter(x, c(.5, .25))
stopifnot(identical(class(fc), "ts"), identical(as.numeric(tsp(fc)), c(2000, 2001.75, 4)))
stopifnot(identical(sprintf("%.17e", as.numeric(fc)[1:5]),
    c("1.25000000000000000e+00", "2.00000000000000000e+00",
      "2.75000000000000000e+00", "3.50000000000000000e+00",
      "4.25000000000000000e+00")))
fr <- filter(x, c(.5), method = "recursive")
stopifnot(identical(sprintf("%.17e", as.numeric(fr)[1:4]),
    c("1.00000000000000000e+00", "2.50000000000000000e+00",
      "4.25000000000000000e+00", "6.12500000000000000e+00")))
xm <- ts(matrix(1:12, 4), start = 2000, frequency = 4)
fm <- filter(xm, c(.5), method = "recursive")
stopifnot(identical(class(fm), c("mts", "ts")), identical(dim(fm), c(4L, 3L)))
"#;
    session
        .eval_script(script)
        .expect("stats fft filter native oracle regression");
}

#[test]
fn closure_environment_printing_matches_gnu_lattice() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
out <- capture.output(print(local(function(x) x)))
stopifnot(identical(out[1:2], c('function (x) ', 'x')))
stopifnot(grepl('^<environment: 0x[0-9a-f]+>$', out[3]))
global.fun <- function(x) x
out <- capture.output(print(global.fun))
stopifnot(!any(grepl('^<environment:', out)))
ns.fun <- function(x) x
environment(ns.fun) <- asNamespace('stats')
out <- capture.output(print(ns.fun))
stopifnot(identical(out[length(out)], '<environment: namespace:stats>'))
pkg.fun <- function(x) x
environment(pkg.fun) <- as.environment('package:stats')
out <- capture.output(print(pkg.fun))
stopifnot(identical(out[length(out)], '<environment: package:stats>'))
base.fun <- function(x) x
environment(base.fun) <- baseenv()
out <- capture.output(print(base.fun))
stopifnot(identical(out[length(out)], '<environment: base>'))
txt <- 'sfun <- function(x)\n{\n    # inside comment\n    x +\n        1\n}\n'
local({
    eval(parse(text = txt, keep.source = TRUE), envir = environment())
    out <- capture.output(print.default(sfun))
    stopifnot(identical(out[1], 'function(x)'))
    stopifnot(any(out == '    # inside comment'))
    stopifnot(grepl('^<environment: 0x[0-9a-f]+>$', out[length(out)]))
})
"#;
    session
        .eval_script(script)
        .expect("closure environment printing regression");
}

#[test]
fn print_ts_dispatch_and_calendar_layout_match_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
stopifnot(!is.primitive(print))
q <- capture.output(print(ts(1:10, start = c(1959, 2), frequency = 4)))
stopifnot(identical(q, c(
'     Qtr1 Qtr2 Qtr3 Qtr4',
'1959         1    2    3',
'1960    4    5    6    7',
'1961    8    9   10     '
)))
short <- capture.output(print(ts(1:3, start = c(1959, 2), frequency = 4)))
stopifnot(identical(short, c(
'     Qtr2 Qtr3 Qtr4',
'1959    1    2    3'
)))
monthly <- capture.output(print(ts(1:8, start = c(1959, 3), frequency = 12)))
stopifnot(identical(monthly, c(
'     Mar Apr May Jun Jul Aug Sep Oct',
'1959   1   2   3   4   5   6   7   8'
)))
plain <- capture.output(print(ts(1:10, start = c(1959, 2), frequency = 4), calendar = FALSE))
stopifnot(identical(plain, c(
'Time Series:',
'Start = c(1959, 2) ',
'End = c(1961, 3) ',
'Frequency = 4 ',
' [1]  1  2  3  4  5  6  7  8  9 10'
)))
annual <- capture.output(print(ts(1:5, start = 2001, frequency = 1)))
stopifnot(identical(annual, c(
'Time Series:',
'Start = 2001 ',
'End = 2005 ',
'Frequency = 1 ',
'[1] 1 2 3 4 5'
)))
m <- ts(matrix(1:12, ncol = 2), start = c(1959, 2), frequency = 4)
stopifnot(identical(class(m), c('mts', 'ts', 'matrix', 'array')))
stopifnot(identical(colnames(m), c('Series 1', 'Series 2')))
mm <- capture.output(print(m))
stopifnot(identical(mm, c(
'        Series 1 Series 2',
'1959 Q2        1        7',
'1959 Q3        2        8',
'1959 Q4        3        9',
'1960 Q1        4       10',
'1960 Q2        5       11',
'1960 Q3        6       12'
)))
print.foo <- function(x, ...) cat('foo method\n')
stopifnot(identical(capture.output(print(structure(1, class = 'foo'))), 'foo method'))
stopifnot(identical(capture.output(ts(1:3, start = c(1959, 2), frequency = 4)), short))
print.ts <- 42
stopifnot(identical(capture.output(print(ts(1:3, start = c(1959, 2), frequency = 4))), short))
rm(print.ts)
print <- function(x, ...) cat('hijack\n')
stopifnot(inherits(try(.Primitive('print'), silent = TRUE), 'try-error'))
stopifnot(identical(capture.output(ts(1:3, start = c(1959, 2), frequency = 4)), short))
"#;
    session
        .eval_script(script)
        .expect("print.ts dispatch regression");

    let autoprint = session
        .eval_script("ts(1:3, start = c(1959, 2), frequency = 4)\n")
        .expect("ts autoprint");
    assert_eq!(
        autoprint, "     Qtr2 Qtr3 Qtr4\n1959    1    2    3\n",
        "autoprint did not dispatch through print.ts: {autoprint:?}"
    );
}

#[test]
fn condition_objects_print_through_gnus_rlevel_condition_method() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"print(simpleError("boom"))
print(simpleError("boom", quote(foo(x))))
print(simpleWarning("warn", quote(foo(x))))
print(simpleMessage("msg"))
print(errorCondition("oops", class="myerr", extra=42, call=quote(foo(x))))
print(structure(list(message="nested", call=quote(g(1))), class=c("aaa","simpleError","error","condition")))
x <- simpleError("boom", quote(foo(x))); attr(x, "extraattr") <- 1:3; print(x)
print(structure(list(message=c("a","b"), call=NULL), class=c("simpleError","error","condition")))
print(structure(list(message="m", call="foo(x)"), class=c("simpleError","error","condition")))
r <- try(stop("x"), silent=TRUE); print(r)
conditionMessage.myerr <- function(c) paste0("OVERRIDE:", c$message)
print(structure(list(message="oops", call=NULL), class=c("myerr","error","condition")))
conditionCall.myerr2 <- function(c) quote(customcall(1))
print(structure(list(message="oops", call=NULL), class=c("myerr2","error","condition")))
cat(as.character(simpleError("boom", quote(foo(x)))))
cat("exists:", exists("print.condition"), exists("print.warning"), exists("print.message"), "\n")
tab <- get(".__S3MethodsTable__.", asNamespace("base"), inherits=FALSE)
cat("primitive:", is.primitive(conditionMessage), is.primitive(conditionCall), "\n")
cat("table:", exists("print.condition", tab, inherits=FALSE), exists("print.warning", tab, inherits=FALSE), "\n")
"#,
        )
        .expect("condition print lattice");
    let expected = concat!(
        "<simpleError: boom>\n",
        "<simpleError in foo(x): boom>\n",
        "<simpleWarning in foo(x): warn>\n",
        "<simpleMessage: msg>\n",
        "<myerr in foo(x): oops>\n",
        "<aaa in g(1): nested>\n",
        "<simpleError in foo(x): boom>\n",
        "<simpleError: ab>\n",
        "<simpleError in \"foo(x)\": m>\n",
        "[1] \"Error in try(stop(\\\"x\\\"), silent = TRUE) : x\\n\"\n",
        "attr(,\"class\")\n",
        "[1] \"try-error\"\n",
        "attr(,\"condition\")\n",
        "<simpleError in doTryCatch(return(expr), name, parentenv, handler): x>\n",
        "<myerr: OVERRIDE:oops>\n",
        "<myerr2 in customcall(1): oops>\n",
        "Error in foo(x): boom\n",
        "exists: TRUE FALSE FALSE \n",
        "primitive: FALSE FALSE \n",
        "table: TRUE FALSE \n",
    );
    assert_eq!(output, expected);
}

#[test]
fn canonical_environments_do_not_print_synthetic_name_attributes() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"print(.GlobalEnv)
print(attributes(.GlobalEnv))
print(environmentName(.GlobalEnv))
print(asNamespace("stats"))
print(attributes(asNamespace("stats")))
print(environmentName(asNamespace("stats")))
attr(.GlobalEnv, "name") <- "userglobal"
print(.GlobalEnv)
print(environmentName(.GlobalEnv))
"#,
        )
        .expect("environment name lattice");
    let expected = concat!(
        "<environment: R_GlobalEnv>\n",
        "NULL\n",
        "[1] \"R_GlobalEnv\"\n",
        "<environment: namespace:stats>\n",
        "NULL\n",
        "[1] \"stats\"\n",
        "<environment: R_GlobalEnv>\n",
        "attr(,\"name\")\n",
        "[1] \"userglobal\"\n",
        "[1] \"R_GlobalEnv\"\n",
    );
    assert_eq!(output, expected);
}

#[test]
fn eval_full_preserves_stdout_before_an_uncaught_error() {
    let mut session = Session::try_new().expect("initialize session");
    let full = session.eval_full("cat(\"before\\n\")\nprint(2)\nstop(\"boom\")\n");
    assert_eq!(full.stdout, "before\n[1] 2\n");
    assert_eq!(full.stderr, "Error: boom\n");
    assert_eq!(full.output, "before\n[1] 2\nError: boom\n");
    assert!(full.error.is_some());
}

/// GNU options.c validates catch.script.errors through check_TRUE_FALSE,
/// and main.c's non-interactive top-level gate continues the script when
/// the option is TRUE instead of halting at the first uncaught error.
#[test]
fn catch_script_errors_validates_and_continues_top_level_script() {
    let mut session = Session::try_new().expect("initialize session");
    let full = session.eval_full("options(catch.script.errors = NA)\n");
    assert!(full.error.is_some());
    assert!(
        full.stderr
            .contains("invalid value for 'catch.script.errors'"),
        "{}",
        full.stderr
    );

    let mut session = Session::try_new().expect("initialize session");
    let full = session.eval_full(
        "options(catch.script.errors = TRUE)\nstop(\"caught at top level\")\nprint(2)\n",
    );
    assert_eq!(full.stdout, "[1] 2\n");
    assert_eq!(full.stderr, "Error: caught at top level\n");
    assert_eq!(full.output, "Error: caught at top level\n[1] 2\n");
    assert!(full.error.is_none());
}

/// GNU's warning default-action behavior exactly: warn=0 defers with
/// PrintWarnings' trailing blank on unattributed messages, warn=1 prints
/// immediately through the `Warning in <call> :` form, immediate. can
/// promote warn<=0 but never warn<0, and warn>=2 converts at emission
/// time with the warning's settled call.
#[test]
fn warning_emission_lattice_matches_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let full = session.eval_full(
        "options(warn=1)\nwarning(\"top\")\nf <- function(x) { warning(\"inside\"); x }\ninvisible(f(1))\ng <- function() { warning(\"nocall\", call.=FALSE); 1 }\ninvisible(g())\noptions(warn=0)\nwarning(\"promoted\", immediate.=TRUE)\n",
    );
    assert_eq!(
        full.stderr,
        "Warning: top\nWarning in f(1) : inside\nWarning: nocall\nWarning: promoted\n"
    );
    assert!(full.error.is_none());

    let mut session = Session::try_new().expect("initialize session");
    let full = session.eval_full("warning(\"top\")\n");
    assert_eq!(full.stderr, "Warning message:\ntop \n");
    assert!(full.error.is_none());

    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
options(warn=-1)
warning("hidden", immediate.=TRUE)
options(warn=2)
direct <- try(warning("boom"))
stopifnot(direct == 'Error in try(warning("boom")) : (converted from warning) boom
')
r <- try(rnorm(2, numeric()))
stopifnot(r == 'Error in rnorm(2, numeric()) : (converted from warning) NAs produced
')
seen <- NULL
withCallingHandlers(warning("w"), warning=function(c) {
    seen <<- conditionCall(c)
    invokeRestart("muffleWarning")
})
stopifnot(identical(as.character(seen[[1]]), "withCallingHandlers"))
f <- function() warning("inner")
withCallingHandlers(f(), warning=function(c) {
    seen <<- conditionCall(c)
    invokeRestart("muffleWarning")
})
stopifnot(identical(as.character(seen[[1]]), "f"))
options(warn=0)
"#,
        )
        .expect("warning emission regression");
}

/// GNU's structure special-name deprecation exactly as structure.R and
/// PrintWarnings arrange: sQuote follows useFancyQuotes, and the deferred
/// warning is attributed to the structure invocation through the same
/// first-line deparse and LONGWARN line break as the oracle.
#[test]
fn structure_special_name_deprecation_warning_matches_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let full = session.eval_full(
        "invisible(structure(1:4, .Dim = c(2, 2), .Dimnames = list(c(\"r1\", \"r2\"), c(\"c1\", \"c2\"))))\n",
    );
    assert_eq!(
        full.stderr,
        "Warning message:\nIn structure(1:4, .Dim = c(2, 2), .Dimnames = list(c(\"r1\", \"r2\"),  :\n  Replacing special names ‘.Dim’, ‘.Dimnames’ is deprecated; use ‘dim’, ‘dimnames’ instead.\n"
    );
    assert!(full.error.is_none());

    let mut session = Session::try_new().expect("initialize session");
    let full = session.eval_full(
        "options(useFancyQuotes=FALSE)\ninvisible(structure(1, .Dim=1))\noptions(useFancyQuotes='TeX')\ninvisible(structure(1, .Dim=1))\n",
    );
    assert_eq!(
        full.stderr,
        "Warning message:\nIn structure(1, .Dim = 1) :\n  Replacing special names '.Dim' is deprecated; use 'dim' instead.\nWarning message:\nIn structure(1, .Dim = 1) :\n  Replacing special names `.Dim' is deprecated; use `dim' instead.\n"
    );
    assert!(full.error.is_none());
}

/// GNU's globalCallingHandlers duplicate discipline: registering an
/// equivalent handler moves it to the top and emits exactly one
/// simpleMessage naming the duplicated class, while the surviving stack
/// contains only the new handler closure.
#[test]
fn global_calling_handlers_report_duplicate_replacement_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let full = session.eval_full(
        r#"
hnd1 <- structure(function(...) { NULL })
hnd2 <- structure(function(...) { NULL })
globalCallingHandlers(NULL)
globalCallingHandlers(error = hnd1)
globalCallingHandlers(error = hnd2)
stopifnot(identical(globalCallingHandlers(), list(error = hnd2)))
globalCallingHandlers(NULL)
"#,
    );
    assert_eq!(
        full.stderr,
        "pushing duplicate `error` handler on top of the stack\n"
    );
    assert!(full.error.is_none());
}

#[test]
fn rounding_uses_gnu_endpoints_and_binary64_scales() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
stopifnot(identical(round(0.45, 1), 0.4),
          identical(round(0.005+0i, 2), 0+0i),
          identical(signif(0x1.36713ae2248c6p+1023, 2), 0x1.394a579b68fe5p+1023),
          identical(signif(0x1.79468b83210b9p-1013+0i, 10), 0x1.79468b83210b8p-1013+0i))
"#,
        )
        .expect("GNU fround and fprec bit patterns");
}

/// GNU's complex inverse-trigonometric and z_prec behavior: circular
/// inverse round trips stay on their principal branches, inverse
/// hyperbolics use complex.c's rotated forms, and signif's subnormal
/// path pre-scales before fround rather than leaving the input unrounded.
#[test]
fn complex_inverse_trig_and_subnormal_signif_regression() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
Meps <- .Machine$double.eps
# z_prec and fround use binary64 R_pow_di even when R_strtod5 uses
# extended precision and parses the decimal 1.6789e-305 three ulps higher.
stopifnot(identical(signif(1.678932e-305+0i, 5), 0x1.7944b441fc27bp-1013+0i))
stopifnot(abs(Im(cos(acos(1i))) - 1) < 2*Meps)
stopifnot(abs(Im(sin(asin(1i))) - 1) < 2*Meps)
stopifnot(abs(Im(asin(sin(1i))) - 1) < 2*Meps)
stopifnot(abs(abs(Im(acos(cos(1i)))) - 1) < 4*Meps)
z <- c(2+0i, 2-0.0001i, -2+0i, -2+0.0001i)
stopifnot(all(abs(Im(asin(z)) - c(-1.316958, -1.316951, 1.316958, 1.316951)) < 1e-5))
"#,
        )
        .expect("complex inverse/signif regression");
}

/// GNU arithmetic edge regressions: R_pow's explicit negative-infinity
/// table produces NaN for fractional exponents, math2 warns once when a
/// psigamma kernel creates NaNs, and seq.int interpolation pins exact
/// endpoints before interior multiplication rounding.
#[test]
fn arithmetic_power_psigamma_and_seq_endpoint_regression() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
rn <- -rev(c(1:2, Inf))
stopifnot(all(is.nan(rn ^ .5)))
s <- seq.int(-1, 0.4, length.out = 8)
stopifnot(identical(s[1], -1), identical(s[8], 0.4))
t <- seq.int(-0.4, 1, length.out = 8)
stopifnot(identical(t[1], -0.4), identical(t[8], 1))
"#,
        )
        .expect("power/seq endpoint regression");

    let mut session = Session::try_new().expect("initialize session");
    let full = session.eval_full("invisible(psigamma(c(-3, 1), 0))\n");
    assert_eq!(
        full.stderr,
        "Warning message:\nIn psigamma(c(-3, 1), 0) : NaNs produced\n"
    );
    assert!(full.error.is_none());
}

#[test]
fn deferred_diagnostics_share_the_console_byte_limit() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.output_byte_cap = Some(32);
    let full = session.eval_full("cat('before'); warning(strrep('x', 128)); warning('second')");
    assert_eq!(full.stderr.len(), 32 - "before".len());
    assert!(full.output.contains("truncated by runtime limit"));
    let full = session.eval_full("stop(strrep('x', 128))");
    assert!(full.error.is_some());
    assert_eq!(full.stderr.len(), 32);
    assert_eq!(session.eval_full("1+1").stdout, "[1] 2\n");
}

#[test]
fn stderr_connection_writes_join_the_chronological_transcript() {
    let mut session = Session::try_new().expect("initialize session");
    let full = session.eval_full(
        "cat(\"out1\\n\")\ncat(\"err1\\n\", file=stderr())\ncat(\"out2\\n\")\ntry(stop(\"boom\"))\ncat(\"out3\\n\")\n",
    );
    assert_eq!(full.stdout, "out1\nout2\nout3\n");
    assert_eq!(
        full.output,
        "out1\nerr1\nout2\nError in try(stop(\"boom\")) : boom\nout3\n"
    );
    assert!(full.error.is_none());
}

#[test]
fn eval_full_exposes_user_emissions_without_warning_diagnostics() {
    let mut session = Session::try_new().expect("initialize session");
    let full = session.eval_full(
        "cat(\"a\\n\")\nmessage(\"m\")\ncat(\"b\\n\")\nwarning(\"careful\")\ncat(\"after\\n\")\n",
    );
    assert_eq!(full.stdout, "a\nb\nafter\n");
    assert_eq!(full.emission_output, "a\nm\nb\nafter\n");
    assert!(full.stderr.starts_with("m\n"), "{}", full.stderr);
    assert!(full.stderr.contains("careful"), "{}", full.stderr);
    assert!(full.output.contains("m\n"), "{}", full.output);
    assert!(full.output.contains("careful"), "{}", full.output);
    assert!(!full.emission_output.contains("careful"));
    assert!(full.error.is_none());
}
