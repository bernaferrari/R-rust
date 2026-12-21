use super::*;

/// GNU arithmetic.c's copyMostAttrib rules exactly: class and user
/// attributes copy only from operands whose length is the result length
/// (right first, left overwriting conflicts), while names and array
/// shape rebuild through R_binary's separate dimension rules.
#[test]
fn binary_arithmetic_copy_most_attribs_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
ob <- structure(1, class = "test", foo = "kept")
ob <- 1 + ob
stopifnot(is.object(ob), identical(class(ob), "test"), identical(attr(ob, "foo"), "kept"))
stopifnot(!identical(ob, unclass(ob)))

a <- structure(1, class = "A", foo = "la", extra = 1)
b <- structure(2, class = "B", foo = "rb", bar = 2)
ab <- a + b
stopifnot(identical(class(ab), "A"), identical(attr(ab, "foo"), "la"))
stopifnot(identical(attr(ab, "bar"), 2), identical(attr(ab, "extra"), 1))
stopifnot(identical(names(attributes(ab)), c("class", "foo", "bar", "extra")))
ba <- b + a
stopifnot(identical(class(ba), "B"), identical(attr(ba, "foo"), "rb"))
stopifnot(identical(names(attributes(ba)), c("class", "foo", "extra", "bar")))

short <- structure(1, class = "S", foo = "short")
long <- structure(1:3, class = "L", foo = "long", bar = "bl")
stopifnot(is.null(attributes(short + 1:3)), is.null(attributes(1:3 + short)))
stopifnot(identical(class(short + long), "L"), identical(class(long + short), "L"))
recycled <- structure(1, class = "One") + structure(1:2, foo = "two", bar = "twobar")
stopifnot(is.null(attr(recycled, "class")), identical(attr(recycled, "foo"), "two"))
stopifnot(identical(attr(recycled, "bar"), "twobar"))

nx <- structure(1, names = "nx")
ny <- structure(2, names = "ny")
stopifnot(identical(names(nx + ny), "nx"), identical(names(ny + nx), "ny"))
nshort <- structure(9, names = "shortn")
nlong <- structure(1:3, names = c("l1", "l2", "l3"))
stopifnot(identical(names(nshort + nlong), c("l1", "l2", "l3")))
stopifnot(is.null(names(nshort + 1:3)), is.null(names(1:3 + nshort)))

m1 <- matrix(1:4, 2, 2, dimnames = list(c("ar1", "ar2"), c("ac1", "ac2")))
m2 <- matrix(5:8, 2, 2, dimnames = list(c("br1", "br2"), c("bc1", "bc2")))
mm <- m1 + m2
stopifnot(identical(dim(mm), c(2L, 2L)))
stopifnot(identical(dimnames(mm), list(c("ar1", "ar2"), c("ac1", "ac2"))))
stopifnot(identical(names(attributes(mm)), c("dim", "dimnames")))
stopifnot(identical(dimnames(matrix(1:4, 2, 2) + m2), dimnames(m2)))
err <- tryCatch(m1 + matrix(1:4, 1, 4), error = function(e) e)
stopifnot(identical(conditionMessage(err), "non-conformable arrays"))

mc <- structure(matrix(1:4, 2, 2), class = "MC", foo = "mfoo")
md <- structure(matrix(2:5, 2, 2), class = "MD", bar = "mbar")
mcd <- mc + md
stopifnot(identical(class(mcd), "MC"), identical(attr(mcd, "foo"), "mfoo"))
stopifnot(identical(attr(mcd, "bar"), "mbar"))
stopifnot(identical(names(attributes(mcd)), c("class", "bar", "foo", "dim")))
stopifnot(identical(dim(matrix(numeric(0), 0, 2) + 1), c(0L, 2L)))

warn <- NULL
a1 <- array(5, dim = c(1, 1), dimnames = list("arow", "acol"))
plain <- withCallingHandlers(a1 + 1:3, warning = function(w) {
    warn <<- conditionMessage(w)
    invokeRestart("muffleWarning")
})
stopifnot(is.null(dim(plain)), identical(as.numeric(plain), c(6, 7, 8)))
stopifnot(grepl("Recycling array of length 1 in array-vector arithmetic", warn, fixed = TRUE))
warn <- NULL
rec <- withCallingHandlers(1:3 + 1:2, warning = function(w) {
    warn <<- conditionMessage(w)
    invokeRestart("muffleWarning")
})
stopifnot(identical(rec, c(2L, 4L, 4L)))
stopifnot(identical(warn, "longer object length is not a multiple of shorter object length"))

zc <- structure(numeric(0), class = "Z", foo = "zfoo")
stopifnot(is.null(attributes(zc + 1)))
ze <- structure(numeric(0), names = character(0), foo = "zf") + 1
stopifnot(identical(names(attributes(ze)), "names"), identical(names(ze), character(0)))
zright <- numeric(0) + structure(numeric(0), names = character(0), foo = "zf")
stopifnot(is.null(attributes(zright)))
cplx <- structure(1 + 2i, class = "CC", foo = "cfoo")
cz <- 1 + cplx
stopifnot(is.object(cz), identical(class(cz), "CC"), identical(attr(cz, "foo"), "cfoo"))
"#;
    session
        .eval_script(script)
        .expect("binary arithmetic copyMostAttrib oracle regression");
}

/// GNU row/col(as.factor=TRUE) turn index matrices into factors whose
/// levels span the relevant dimension while retaining the matrix dim.
#[test]
fn row_col_as_factor_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
x <- col(matrix(0, 5, 5), as.factor=TRUE)
stopifnot(identical(dim(x), c(5L, 5L)), identical(levels(x), as.character(1:5)))
stopifnot(identical(as.integer(x[, 1]), rep(1L, 5)), identical(as.integer(x[, 5]), rep(5L, 5)))
y <- row(matrix(0, 2, 3), as.factor=TRUE)
stopifnot(identical(levels(y), c("1", "2")), identical(as.integer(y[2, 3]), 2L))
"#;
    session
        .eval_script(script)
        .expect("row/col as.factor oracle regression");
}

/// GNU bind.c's atomic coercion hierarchy exactly: complex operands produce a
/// complex matrix, integer/logical/raw keep their own modes when they
/// are the highest rank, and integer NA coercion to complex carries
/// NA+0i rather than NA+NAi. GNU solve.R's qr.solve then answers the
/// PR#13305 least-squares probe through qr.coef.
#[test]
fn cbind_complex_atomic_lattice_and_qr_solve_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
x <- cbind(as.complex(1:3), as.complex(1))
stopifnot(is.complex(x), identical(dim(x), c(3L, 2L)))
stopifnot(identical(x, matrix(as.complex(c(1:3, 1, 1, 1)), 3, 2)))
rx <- rbind(as.complex(1:3), as.complex(1))
stopifnot(is.complex(rx), identical(dim(rx), c(2L, 3L)))
stopifnot(identical(typeof(cbind(TRUE, FALSE)), "logical"))
stopifnot(identical(typeof(cbind(1:2, 3:4)), "integer"))
stopifnot(identical(typeof(cbind(as.raw(1:2), as.raw(3:4))), "raw"))
nx <- cbind(c(NA_integer_, 1L), as.complex(1))
stopifnot(is.na(nx[1, 1]), identical(Im(nx[1, 1]), 0))
ans <- capture.output(qr.solve(cbind(as.complex(1:11), as.complex(1)),
    as.complex(2*(20:30))))
stopifnot(identical(ans, "[1]  2+0i 38+0i"))
"#;
    session
        .eval_script(script)
        .expect("cbind complex/qr.solve GNU oracle regression");
}

/// GNU bind.c's deparse.level rules exactly: the control argument is
/// consumed only under its exact post-dots tag, level 1 names symbols
/// alone, level 2 deparses calls through the abbreviated one-line
/// form, matrix margins keep their own dimnames, and the data-frame
/// method's expression labels ignore deparse.level.
#[test]
fn cbind_rbind_deparse_level_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
x <- 1:2
verylongsymbolname <- 1:2
stopifnot(identical(colnames(cbind(x, x + 1)), c("x", "")))
stopifnot(identical(colnames(cbind(x, x + 1, deparse.level = 0)), NULL))
stopifnot(identical(colnames(cbind(x, x + 1, deparse.level = 2)), c("x", "x + 1")))
stopifnot(identical(rownames(rbind(x, x + 1, deparse.level = 2)), c("x", "x + 1")))
stopifnot(identical(colnames(cbind(verylongsymbolname, deparse.level = 1)), "verylongsymbolname"))
stopifnot(identical(colnames(cbind(verylongsymbolname, deparse.level = 2)), "verylongsy..."))
stopifnot(identical(colnames(cbind(log(sqrt(x + 1)), deparse.level = 2)), "log(sqrt(x..."))
stopifnot(identical(colnames(cbind(foo = x, bar = x + 1, deparse.level = 0)), c("foo", "bar")))
m <- matrix(1:4, 2, 2)
stopifnot(identical(colnames(cbind(m, x, deparse.level = 1)), c("", "", "x")))
mc <- matrix(1:4, 2, 2, dimnames = list(c("r1", "r2"), c("c1", "c2")))
stopifnot(identical(dimnames(cbind(mc, x, deparse.level = 2)),
    list(c("r1", "r2"), c("c1", "c2", "x"))))
df <- data.frame(a = 1:2)
stopifnot(identical(names(cbind(df, x, x + 1, deparse.level = 0)), c("a", "x", "x + 1")))
stopifnot(identical(names(cbind(df, x, x + 1, deparse.level = 2)), c("a", "x", "x + 1")))
rdf <- rbind(df, x, deparse.level = 2)
stopifnot(identical(dim(rdf), c(3L, 1L)), identical(rdf$a, c(1L, 2L, 1L)),
    identical(row.names(rdf), c("1", "2", "3")))
partial <- cbind(x, x + 1, deparse = 2)
stopifnot(identical(dim(partial), c(2L, 3L)),
    identical(colnames(partial), c("x", "", "deparse")))
repeated <- tryCatch(cbind(x, deparse.level = 1, x + 1, deparse.level = 2),
    error = function(e) conditionMessage(e))
stopifnot(identical(repeated,
    "formal argument \"deparse.level\" matched by multiple actual arguments"))
stopifnot(identical(colnames(cbind(x, x + 1, deparse.level = 2.9)), c("x", "x + 1")))
stopifnot(identical(colnames(cbind(x, x + 1, deparse.level = "2")), c("x", "x + 1")))
stopifnot(identical(colnames(cbind(x, x + 1, deparse.level = TRUE)), c("x", "")))
stopifnot(identical(colnames(cbind(x, x + 1, deparse.level = NULL)), NULL))
stopifnot(identical(colnames(cbind(x, x + 1, deparse.level = )), c("x", "")))
stopifnot(identical(cbind(deparse.level = 2), NULL))
stopifnot(identical(cbind(NULL, deparse.level = 2), NULL))
stopifnot(identical(dim(cbind(numeric(0), deparse.level = 2)), c(0L, 1L)))
lang <- cbind(quote(a + b), 1:3, deparse.level = 2)
stopifnot(is.list(lang), identical(dim(lang), c(3L, 2L)),
    identical(colnames(lang), c("quote(a + ...", "1:3")),
    identical(typeof(lang[[1]]), "symbol"), identical(lang[[2]], as.name("a")))
z <- quote(a)
symbind <- cbind(z, 1:2, deparse.level = 2)
stopifnot(is.list(symbind), identical(dim(symbind), c(2L, 2L)),
    identical(colnames(symbind), c("z", "1:2")),
    identical(symbind[[1]], as.name("a")), identical(symbind[[2]], as.name("a")))
exprerr <- tryCatch(cbind(expression(a + b), 1:2, deparse.level = 2),
    error = function(e) conditionMessage(e))
stopifnot(identical(exprerr, "cannot create a matrix from type 'expression'"))
"#;
    session
        .eval_script(script)
        .expect("cbind/rbind deparse.level GNU oracle regression");
}

/// GNU attach/detach search-path behavior exactly: attach deparses its
/// substitution into the default search name, detach() removes position
/// two invisibly, a numeric first actual is itself the position, and a
/// character name selects the matching search entry.
#[test]
fn attach_detach_default_and_position_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
attach(mtcars)
stopifnot(identical(search()[2], "mtcars"), exists("qsec"))
invisible(detach())
stopifnot(!identical(search()[2], "mtcars"), !exists("qsec"))
attach(list(aa = 1), name = "aaenv")
attach(list(bb = 2), name = "bbenv")
stopifnot(identical(search()[2], "bbenv"), identical(search()[3], "aaenv"))
invisible(detach(2))
stopifnot(identical(search()[2], "aaenv"))
invisible(detach("aaenv"))
stopifnot(search()[2] != "aaenv")
bad <- tryCatch(detach("no-such-attached-environment"),
    error = function(e) conditionMessage(e))
stopifnot(identical(bad, "invalid 'name' argument"))
"#;
    session
        .eval_script(script)
        .expect("attach/detach GNU oracle regression");
}

/// GNU getConnection rematerializes a live table entry with the same
/// integer index, flavor class, and conn_id identity, including after a
/// failed gzcon call leaves the source text connection undamaged.
#[test]
fn get_connection_identity_after_failed_gzcon_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
stopifnot(identical(getConnection(1), stdout()))
ac <- getAllConnections()
tc <- textConnection("x", "w")
idx <- as.integer(tc)
stopifnot(identical(getConnection(idx), tc),
    identical(getConnection(as.character(idx)), tc))
try(f <- gzcon(tc))
newC <- getAllConnections()[is.na(match(getAllConnections(), ac))]
gg <- tryCatch(getConnection(newC), error = identity)
stopifnot(identical(gg, tc))
close(tc)
missing <- tryCatch(getConnection(99), error = function(e) conditionMessage(e))
stopifnot(identical(missing, "there is no connection 99"))
"#;
    session
        .eval_script(script)
        .expect("getConnection GNU oracle regression");
}

/// GNU matrix treats syntactically missing extents as shape-inference
/// holes rather than forcing them to the logical-TRUE missing marker.
#[test]
fn matrix_missing_extent_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
stopifnot(identical(dim(matrix(1:6, , 3)), c(2L, 3L)),
    identical(dim(matrix(1:6, 2, )), c(2L, 3L)),
    identical(dim(matrix(rnorm(50), , 2)), c(25L, 2L)))
"#,
        )
        .expect("matrix missing-extent GNU oracle regression");
}

/// GNU na.action reads the attribute for atomic vectors and the list
/// component for model-like lists; the all-excluded naresid path
/// consequently pads even a zero-length input back to one NA.
#[test]
fn naresid_all_excluded_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
x <- NA_real_
na.act <- na.action(na.exclude(x))
z <- naresid(na.act, rep(0, 0))
stopifnot(identical(z, x))
fit <- list(na.action = structure(1L, class = "exclude"), other = 2)
stopifnot(identical(na.action(fit), fit$na.action))
"#,
        )
        .expect("naresid all-excluded GNU oracle regression");
}

/// GNU mostattributes<- installs ordinary attributes wholesale but
/// validates names/dim/dimnames against the object's shape before
/// installing those special attributes.
#[test]
fn mostattributes_dataframe_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
x <- women
mostattributes(x) <- attributes(women)
stopifnot(identical(names(x), c("height", "weight")), inherits(x, "data.frame"))
y <- 1:4
mostattributes(y) <- list(names=letters[1:4], dim=c(2,2),
    dimnames=list(c("r1","r2"),c("c1","c2")), foo="bar")
stopifnot(identical(dim(y), c(2L, 2L)), is.null(names(y)),
    identical(attr(y, "foo"), "bar"),
    identical(dimnames(y), list(c("r1","r2"),c("c1","c2"))))
z <- 1:4
mostattributes(z) <- list(names=letters[1:3], dim=c(3,2),
    dimnames=list(c("r1","r2","r3"),c("c1","c2")), foo="bar")
stopifnot(is.null(dim(z)), is.null(names(z)), identical(attr(z, "foo"), "bar"))
w <- 1:4
mostattributes(w) <- list(names=letters[1:4], foo="bar")
stopifnot(identical(names(w), letters[1:4]))
"#,
        )
        .expect("mostattributes GNU oracle regression");
}

/// GNU/TRE rejects approximate repetition parameters when either counted
/// endpoint exceeds one, while the unary/endless forms remain valid
/// syntax. This is the PR#14398 case exercised by reg-tests-1b.
#[test]
fn tre_interval_validation_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
options(warn = -1)
err <- tryCatch(regexpr("a{2-}", ""), error = function(e) conditionMessage(e))
stopifnot(identical(err, "invalid regular expression 'a{2-}', reason 'Invalid contents of {}'"))
for (pattern in c("a{2}", "a{2,}", "a{2,4}", "a{,4}", "a{1-}", "a{0,1+}", "a{1,+}")) {
    outcome <- tryCatch({
        invisible(regexpr(pattern, "aaaa"))
        NULL
    }, error = function(e) conditionMessage(e))
    stopifnot(is.null(outcome))
}
for (pattern in c("a{2+}", "a{0,2+}", "a{1,2+}", "a{2,<1}")) {
    outcome <- tryCatch({
        invisible(regexpr(pattern, "aaaa"))
        NULL
    }, error = function(e) conditionMessage(e))
    stopifnot(identical(outcome, sprintf("invalid regular expression '%s', reason 'Invalid contents of {}'", pattern)))
}
"#,
        )
        .expect("TRE interval-validation GNU oracle regression");
}

/// GNU's mixed date/date-time inference is order-independent because one
/// common format is selected for the whole character vector; the POSIXlt
/// extraction path then carries the balanced bit through reversal.
#[test]
fn posixlt_reversal_balanced_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
x <- c("2001-02-03", "2001-02-03 04:05")
stopifnot(identical(as.POSIXlt(x), rev(as.POSIXlt(rev(x)))))
lt <- as.POSIXlt(c("2001-02-03", "2001-02-04"))
stopifnot(identical(attr(lt[2:1], "balanced"), TRUE),
    identical(attr(lt[c(1, NA)], "balanced"), NA),
    identical(attr(lt[[1]], "balanced"), TRUE))
"#,
        )
        .expect("POSIXlt reversal/balanced GNU oracle regression");
}

/// GNU strptime ignores trailing bytes after the final directive: a
/// date-time string still supplies its date prefix to as.Date, and the
/// same rule applies when format is explicit.
#[test]
fn as_date_trailing_input_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
stopifnot(identical(as.Date("2008-04-22 09:45"), as.Date("2008-04-22")),
    identical(as.Date("2008-04-22x"), as.Date("2008-04-22")),
    identical(as.Date("2008-04-22abc", format = "%Y-%m-%d"), as.Date("2008-04-22")),
    identical(format(strptime("2008-04-22x", "%Y-%m-%d")), "2008-04-22"))
"#,
        )
        .expect("as.Date trailing-input GNU oracle regression");
}

/// GNU mood.test htest fields print exactly, and the raw-condition /
/// concatenation path accepts bytes across every coercion target.
#[test]
fn mood_htest_and_raw_condition_concat_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
set.seed(123)
x <- rnorm(50, 10, 5)
y <- rnorm(50, 2, 5)
ans <- capture.output(print(mood.test(x, y)))
stopifnot(identical(ans, c("", "	Mood two-sample test of scale", "",
    "data:  x and y", "Z = -0.22753, p-value = 0.82",
    "alternative hypothesis: two.sided", "")))
r <- as.raw(1)
stopifnot(if (r) TRUE)
for (type in c("null", "logical", "integer", "double", "complex",
               "character", "list", "expression")) {
    invisible(c(r, r, get(sprintf("as.%s", type))(1)))
}
stopifnot(identical(c(r, as.character(1)), c("01", "1")))
stopifnot(identical(deparse(as.raw(1)), "as.raw(0x01)"))
c1 <- c("a.b", "a"); c2 <- c("c", "b.c")
fi <- interaction(c1, c2)
stopifnot(identical(levels(fi), c("a.b.c", "a.b.b.c", "a.c")),
          identical(as.integer(fi), rep.int(1L, 2)))
eg <- tryCatch(gl(2, 3, labels = c("A", "A")), error = identity)
ef <- tryCatch(factor(c("A", "A"), levels = c("A", "A")), error = identity)
stopifnot(identical(conditionMessage(eg), "factor level [2] is duplicated"),
          identical(conditionMessage(ef), "factor level [2] is duplicated"))
eq <- tryCatch(sprintf("%q %d", 1), error = identity)
stopifnot(identical(conditionMessage(eq),
    "invalid format '%q %d'; use format %f, %e, %g or %a for numeric objects"))
"#;
    session
        .eval_script(script)
        .expect("mood/raw GNU oracle regression");
}

/// GNU deparse.c's unary-operator precedence exactly: one-operand plus
/// and minus use the sign level, logical NOT keeps its own level, and
/// unary tilde keeps the tilde level. Equal-precedence unary chains do
/// not gain parentheses, while lower-precedence operands retain them.
#[test]
fn unary_deparse_precedence_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
stopifnot(identical(deparse(quote(-(x+y))), "-(x + y)"),
          identical(deparse(quote((-x)+y)), "(-x) + y"),
          identical(deparse(quote(~(-1+x))), "~(-1 + x)"),
          identical(deparse(quote(-x^2)), "-x^2"),
          identical(deparse(quote((-x)^2)), "(-x)^2"),
          identical(deparse(quote(~-1 + V1:V2)), "~-1 + V1:V2"),
          identical(deparse(quote(~x+y)), "~x + y"),
          identical(deparse(quote(--x)), "--x"),
          identical(deparse(quote(++x)), "++x"),
          identical(deparse(quote(!!x)), "!!x"),
          identical(deparse(quote(~~x)), "~~x"),
          identical(deparse(quote(-1:2)), "-1:2"),
          identical(deparse(quote((-1):2)), "(-1):2"),
          identical(deparse(quote(-(1:2))), "-(1:2)"))
"#;
    session
        .eval_script(script)
        .expect("unary deparse precedence GNU oracle regression");
}

/// GNU's formula environment behavior exactly: as.formula and reformulate
/// install the caller-supplied environment, existing formula objects pass
/// through unchanged, and the legacy character-form deprecations retain
/// their classed warning surface.
#[test]
fn formula_environment_and_reformulate_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
e <- new.env(parent = globalenv())
f0 <- as.formula("~ x")
stopifnot(identical(environment(f0), globalenv()),
          identical(capture.output(print(f0)), "~x"))
f1 <- as.formula("~ x", env = e)
stopifnot(identical(environment(f1), e))
f2 <- as.formula(f1, env = globalenv())
stopifnot(identical(environment(f2), e))
r0 <- reformulate("x")
stopifnot(identical(environment(r0), globalenv()),
          identical(deparse(r0), "~x"),
          identical(capture.output(print(r0)), "~x"))
r1 <- reformulate(c("x", "z"), response = "y", intercept = FALSE, env = e)
stopifnot(identical(environment(r1), e),
          identical(deparse(r1), "y ~ x + z - 1"))
r2 <- reformulate(character(), env = e)
stopifnot(identical(environment(r2), e), identical(deparse(r2), "~1"))
w <- tryCatch(formula(c("~x", "~y")), warning = function(w) w)
stopifnot(inherits(w, "deprecatedWarning"),
          identical(conditionMessage(w),
    "Using formula(x) is deprecated when x is a character vector of length > 1.\n  Consider formula(paste(x, collapse = \" \")) instead."))
err <- tryCatch(formula("x"), error = function(e) e)
stopifnot(identical(conditionMessage(err), "invalid formula \"x\": not a call"))
"#;
    session
        .eval_script(script)
        .expect("formula environment/reformulate GNU oracle regression");
}

/// GNU do_seq_along's DispatchOrEval behavior exactly: classed objects
/// use their visible length method, length.default is the fallback, and
/// methodless classed objects fall back to the underlying xlength.
#[test]
fn seq_along_length_dispatch_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
x <- structure(list(a = 1, value = 1:7), class = "FOO")
length.FOO <- function(x) length(x$value)
stopifnot(identical(seq_len(length(x)), seq_along(x)),
          identical(seq_along(x), 1:7))
length.FOO <- function(x) 3.0
stopifnot(identical(seq_along(x), 1:3))
length.FOO <- function(x) 0L
stopifnot(identical(seq_along(x), integer()))
y <- structure(list(a = 1, value = 1:7), class = "BAR")
stopifnot(identical(seq_along(y), 1:2))
z <- structure(list(a = 1, value = 1:7), class = "BAZ")
length.default <- function(x) 4L
stopifnot(identical(seq_along(z), 1:4))
"#;
    session
        .eval_script(script)
        .expect("seq_along length-dispatch GNU oracle regression");
}

/// GNU methods()/S3 registry/S4 .MTable union exactly for the
/// regression case in reg-tests-1b: a newly-created S4 generic's ANY
/// and class methods precede the registered S3 methods, while the plain
/// pre-S4 result remains identical to .S3methods().
#[test]
fn methods_s3_registry_and_s4_union_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
m1 <- methods(na.omit)
stopifnot(identical(m1, .S3methods("na.omit")))
setClass("bla")
setMethod("na.omit", "bla", function(object, ...) "na.omit(<bla>)")
m2 <- methods(na.omit)
stopifnot(identical(as.character(m2), c("na.omit,ANY-method", "na.omit,bla-method",
    "na.omit.data.frame", "na.omit.default", "na.omit.ts")))
info <- attr(m2, "info")
stopifnot(identical(as.logical(info$isS4), c(TRUE, TRUE, FALSE, FALSE, FALSE)),
          identical(as.character(info$from), c("stats", "R_GlobalEnv",
    "registered S3method for na.omit", "registered S3method for na.omit",
    "registered S3method for na.omit")))
"#;
    session
        .eval_script(script)
        .expect("methods S3/S4 union GNU oracle regression");
}

/// GNU logical operators accept complex operands through the nonzero
/// real-or-imaginary coercion; NaN/NA components propagate as logical NA.
#[test]
fn complex_logic_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
stopifnot(TRUE & -3i, FALSE | 0+1i, TRUE && 1i, 0+0i || 1+0i,
          identical(!complex(re = 0, im = NA), NA))
"#,
        )
        .expect("complex logical GNU oracle regression");
}

/// GNU factor's zero-argument default exactly: x defaults to
/// character(), producing the same empty integer-coded factor as NULL.
#[test]
fn factor_zero_argument_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
stopifnot(identical(factor(), factor(NULL)),
          identical(factor(), structure(integer(), levels = character(), class = "factor")))
"#;
    session
        .eval_script(script)
        .expect("factor zero-argument GNU oracle regression");
}

/// GNU ncolon's integer-boundary behavior and aov's Error-term marker
/// handling: fractional endpoints can still produce integer sequences at
/// integer.max, while the true out-of-range endpoint widens to double;
/// Error(sub/x) is structural terms syntax rather than an evaluable call.
#[test]
fn colon_integer_boundary_and_aov_error_marker_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
M <- .Machine$integer.max
s <- (M - 2):(M + .1)
stopifnot(is.integer(s), identical(as.integer(s - M), -2:0))
wide <- (M - 2):(M + 1)
stopifnot(is.double(wide), length(wide) == 4L)
set.seed(17)
DF <- data.frame(y = c(rnorm(10), rnorm(10, mean = 3), rnorm(10, mean = 6)),
                 x = factor(rep(c("A", "B", "C"), c(10, 10, 10))),
                 sub = factor(rep(1:10, 3)))
junk <- summary(aov(y ~ x + Error(sub/x), data = DF, subset = (x != "C")))
stopifnot(identical(class(junk), "summary.aovlist"),
          identical(names(junk), c("Error: sub", "Error: sub:x")),
          all(vapply(junk, inherits, logical(1), "summary.aov")),
          identical(junk[[1L]][[1L]]$Df, 9),
          identical(junk[[2L]][[1L]]$Df, c(1, 9)))
"#;
    session
        .eval_script(script)
        .expect("colon boundary/aov Error-marker GNU oracle regression");
}

/// GNU connection introspection and POSIXct median preservation exactly:
/// an empty default connection table has seven columns, bad file encodings
/// fail without registering a connection, and median dispatch retains the
/// datetime class through sort/subset/mean.
#[test]
fn connections_and_posix_median_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
x <- structure(c(0, 0), class = c("POSIXct", "POSIXt"), tzone = "UTC")
m <- median(x)
stopifnot(inherits(m, "POSIXct"),
          identical(capture.output(print(m)), "[1] \"1970-01-01 UTC\""))
stopifnot(nrow(showConnections()) == 0L,
          identical(as.integer(dim(showConnections())), c(0L, 7L)))
tmp <- tempfile()
cat("x\n", file = tmp)
nopen <- nrow(showConnections())
con <- tryCatch(file(tmp, open = "r", encoding = "unknown"), error = identity)
stopifnot(inherits(con, "error"),
          identical(conditionMessage(con), "invalid connection"),
          nrow(showConnections()) == nopen)
unlink(tmp)
"#;
    session
        .eval_script(script)
        .expect("connections/POSIXct median GNU oracle regression");
}

#[test]
fn close_all_connections_and_compiled_curve_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
tmp <- tempfile()
zz <- file(tmp, open = "wt")
sink(zz)
sink(zz, type = "message")
cat("captured\n")
closeAllConnections()
stopifnot(nrow(showConnections()) == 0L,
          identical(sink.number(), 0L),
          identical(sink.number(type = "message"), 2L))
unlink(tmp)

res <- plot(cos, xlim = c(-5, 5), n = 11, axes = FALSE)
stopifnot(identical(length(res$x), 11L),
          all.equal(res$y, cos(res$x)))
compiled_curve <- compiler::cmpfun(function() curve(5 * exp(-x), 0.1, 10, n = 5, axes = FALSE))
res2 <- compiled_curve()
stopifnot(identical(length(res2$x), 5L),
          all.equal(res2$y, 5 * exp(-res2$x)))
"#;
    session
        .eval_script(script)
        .expect("closeAllConnections and compiled curve regression");
}

/// GNU Bessel surface exactly: all four base wrappers resolve through
/// their .Internal kernels, and negative integer orders of I reflect to
/// the positive-order values bit-identically.
#[test]
fn bessel_surface_and_negative_integer_order_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
stopifnot(identical(capture.output(print(besselI(1:3, 2))),
    "[1] 0.1357477 0.6889484 2.2452124"))
stopifnot(identical(capture.output(print(besselK(1:3, 2))),
    "[1] 1.62483890 0.25375975 0.06151046"))
stopifnot(identical(capture.output(print(besselJ(1:3, 2))),
    "[1] 0.1149035 0.3528340 0.4860913"))
stopifnot(identical(capture.output(print(besselY(1:3, 2))),
    "[1] -1.6506826 -0.6174081 -0.1604004"))
stopifnot(identical(besselI(1:5, -2), besselI(1:5, 2)))
"#;
    session
        .eval_script(script)
        .expect("Bessel GNU oracle regression");
}

/// GNU matrix/print/cbind list-vector behavior exactly: matrix accepts
/// list payloads, an omitted data argument is logical NA, and list
/// matrices print through PrintGenericVector's compact character cells.
#[test]
fn list_matrix_cbind_and_print_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
e <- environment()
a <- matrix(list(e), ncol = 1, nrow = 2)
stopifnot(is.list(a), identical(dim(a), c(2L, 1L)), identical(a[[1]], e))
b <- matrix(ncol = 0, nrow = 2)
stopifnot(is.logical(b), identical(dim(b), c(2L, 0L)))
ans <- capture.output(print(cbind(a, b)))
stopifnot(identical(ans, c("     [,1]", "[1,] ?   ", "[2,] ?   ")))
mixed <- cbind(list(1, 2), 3:4)
stopifnot(is.list(mixed), identical(dim(mixed), c(2L, 2L)))
stopifnot(identical(mixed[[1]], 1), identical(mixed[[3]], 3L))
ans2 <- capture.output(print(mixed))
stopifnot(identical(ans2, c("     [,1] [,2]", "[1,] 1    3   ", "[2,] 2    4   ")))
"#;
    session
        .eval_script(script)
        .expect("list matrix/cbind GNU oracle regression");
}

/// GNU frametools.R's transform methods: the generic is a closure whose
/// deparse reparses, while scalar additions replicate through the
/// data.frame constructor exactly as transform(mtcars, t1=3) requires.
#[test]
fn transform_scalar_replication_and_deparse_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
z <- transform(data.frame(a=1:3), b=2, a=0)
stopifnot(identical(z$a, c(0, 0, 0)), identical(z$b, c(2, 2, 2)))
stopifnot(identical(deparse(transform), c("function (`_data`, ...) ", "UseMethod(\"transform\")")))
stopifnot(length(parse(text=deparse(transform))) == 1L)
"#;
    session
        .eval_script(script)
        .expect("transform GNU oracle regression");
}

/// GNU base format.R's prettyNum behavior: character input splits the
/// input decimal mark, inserts big/small group marks, strips trailing
/// zeroes without consuming signed-zero exponents, formats zeroes inside
/// the original field width, preserves attributes, and routes complex
/// real/imaginary pieces separately.
#[test]
fn prettynum_drop0_marks_zero_and_complex_oracle_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
cn <- c("1.107", "2.3120", "3.14e+0", "4.2305400", "120.0",
        "5.31e-01", "6.3333e-20", "8.1e100", "9.9e+00", "10.1e-0")
pcn <- prettyNum(cn, drop0trailing=TRUE)
stopifnot(identical(pcn, c("1.107", "2.312", "3.14", "4.23054", "120",
    "5.31e-01", "6.3333e-20", "8.1e100", "9.9", "10.1")))
stopifnot(identical("-3", prettyNum("-3.0", drop0trailing=TRUE)))
stopifnot(identical(prettyNum(c("1234567.89", "-1234.5"), big.mark=","),
                    c("1,234,567.89", "    -1,234.5")))
stopifnot(identical(prettyNum("1234567.89", big.mark="xy", big.interval=2L), "1xy23xy45xy67.89"))
stopifnot(identical(prettyNum("1.23456789", small.mark="_", small.interval=2L), "1.23_45_67_89"))
stopifnot(identical(prettyNum("1,234", decimal.mark=".", input.d.mark=","), "1.234"))
stopifnot(identical(prettyNum(c(" 1.5", "123456.7"), big.mark=",", preserve.width="common"),
                    c("      1.5", "123,456.7")))
stopifnot(identical(prettyNum(c(" 1.5", "123456.7"), big.mark=",", preserve.width="individual"),
                    c(" 1.5", "123,456.7")))
warn <- NULL
zm <- withCallingHandlers(prettyNum(-1:2, zero.print="--"), warning=function(w) {
    warn <<- conditionMessage(w)
    invokeRestart("muffleWarning")
})
stopifnot(identical(zm, c("-1", "-", "1", "2")))
stopifnot(identical(warn, "'zero.print' is truncated to fit into formatted zeros; consider 'replace=TRUE'"))
stopifnot(identical(prettyNum(-1:2, zero.print="--", replace.zero=TRUE), c("-1", "--", "1", "2")))
stopifnot(identical(prettyNum(c(0:1, NA), zero.print="."), c(".", "1", "NA")))
stopifnot(identical(prettyNum(c(1+2i, 1-3i), drop0trailing=TRUE), c("1+2i", "1-3i")))
stopifnot(identical(prettyNum(c(pi+0i, NA_complex_), drop0trailing=TRUE), c("3.141593+0i", "NA")))
stopifnot(identical(prettyNum(NA_complex_, drop0=TRUE), "NA"))
xat <- structure(c("1.2300", "12345.0"), names=c("a", "b"), foo="bar")
px <- prettyNum(xat, drop0trailing=TRUE, big.mark=",")
stopifnot(identical(px[[1]], "1.23"), identical(px[[2]], "12,345"))
stopifnot(identical(names(px), c("a", "b")), identical(attr(px, "foo"), "bar"))
err <- tryCatch(prettyNum("1.2", input.d.mark=""), error=function(e) e)
stopifnot(identical(conditionMessage(err), "'input.d.mark' has no characters"))
z <- c(1+2i, 1-3i)
stopifnot(identical(format(z, drop0trailing=TRUE), as.character(z)))
"#;
    session
        .eval_script(script)
        .expect("prettyNum GNU oracle regression");
}

#[test]
fn tapply_uses_implicit_array_class_without_materializing_it() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
z <- tapply(character(0), factor(letters)[FALSE], length)
stopifnot(identical(class(z), "array"), is.null(attr(z, "class")), !is.object(z))
stopifnot(identical(names(attributes(z)), c("dim", "dimnames")))
stopifnot(identical(names(z), letters))
out <- capture.output(print(z))
stopifnot(identical(length(out), 2L), !any(out == 'attr(,"class")'))

y <- tapply(1:3, factor(c("a", "b", "a")), length)
stopifnot(identical(class(y), "array"), is.null(attr(y, "class")), !is.object(y))
stopifnot(identical(names(attributes(y)), c("dim", "dimnames")))
stopifnot(identical(names(y), c("a", "b")))

explicit <- structure(1:4, dim = c(2L, 2L), class = "array")
explicit.out <- capture.output(print(explicit))
stopifnot(any(explicit.out == 'attr(,"class")'), explicit.out[length(explicit.out)] == '[1] "array"')

X <- data.frame(a = 1:10)
g <- gl(2, 5)
b <- by(X, g, colMeans)
stopifnot(identical(class(b), "by"), identical(names(b), c("1", "2")))
stopifnot(!"names" %in% names(attributes(b)))
"#;
    session
        .eval_script(script)
        .expect("tapply implicit array regression");
}

/// GNU's transformed-model-frame behavior exactly: all.vars excludes
/// function-position symbols, model.frame evaluates the terms object's
/// variable expressions inside data, Math.data.frame applies group math
/// columnwise, merge's empty-key/NULL arrangement is a zero-row-shaped
/// cartesian product, and NULL double-bracket replacement materializes
/// the minimal list.
#[test]
fn transformed_model_frame_zero_row_merge_and_null_subassign_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
stopifnot(identical(all.vars(y ~ log(x) + z), c("y", "x", "z")))
stopifnot(identical(all.vars(y ~ x + x, unique = FALSE), c("y", "x", "x")))
stopifnot(identical(all.vars(y ~ x + z + a, max.names = 2), c("y", "x")))
stopifnot(identical(all.vars(~ stats::median(x)), "x"))

d <- data.frame(x = 1:4, z = 5:8)
y <- 2:5
mf <- model.frame(y ~ log(x) + log(z), d)
stopifnot(identical(names(mf), c("y", "log(x)", "log(z)")))
stopifnot(identical(as.numeric(mf[["log(x)"]]), log(1:4)))
mf2 <- model.frame(y ~ log(x) + log(z), d, subset = x > 2)
stopifnot(identical(as.integer(row.names(mf2)), 3:4))
w <- 7:9
mfw <- model.frame(y ~ x, data.frame(x = 1:3, y = 4:6), weights = w, foo = w)
stopifnot(identical(names(mfw), c("y", "x", "(weights)", "(foo)")))

lod <- log(data.frame(x = 1:3, z = 4:6))
stopifnot(is.data.frame(lod), identical(as.numeric(lod$x), log(1:3)))
bad <- tryCatch(log(data.frame(x = 1:2, y = c("a", "b"))), error = function(e) conditionMessage(e))
stopifnot(identical(bad, "non-numeric-alike variable(s) in data frame: y"))

mz <- merge(NULL, women)
stopifnot(is.data.frame(mz), identical(names(mz), c("height", "weight")), identical(nrow(mz), 0L))
out <- capture.output(print(merge(women, NULL)))
stopifnot(identical(out, c("[1] height weight", "<0 rows> (or 0-length row.names)")))
cx <- merge(data.frame(a = 1:2), data.frame(b = 1:3), by = character(0))
stopifnot(identical(cx$a, c(1L, 2L, 1L, 2L, 1L, 2L)), identical(cx$b, c(1L, 1L, 2L, 2L, 3L, 3L)))

z <- NULL
z[[1]] <- c("a", "b")
stopifnot(is.list(z), identical(length(z), 1L), identical(z[[1]], c("a", "b")))
z2 <- NULL
z2[[2]] <- "x"
stopifnot(is.list(z2), identical(length(z2), 2L), is.null(z2[[1]]), identical(z2[[2]], "x"))
n <- matrix(1:8, 2)
dimnames(n)[[1]] <- c("a", "b")
stopifnot(identical(length(dimnames(n)), 2L), identical(dimnames(n)[[1]], c("a", "b")), is.null(dimnames(n)[[2]]))

set.seed(11)
yy <- 1:20 + rnorm(20)
od <- data.frame(x = 1:20, z = 1:20 + rnorm(20, 10))
nd <- data.frame(x = 1:20, z = 11:30)
fit <- loess(yy ~ log(x) + log(z), od)
p1 <- predict(fit, nd)
fit.log <- loess(yy ~ x + z, log(od))
p2 <- predict(fit.log, log(nd))
stopifnot(all.equal(p1, p2))
"#;
    session
        .eval_script(script)
        .expect("transformed model frame/zero-row merge regression");
}

/// GNU's S4 generic visibility and formatC hybrid behavior exactly:
/// standardGeneric propagates the dispatched method's invisibility,
/// format="fg" uses fixed notation with digits as minimum significant
/// digits, and the alternate flag preserves trailing zeroes in both fg
/// and g scientific branches.
#[test]
fn show_visibility_and_formatc_hybrid_lattice_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r##"
x <- structure(1:3, class = "myClass")
vis <- withVisible(show(x))
stopifnot(is.null(vis$value), identical(vis$visible, FALSE))
out <- capture.output(show(x))
stopifnot(!any(out == "NULL"), any(out == '[1] "myClass"'))

xx <- 0.599 * c(.1, .01, .001, 1e-4, 1e-5, 1e-6)
fx <- formatC(xx, digits = 2, format = "fg", flag = "#")
stopifnot(identical(fx, c("0.060", "0.0060", "0.00060", "0.000060", "0.0000060", "0.00000060")))
stopifnot(identical(formatC(xx, digits = 2, format = "fg"),
    c("0.06", "0.006", "0.0006", "0.00006", "0.000006", "0.0000006")))
stopifnot(identical(formatC(xx, digits = 2, format = "g", flag = "#")[4:6],
    c("6.0e-05", "6.0e-06", "6.0e-07")))
stopifnot(identical(formatC(c(0.599, 5.99, 59.9, 599, 5990), digits = 2, format = "fg", flag = "#"),
    c("0.60", "6.0", "60.", "599.", "5990.")))
stopifnot(identical(formatC(0, digits = 2, format = "fg", width = 6), "0"))
"##;
    session
        .eval_script(script)
        .expect("show visibility/formatC hybrid regression");
}

/// data.frame vector-name row inheritance, scalar chol2inv and
/// connection-backed scan/seek positions follow GNU.
#[test]
fn dataframe_rows_chol2inv_and_scan_connection_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
d <- data.frame(x = c(a = 1, b = 2))
stopifnot(identical(row.names(d), c("a", "b")), is.null(names(d$x)))
dnull <- data.frame(x = c(a = 1, b = 2), row.names = NULL)
stopifnot(identical(row.names(dnull), c("1", "2")))
automatic <- data.frame(x = 1:2)
stopifnot(identical(.row_names_info(automatic, 1L), -2L),
    identical(attr(automatic, "row.names"), 1:2),
    identical(attributes(automatic)$row.names, 1:2),
    is.null(dimnames(as.matrix(automatic))[[1L]]),
    identical(dimnames(data.matrix(automatic, rownames.force = TRUE))[[1L]], c("1", "2")))
explicit.auto <- data.frame(x = 1:2, row.names = c("1", "2"))
stopifnot(identical(.row_names_info(explicit.auto, 1L), 2L),
    identical(dimnames(as.matrix(explicit.auto))[[1L]], c("1", "2")))
stopifnot(identical(row.names(data.frame(x = c(a = 1, a = 2))), c("1", "2")))
stopifnot(identical(row.names(data.frame(x = structure(1:2, names = c("", "")))), c("1", "2")))
stopifnot(isTRUE(all.equal(chol2inv(2), matrix(0.25, 1), tolerance = 1e-12)))
cat(c("1\t2\t3", "4\t5\t6"), file = "scan-regression.tmp", sep = "\n")
fd <- file("scan-regression.tmp", open = "rt")
first <- scan(file = fd, what = double(), n = 2, quiet = TRUE)
pos <- seek(con = fd, where = 0, origin = "start")
second <- scan(file = fd, what = double(), n = 2, quiet = TRUE)
close(fd)
unlink("scan-regression.tmp")
stopifnot(identical(first, c(1, 2)), identical(second, c(1, 2)), identical(pos, 12))
"#;
    session
        .eval_script(script)
        .expect("data.frame/chol2inv/scan regression");
}

/// GNU expands formula dots syntactically in terms, stores the fitted
/// row-named design for model.matrix.lm, and formats drop1 through
/// printCoefmat/print.anova exactly.
#[test]
fn drop1_dot_terms_and_anova_printing_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
dd <- stackloss
dd[1,3] <- NA
rr <- lm(stack.loss ~ ., data = dd, na.action = na.exclude)
stopifnot(identical(attr(rr$terms, "term.labels"), c("Air.Flow", "Water.Temp", "Acid.Conc.")))
stopifnot(identical(rownames(model.matrix(rr))[1:3], c("2", "3", "4")))
out <- capture.output(print(drop1(rr)))
expected <- c("Single term deletions", "", "Model:",
    "stack.loss ~ Air.Flow + Water.Temp + Acid.Conc.",
    "           Df Sum of Sq    RSS    AIC",
    "<none>                  163.85 50.064",
    "Air.Flow    1   228.733 392.58 65.540",
    "Water.Temp  1   121.979 285.83 59.193",
    "Acid.Conc.  1     5.999 169.85 48.784")
stopifnot(identical(out, expected))
m <- matrix(TRUE, 2, 2)
stopifnot(identical(dim(!m), c(2L, 2L)))
stopifnot(identical(round(228.733159, 2.5), 228.733))
stopifnot(identical(zapsmall(48.78352, 5), 48.784))
stopifnot(identical(getOption("OutDec"), "."), identical(getOption("show.signif.stars"), TRUE))
"#;
    session
        .eval_script(script)
        .expect("drop1 dot terms/anova regression");
}

/// GNU write.dcf folds list-style fields through strwrap/formatDL,
/// doubles the leading whitespace before a continuation beginning with
/// a period, omits NA fields, preserves empty fields, and separates
/// records with exactly one blank line.
#[test]
fn write_dcf_folding_and_record_layout_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let script = r#"
zz <- textConnection("foo", "w")
write.dcf(list(Description = 'what a fat goat .haha'), file = zz, indent = 1, width = 10)
close(zz)
stopifnot(identical(foo, c("Description:", " what a", " fat goat", "  .haha")))
x <- data.frame(A=c("one", "two"), B=c(NA, "x"), C=c("", "empty"), stringsAsFactors=FALSE)
zz <- textConnection("dcfout", "w")
write.dcf(x, file = zz, indent = 2, width = 20)
close(zz)
stopifnot(identical(dcfout, c("A: one", "C:", "", "A: two", "B: x", "C: empty")))
y <- data.frame(A=c("one", "two"), stringsAsFactors=FALSE)
y$D <- list(c("a", "b"), NA)
y$E <- list(character(0), c("z", "zz"))
zz <- textConnection("dcflist", "w")
write.dcf(y, file = zz, indent = 2, width = 12)
close(zz)
stopifnot(identical(dcflist, c("A: one", "D: a", "D: b", "", "A: two", "E: z", "E: zz")))
"#;
    session
        .eval_script(script)
        .expect("write.dcf folding/record regression");
}
