use super::*;

#[test]
fn raw_and_escaped_projection_charge_their_owner_through_collection() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.conditions.error_call = ValueId::NO_CALL;
    let base = session.heap.payload_bytes();
    let raw = b"Error: \xff\xe2\x82\n";
    let display = "Error: \\xff\\xe2\\x82\n";
    let (signal, source) =
        session.hold_uncaught(EvalError::ByteCondition(vec![0xff, 0xe2, 0x82]).into());
    assert_eq!(session.heap.payload_bytes(), base + 3);
    session.heap.limits.memory_cap_bytes = Some(base + 3 + raw.len() + display.len() - 1);
    let rejected = session.compose_uncaught_error(&signal);
    assert_eq!(rejected.text, "Error: memory limit exceeded\n");
    assert_eq!(session.heap.payload_bytes(), base + 3);
    assert!(!session.heap.limits.memory_cap_tripped);

    session.heap.limits.memory_cap_bytes = Some(base + 3 + 2 * (raw.len() + display.len()));
    let rendered = session.compose_uncaught_error(&signal);
    assert_eq!(rendered.text, display);
    assert_eq!(session.heap.error_message_bytes(), raw);
    assert_eq!(session.uncaught_error_text(), Some(display));
    let collections = session.heap.collection_count();
    session.boundary_maintenance(ValueId::NIL, &[]).unwrap();
    assert!(session.heap.collection_count() > collections);
    let held = session.heap.payload_bytes();
    drop(rendered);
    assert_eq!(session.heap.payload_bytes(), held - display.len());
    drop(signal);
    drop(source);
    assert_eq!(session.heap.payload_bytes(), held - display.len() - 3);
    assert_eq!(session.uncaught_error_text(), Some(display));
}

#[test]
fn denied_call_rendering_reports_memory_limit_and_recovers() {
    let mut session = Session::try_new().expect("initialize session");
    let input = format!("f(\"{}\")", "x".repeat(2048));
    let call =
        parse_native_expressions(&input, &mut session.heap, &mut session.interner).unwrap()[0];
    session.heap.conditions.error_call = call;
    let base = session.heap.payload_bytes();
    session.heap.limits.memory_cap_bytes = Some(base + 256);
    let signal = RSignal::error(EvalError::TypeError("problem"));
    let failure = session.compose_uncaught_error(&signal);
    assert_eq!(failure.text, "Error: memory limit exceeded\n");
    assert_eq!(session.heap.payload_bytes(), base);
    assert!(!session.heap.limits.memory_cap_tripped);
    session.heap.limits.memory_cap_bytes = None;
    let recovered = session.compose_uncaught_error(&signal);
    assert!(recovered.text.starts_with("Error in f("));
    assert!(recovered.text.ends_with("problem\n"));
}

#[test]
fn host_escape_checks_the_raw_buffer_and_returned_projection_together() {
    let mut session = Session::try_new().expect("initialize session");
    let base = session.heap.payload_bytes();
    for (available, expected) in [(9, "memory limit exceeded"), (10, "\\xff\\xff")] {
        session.heap.limits.memory_cap_bytes = Some(base + available);
        let (signal, source) =
            session.hold_uncaught(EvalError::ByteCondition(vec![255, 255]).into());
        let projected = project_signal(&mut session.heap, signal, source);
        assert_eq!(projected.text, expected);
        assert_eq!(
            session.heap.payload_bytes(),
            base + if available == 10 { 8 } else { 0 }
        );
        drop(projected);
        assert_eq!(session.heap.payload_bytes(), base);
    }
}

#[test]
fn finalizer_diagnostic_and_table_survive_gc_or_report_denial_without_storage() {
    let mut session = Session::try_new().expect("initialize session");
    let mut errors = FinalizerErrors::default();
    let base = session.heap.payload_bytes();
    session.heap.limits.memory_cap_bytes = Some(base);
    for _ in 0..2 {
        errors.record(&mut session.heap, 2, EvalError::TypeError("failed").into());
    }
    assert!(errors.lines().eq([FinalizerErrors::DENIED; 2]));
    assert_eq!(session.heap.payload_bytes(), base);
    assert!(!session.heap.limits.memory_cap_tripped);
    let mut errors = FinalizerErrors::default();
    session.heap.limits.memory_cap_bytes = Some(base + 4096);
    errors.record(
        &mut session.heap,
        1,
        EvalError::Condition("failed".into()).into(),
    );
    session.boundary_maintenance(ValueId::NIL, &[]).unwrap();
    assert!(errors.lines().eq(["Error in finalizer: failed\n"]));
    let cost = errors.lines.capacity() * size_of::<ProjectedError>() + errors.lines[0].text.len();
    let held = session.heap.payload_bytes();
    drop(errors);
    assert_eq!(session.heap.payload_bytes(), held - cost);
}

#[test]
fn parse_projection_admits_source_capacity_and_rendering_together() {
    let mut session = Session::try_new().expect("initialize session");
    let mut text = String::with_capacity(4096);
    text.push_str("bad");
    let error = ParseError(text, None);
    let base = session.heap.payload_bytes();
    let rendered = "Error: bad\n";
    session.heap.limits.memory_cap_bytes = Some(base + error.0.capacity() + rendered.len() - 1);
    assert_eq!(
        session.render_parse_error(&error).text,
        "Error: memory limit exceeded\n"
    );
    assert_eq!(session.heap.payload_bytes(), base);
    assert!(!session.heap.limits.memory_cap_tripped);
    session.heap.limits.memory_cap_bytes = Some(base + error.0.capacity() + 2 * rendered.len());
    assert_eq!(session.render_parse_error(&error).text, rendered);
    assert_eq!(session.uncaught_error_text(), Some(rendered));
    assert_eq!(session.heap.payload_bytes(), base + rendered.len());
}

#[test]
fn matrix_index_subsetting_skips_zero_rows_and_rejects_negatives() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- matrix(1:6, ncol = 2L)
stopifnot(identical(x[rbind(c(1, 1), c(2, 2), c(0, 1))], c(1L, 5L)),
          identical(x[rbind(c(1, 1), c(0, NA), c(2, NA), c(0, 99))], c(1L, NA_integer_)),
          identical(x[rbind(c(1, 1), c(0, -4))], 1L),
          identical(x[rbind(c(NA, 0), c(NA, -1))], c(NA_integer_, NA_integer_)))
err_neg <- tryCatch(x[rbind(c(1, 1), c(-1, 2))], error = conditionMessage)
stopifnot(identical(err_neg, "negative values are not allowed in a matrix subscript"))
err_oob <- tryCatch(x[rbind(c(4, 0))], error = conditionMessage)
stopifnot(identical(err_oob, "subscript out of bounds"))
"#,
        )
        .expect("PR#7824 matrix index subsetting semantics");
}

#[test]
fn options_error_handler_continues_script_and_runs_callbacks() {
    let mut session = Session::try_new().expect("initialize session");
    let full = session.eval_full(
        r#"
options(error = expression(NULL))
f <- function(x) stop("boom")
f(1)
cat("after_expr\n")
options(error = function() cat("fn_handler\n"))
f(2)
cat("after_fn\n")
options(error = quote(cat("call_handler\n")))
f(3)
cat("after_call\n")
"#,
    );
    assert!(full.error.is_none(), "expected error= handler to continue");
    assert!(full.stdout.contains("after_expr\n"));
    assert!(full.stdout.contains("fn_handler\nafter_fn\n"));
    assert!(full.stdout.contains("call_handler\nafter_call\n"));
}

#[test]
fn nls_plinear_selfstart_and_summary_rmat_regression() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
Lob.329 <- Loblolly[Loblolly$Seed == "329", ]
init <- getInitial(height ~ SSasympOrig(age, Asym, lrc), data = Lob.329)
stopifnot(identical(names(init), c("Asym", "lrc")),
          abs(init["Asym"] - 315.045535) < 1e-3,
          abs(init["lrc"] - (-4.813893)) < 1e-3)
fm1 <- nls(height ~ SSasympOrig(age, Asym, lrc), data = Lob.329)
sm <- summary(fm1)
stopifnot(inherits(sm, "summary.nls"),
          identical(rownames(sm$coefficients), c("Asym", "lrc")),
          all(is.finite(sm$coefficients)))
Chick.1 <- ChickWeight[ChickWeight$Chick == 1, ]
fm_logis <- nls(weight ~ SSlogis(Time, Asym, xmid, scal), data = Chick.1)
warned <- FALSE
fm_warn <- withCallingHandlers(
    update(fm_logis, control = nls.control(maxiter = 1, tol = 1e-12, warnOnly = TRUE)),
    warning = function(w) { warned <<- TRUE; invokeRestart("muffleWarning") }
)
stopifnot(inherits(fm_warn, "nls"), warned, !fm_warn$convInfo$isConv)
"#,
        )
        .expect("nls plinear, selfStart, summary.nls Rmat, and warnOnly regression");
}

#[test]
fn constr_optim_barrier_gradient_and_axis_expression_labels_regression() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
fr <- function(x) {
    x1 <- x[1]
    x2 <- x[2]
    100 * (x2 - x1 * x1)^2 + (1 - x1)^2
}
grr <- function(x) {
    x1 <- x[1]
    x2 <- x[2]
    c(-400 * x1 * (x2 - x1 * x1) - 2 * (1 - x1),
       200 *      (x2 - x1 * x1))
}
res <- constrOptim(c(-1.2, 0.9), fr, grr, ui = rbind(c(-1, 0), c(0, -1)), ci = c(-1, -1))
stopifnot(identical(res$convergence, 0L),
          all(abs(res$par - c(1, 1)) < 1e-3),
          res$value < 1e-5)

plot(0:5, 0:5, type = "n", axes = FALSE)
axis(2, at = c(2.5, 5), labels = expression(frac(phi[1], 2), phi[1]), pos = 0, las = 1)
axis(1, at = 1, labels = quote(alpha + beta))
"#,
        )
        .expect("constrOptim analytic barrier gradient and axis plotmath labels regression");
}

#[test]
fn readlines_preserves_raw_bytes_and_inline_script_stdin() {
    let mut session = Session::try_new().expect("initialize session");
    let mut script = Vec::new();
    script.extend_from_slice(b"inp <- readLines(n = 2)\n");
    script.extend_from_slice(b"caf\xe9\n");
    script.extend_from_slice(b"\xe9\xe8\n");
    script.extend_from_slice(
        b"stopifnot(identical(charToRaw(inp[1]), as.raw(c(0x63, 0x61, 0x66, 0xe9))),\n",
    );
    script.extend_from_slice(b"          identical(charToRaw(inp[2]), as.raw(c(0xe9, 0xe8))))\n");
    script.extend_from_slice(b"tf <- tempfile()\nwriteBin(as.raw(c(0xe9, 0x0a)), tf)\n");
    script.extend_from_slice(b"from_file <- readLines(tf, encoding = \"latin1\")\n");
    script.extend_from_slice(b"stopifnot(identical(charToRaw(from_file), as.raw(0xe9)),\n");
    script
        .extend_from_slice(b"          identical(Encoding(from_file), \"latin1\"))\nunlink(tf)\n");
    let full = session.eval_full_bytes(&script);
    assert!(
        full.error.is_none(),
        "expected raw-byte readLines and inline script stdin to succeed: {:?}",
        full.error
    );
}

#[test]
fn merge_factor_keys_and_print_attr_and_list_matrix_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session.eval_full(
        r#"
authors <- data.frame(
    surname = c("Tukey", "Venables", "Tierney", "Ripley", "McNeil"),
    nationality = c("US", "Australia", "US", "UK", "Australia"),
    stringsAsFactors = TRUE)
books <- data.frame(
    surname = c("Tukey", "Venables", "Tierney", "Ripley", "Ripley", "McNeil", "R Core"),
    title = c("EDA", "MASS", "LISP", "Spatial", "Stochastic", "Interactive", "Intro"),
    stringsAsFactors = TRUE)
m_all_x <- merge(authors, books, all.x = TRUE)
m_all_y <- merge(authors, books, all.y = TRUE)
m_empty <- merge(authors, books[7, ])
stopifnot(
    is.factor(m_all_x$surname),
    identical(as.character(m_all_x$surname),
              c("McNeil", "Ripley", "Ripley", "Tierney", "Tukey", "Venables")),
    identical(as.character(m_all_x$title),
              c("Interactive", "Spatial", "Stochastic", "LISP", "EDA", "MASS")),
    is.factor(m_all_y$surname),
    identical(as.character(m_all_y$surname),
              c("McNeil", "Ripley", "Ripley", "Tierney", "Tukey", "Venables", "R Core")),
    identical(levels(m_all_y$surname),
              c("McNeil", "Ripley", "Tierney", "Tukey", "Venables", "R Core")),
    is.factor(m_empty$surname),
    nrow(m_empty) == 0L
)

x <- 1
attr(x, "scaled:center") <- 2
print(x)
m <- matrix(list(NULL, factor("foo"), factor(c("a", "b")), factor(NA, levels = "a")), nrow = 1)
print(m)
"#,
    );
    assert!(output.error.is_none(), "{}", output.output);
    assert!(
        output.stdout.contains("attr(,\"scaled:center\")"),
        "unexpected attr print:\n{}",
        output.stdout
    );
    assert!(
        !output.stdout.contains("`scaled:center`"),
        "attr name should not be backtick-quoted:\n{}",
        output.stdout
    );
    assert!(
        output.stdout.contains("NULL foo  factor,2 NA"),
        "unexpected list matrix print:\n{}",
        output.stdout
    );
}

#[test]
fn reg_plot_graphics_warnings_and_points_validation_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session.eval_full(
        r#"
options(warn = 1)
t1 <- ts(0:100)
plot(t1, log = "y")
plot(cbind(t1, 10 * t1, t1 - 4), log = "y", plot.type = "single")
stopifnot(par("usr")[4] > 3)
err <- tryCatch(points(4, pch = c(NA, FALSE)), error = function(e) e)
stopifnot(identical(conditionMessage(err), "only NA allowed in logical plotting symbol"),
          grepl("^plot\\.xy\\(", deparse1(conditionCall(err))))
dotchart(table(infert$education))
y74 <- 2^(-1074 + 0:7)
plot(y74, log = "y", xlab = "", ylab = "", xaxt = "n")
"#,
    );
    assert!(output.error.is_none(), "{}", output.output);
    assert!(
        output
            .output
            .contains("1 y value <= 0 omitted from logarithmic plot"),
        "missing plot.ts single warning:\n{}",
        output.output
    );
    assert!(
        output
            .output
            .contains("7 y values <= 0 omitted from logarithmic plot"),
        "missing plot.ts multi warning:\n{}",
        output.output
    );
    assert!(
        output
            .output
            .contains("Warning in dotchart(table(infert$education)) :"),
        "missing dotchart warning:\n{}",
        output.output
    );
    assert!(
        output
            .output
            .contains("Warning in plot.window(...) :\n  R_pretty(): very small range"),
        "missing plot.window R_pretty warning:\n{}",
        output.output
    );
    assert!(
        output
            .output
            .contains("Warning in axis(side = side, at = at, labels = labels, ...) :\n  CreateAtVector [log-axis()]: small axp[0] = 4.94066e-324"),
        "missing axis CreateAtVector warning:\n{}",
        output.output
    );
}

#[test]
fn env_profile_debug_browser_and_deparse_cutoff_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session.eval_full(
        r#"
n <- 123L
l <- setNames(vector("list", n), seq_len(n))
ehLs <- lapply(1:6, function(sz) list2env(l, hash = TRUE, size = sz))
stopifnot(identical(vapply(ehLs, \(.) env.profile(.)$size, 0), c(146, 146, 146, 146, 146, 143)))
stopifnot(is.null(env.profile(new.env(hash = FALSE))))
err_ep <- tryCatch(env.profile(1L), error = conditionMessage)
stopifnot(identical(err_ep, "argument is not an environment"))

f <- function(x) x + 1
stopifnot(!isdebugged(f))
vis <- withVisible(debug(f))
stopifnot(!vis$visible, is.null(vis$value), isdebugged(f))
undebug(f)
stopifnot(!isdebugged(f))

Sys.setenv("_R_CHECK_BROWSER_NONINTERACTIVE_" = "true")
err_br <- tryCatch(browser(), error = conditionMessage)
stopifnot(identical(err_br, "non-interactive browser() -- left over from debugging?"))
stopifnot(is.null(browser(expr = FALSE)))
Sys.unsetenv("_R_CHECK_BROWSER_NONINTERACTIVE_")

op <- options(deparse.cutoff = 100L)
stopifnot(identical(op$deparse.cutoff, 60L), identical(getOption("deparse.cutoff"), 100L))
options(op)
stopifnot(identical(getOption("deparse.cutoff"), 60L))
"#,
    );
    assert!(output.error.is_none(), "{}", output.output);
}

#[test]
fn rank_deficient_vcov_confint_logic_warn_stem_hist_and_arima_xreg_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session.eval_full(
        r#"
options(warn = 1, useFancyQuotes = FALSE)
# Rank-deficient lm vcov/confint
x <- 1:6
x2 <- 2 * x
y <- c(1, 3, 2, 5, 4, 6)
fit <- lm(y ~ x + x2)
vc <- vcov(fit)
stopifnot(identical(dim(vc), c(3L, 3L)), all(is.na(vc["x2", ])), all(is.na(vc[, "x2"])))
ci <- confint(fit)
stopifnot(identical(dim(ci), c(3L, 2L)), all(is.na(ci["x2", ])), all(is.finite(ci["x", ])))

# Elementwise & / | recycling warning
z1 <- c(TRUE, FALSE, TRUE)
z2 <- c(TRUE, TRUE, FALSE, FALSE)
invisible(z1 & z2)
invisible(z1 | as.matrix(z2))

# stem(123) decimal point and hist(plot = FALSE) unused argument warnings
stem(123)
invisible(hist(1:10, plot = FALSE, col = "red"))
invisible(hist(1:10, plot = FALSE, col = "red", xlab = "x"))

# arima with 1D vector xreg
set.seed(1)
ts_x <- ts(cumsum(rnorm(40)), frequency = 1)
xreg_vec <- seq_len(40) / 40
afit <- arima(ts_x, xreg = xreg_vec, order = c(1, 0, 0))
stopifnot("xreg_vec" %in% names(coef(afit)))
"#,
    );
    assert!(output.error.is_none(), "{}", output.output);
    assert!(
        output
            .output
            .contains("Warning in z1 & z2 :\n  longer object length is not a multiple of shorter object length"),
        "missing & recycling warning:\n{}",
        output.output
    );
    assert!(
        output
            .output
            .contains("Warning in z1 | as.matrix(z2) :\n  longer object length is not a multiple of shorter object length"),
        "missing | matrix recycling warning:\n{}",
        output.output
    );
    assert!(
        output
            .output
            .contains("The decimal point is 2 digit(s) to the right of the |"),
        "wrong stem(123) decimal point:\n{}",
        output.output
    );
    assert!(
        output.output.contains("argument 'col' is not made use of"),
        "missing singular hist warn.unused:\n{}",
        output.output
    );
    assert!(
        output
            .output
            .contains("arguments 'col', 'xlab' are not made use of"),
        "missing plural hist warn.unused:\n{}",
        output.output
    );
}

#[test]
fn complex_log_base_round_missing_scipen_missing_subscript_and_s3method_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session.eval_full(
        r#"
options(warn = 1)

# 1. Two-argument complex log(x, base)
z1 <- log(0+1i, 10)
z2 <- log(10, 0+1i)
stopifnot(is.complex(z1), abs(Re(z1)) < 1e-12, abs(Im(z1) - (pi / 2) / log(10)) < 1e-12)
stopifnot(is.complex(z2), abs(Re(z2)) < 1e-12, abs(Im(z2) + log(10) / (pi / 2)) < 1e-12)

# 2. round/signif missing x vs missing digits
stopifnot(identical(round(, x = 1.4), 1), identical(signif(, x = 1.4), 1.4))
stopifnot(identical((function(...) round(..., 1.6, ))(), 2))
stopifnot(identical((function(...) signif(..., 1.6, ))(), 1.6))
err_r <- tryCatch(round(digits = 1, x = ), error = conditionMessage)
err_s <- tryCatch(signif(digits = 1, x = ), error = conditionMessage)
stopifnot(identical(err_r, 'argument "x" is missing, with no default'),
          identical(err_s, 'argument "x" is missing, with no default'))

# 3. options(scipen = ...) validation & clamping
sc0 <- getOption("scipen")
stopifnot(identical(tryCatch(options(scipen = NULL), error = conditionMessage),
                    "option 'scipen' cannot be deleted"))
stopifnot(identical(tryCatch(options(scipen = 1:2), error = conditionMessage),
                    "invalid 'scipen'"))
stopifnot(identical(tryCatch(options(scipen = 1e99), error = conditionMessage),
                    "setting scipen=1e+99 is out of range"))
stopifnot(identical(getOption("scipen"), sc0))
options(scipen = -100)
stopifnot(identical(getOption("scipen"), -9L))
options(scipen = 100000)
stopifnot(identical(getOption("scipen"), 9999L))
options(scipen = NA_real_)
stopifnot(identical(getOption("scipen"), 0L))
options(scipen = sc0)

# 4. MissingSubscriptError for [[]], NULL[[]], and [[]] <-
e1 <- tryCatch(c(a = 1, 2)[[]], error = identity)
en <- tryCatch(NULL[[]], error = identity)
xx <- c(a = 1, 2:3)
e2 <- tryCatch(xx[[]] <- pi, error = identity)
stopifnot(inherits(e1, "MissingSubscriptError"),
          identical(e1$call, quote(c(a = 1, 2)[[]])),
          identical(class(e1), class(en)),
          identical(class(e1), class(e2)),
          identical(conditionMessage(en), "missing subscript"),
          identical(en[c("call", "object")], list(call = quote(NULL[[]]), object = NULL)),
          identical(e2$object, xx))

# 5. base::.S3method registration
coef.foo <- function(object, ...) "the coef.foo() method"
.S3method("coef", "foo", coef.foo)
rm(coef.foo)
stopifnot(identical(coef(structure(1, class = "foo")), "the coef.foo() method"))
"#,
    );
    assert!(output.error.is_none(), "{}", output.output);
    assert!(
        output.output.contains("invalid 'scipen' -100, used -9"),
        "missing scipen min clamp warning:\n{}",
        output.output
    );
    assert!(
        output.output.contains("invalid 'scipen' 100000, used 9999"),
        "missing scipen max clamp warning:\n{}",
        output.output
    );
    assert!(
        output
            .output
            .contains("invalid 'scipen' -2147483648, used 0"),
        "missing scipen NA warning:\n{}",
        output.output
    );
}

#[test]
fn expression_duplicated_summary_dup_narm_colon_length_and_predict_newdata_regression() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session.eval_full(
        r#"
options(warn = 1)

# 1. duplicated / anyDuplicated / unique on expressions
expr9 <- expression(1, 0+1, x+1, x+2, x+1, (x)+1, 1, (1), (x+1))
l9 <- as.list(expr9)
ch9 <- vapply(l9, deparse, "")
stopifnot(identical(anyDuplicated(l9), 5L),
          identical(anyDuplicated(l9), anyDuplicated(expr9)),
          identical(duplicated(expr9), duplicated(ch9)),
          identical(unique(expr9), expr9[-c(5, 7)]))

# 2. Summary-group duplicate na.rm / finite error
mT <- tryCatch(sum(3, 4, na.rm = 5, 6, NA, 8, na.rm = TRUE), error = identity)
mF <- tryCatch(min(3, 4, na.rm = 5, 6, NA, 8, na.rm = FALSE), error = identity)
mR <- tryCatch(range(1:3, finite = TRUE, finite = FALSE), error = identity)
stopifnot(inherits(mT, "error"),
          inherits(mF, "error"),
          isTRUE(all.equal(mT, mF)),
          grepl('formal argument "na.rm" matched by multiple', conditionMessage(mT)),
          grepl('formal argument "finite" matched by multiple', conditionMessage(mR)))

# 3. colon length > 1 warning and _R_CHECK_LENGTH_COLON_ error
a <- 1:2
Sys.setenv("_R_CHECK_LENGTH_COLON_" = "true")
stopifnot(identical(tryCatch(a:1, error = conditionMessage), "numerical expression has length > 1"),
          identical(tryCatch(2:a, error = conditionMessage), "numerical expression has length > 1"))
Sys.unsetenv("_R_CHECK_LENGTH_COLON_")
stopifnot(identical(a:1, 1L), identical(2:a, 2:1))

# 4. predict.lm newdata row-count mismatch warning
x <- 1:10
y <- 2 * x + 1
fit <- lm(y ~ x)
invisible(predict(fit, newdata = data.frame(z = 1:2)))
"#,
    );
    assert!(output.error.is_none(), "{}", output.output);
    assert!(
        output.output.contains(
            "Warning in a:1 :\n  numerical expression has 2 elements: only the first used"
        ),
        "missing a:1 length warning:\n{}",
        output.output
    );
    assert!(
        output.output.contains(
            "Warning in 2:a :\n  numerical expression has 2 elements: only the first used"
        ),
        "missing 2:a length warning:\n{}",
        output.output
    );
    assert!(
        output
            .output
            .contains("'newdata' had 2 rows but variables found have 10 rows"),
        "missing predict.lm newdata warning:\n{}",
        output.output
    );
}

#[test]
fn eval_full_bytes_streaming_preserves_keep_source_srcref() {
    let mut session = Session::try_new().expect("initialize session");
    let script = br#"
line <- readLines(n = 1)
hello-inline
stopifnot(identical(line, "hello-inline"))
op <- options(keep.source = TRUE)
f <- function(x=1) { # 'x' not really needed
    x+x + 2*x+1 # (note spaces)
}
stopifnot(exprs = {
    identical(capture.output(f) -> fsrc, capture.output(print(f)))
    length(fsrc) == 3
    grepl("(x=1)", fsrc[1], fixed = TRUE)
    grepl("really needed", fsrc[1], fixed = TRUE)
    grepl("x + 2*x+1 # (note", fsrc[2], fixed = TRUE)
})
options(op)
"#;
    let output = session.eval_full_bytes(script);
    assert!(output.error.is_none(), "{}", output.output);
}

#[test]
fn modern_base_r4_functions_and_internals_match_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session.eval_full(
        r#"
# sort_by (R 4.4)
df <- data.frame(g = c("b", "a", "a", "b"), x = c(2, 3, 1, 1))
s1 <- sort_by(df, ~ g + x)
stopifnot(identical(s1$g, c("a", "a", "b", "b")),
          identical(s1$x, c(1, 3, 1, 2)),
          identical(sort_by(c("c", "a", "b"), c(3, 1, 2)), c("a", "b", "c")))

# grepv (R 4.5)
stopifnot(identical(grepv("^a", c("apple", "banana", "apricot")), c("apple", "apricot")),
          identical(grepv("^a", c("apple", "banana"), invert = TRUE), "banana"))

# slice.index and array2DF (R 4.3)
a <- array(1:6, dim = c(2, 3), dimnames = list(r = c("r1", "r2"), c = c("c1", "c2", "c3")))
stopifnot(identical(slice.index(a, 1L), matrix(c(1L, 2L, 1L, 2L, 1L, 2L), 2, 3)),
          identical(slice.index(a, "c"), matrix(c(1L, 1L, 2L, 2L, 3L, 3L), 2, 3)))
adf <- array2DF(a)
stopifnot(is.data.frame(adf), identical(nrow(adf), 6L), identical(adf$Value, 1:6))

# unique.matrix / unique.array
m <- matrix(c(1, 2, 1, 3, 4, 3), nrow = 3)
stopifnot(identical(nrow(unique(m)), 2L), identical(nrow(unique.matrix(m)), 2L))

# as.data.frame.* methods
stopifnot(identical(as.data.frame.logical(c(TRUE, FALSE)), data.frame(`c(TRUE, FALSE)` = c(TRUE, FALSE), check.names = FALSE)),
          identical(as.data.frame.ts(ts(1:3)), data.frame(x = ts(1:3))),
          identical(dim.data.frame(df), c(4L, 2L)),
          identical(levels.default(factor(c("a", "b"))), c("a", "b")))

# sys.parents & sys.status
f_inner <- function() sys.parents()
f_outer <- function() f_inner()
p <- f_outer()
stopifnot(is.integer(p), length(p) >= 2L, tail(p, 1L) == length(p) - 1L)
st <- sys.status()
stopifnot(identical(names(st), c("sys.calls", "sys.parents", "sys.frames")))

# Sys.sleep, Sys.glob, readRenviron, readline, isatty, isIncomplete
stopifnot(is.null(Sys.sleep(0)))
d <- tempfile("globdir")
dir.create(d)
writeLines("FOO=bar_from_renv", file.path(d, "a.renv"))
writeLines("hi", file.path(d, "b.txt"))
g <- Sys.glob(file.path(d, "*.txt"))
stopifnot(length(g) == 1L, endsWith(g, "b.txt"))
stopifnot(isTRUE(readRenviron(file.path(d, "a.renv"))),
          identical(Sys.getenv("FOO"), "bar_from_renv"),
          identical(readline("> "), ""),
          identical(isatty(stdin()), FALSE))
unlink(d, recursive = TRUE)

# chooseOpsMethod, .standard_regexps, conflicts, packageNotFoundError, suspendInterrupts, La_version, R_compiled_by
stopifnot(isFALSE(chooseOpsMethod(1, 2, "+", "+", NULL, FALSE)),
          is.list(.standard_regexps()),
          is.character(conflicts()),
          inherits(packageNotFoundError("no_such_pkg", NULL), "packageNotFoundError"),
          identical(suspendInterrupts(42L), 42L),
          identical(allowInterrupts(42L), 42L),
          nzchar(La_version()),
          nzchar(R_compiled_by()),
          inherits(tryCatch(as.qr(1), error = identity), "error"),
          inherits(tryCatch(unix.time(1), error = identity), "defunctError"))
"#,
    );
    assert!(output.error.is_none(), "{}", output.output);
}

#[test]
fn remaining_base_s3_methods_and_system_internals_match_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session.eval_full(
        r#"
# Date, POSIX, difftime, ordered, factor, noquote S3 methods
d <- as.Date(c("2025-01-01", "2025-01-03", "2025-01-02"))
stopifnot(inherits(rep(d, 2L), "Date"), length(rep(d, 2L)) == 6L)
sp_d <- split(d, c("a", "b", "a"))
stopifnot(identical(names(sp_d), c("a", "b")), inherits(sp_d$a, "Date"), length(sp_d$a) == 2L)
ct <- as.POSIXct(c("2025-01-02 00:00:00", "2025-01-01 00:00:00"), tz = "UTC")
sp_ct <- split(ct, c("x", "y"))
stopifnot(inherits(sp_ct$x, "POSIXct"), length(sp_ct$x) == 1L)
lt <- as.POSIXlt(ct)
stopifnot(identical(as.POSIXct(sort(lt)), sort(ct)))
stopifnot(is.matrix(as.matrix(lt)))

dt1 <- as.difftime(2, units = "mins")
dt2 <- as.difftime(30, units = "secs")
dt_all <- c(dt1, dt2)
stopifnot(inherits(dt_all, "difftime"), identical(as.numeric(dt_all), c(120, 30)),
          identical(attr(dt_all, "units"), "secs"))
stopifnot(identical(as.numeric(sum(dt1, dt2)), 150),
          identical(as.numeric(min(dt1, dt2)), 30),
          identical(as.numeric(max(dt1, dt2)), 120),
          identical(as.numeric(range(dt1, dt2)), c(30, 120)))

ord <- ordered(c("med", "low", "high"), levels = c("low", "med", "high"))
stopifnot(identical(as.character(min(ord)), "low"),
          identical(as.character(max(ord)), "high"),
          identical(as.character(range(ord)), c("low", "high")))

d2 <- d; length(d2) <- 5L
stopifnot(inherits(d2, "Date"), length(d2) == 5L, is.na(d2[5L]))
f2 <- factor(c("a", "b")); length(f2) <- 4L
stopifnot(is.factor(f2), length(f2) == 4L, is.na(f2[4L]))

nq <- noquote(c("a", "b", "c"))
stopifnot(inherits(nq[1:2], "noquote"), identical(unclass(nq[1:2]), c("a", "b")))
stopifnot(inherits(as.matrix(nq), "noquote"), is.matrix(as.matrix(nq)))

stopifnot(identical(range.default(c(3, 1, 2)), c(1, 3)),
          inherits(as.POSIXct.Date(d[1L]), "POSIXct"),
          inherits(as.POSIXlt.numeric(0, tz = "UTC", origin = "1970-01-01"), "POSIXlt"))

# Time/memory limits, debuggingState, ICU, browser context errors, libcurlVersion
stopifnot(is.null(setTimeLimit()), is.null(setSessionTimeLimit()),
          identical(mem.maxNSize(), Inf), identical(mem.maxVSize(), Inf),
          identical(mem.maxNSize(1024), Inf), identical(mem.maxNSize(), 1024),
          identical(mem.maxNSize(Inf), 1024), identical(mem.maxNSize(), Inf),
          identical(debuggingState(), TRUE),
          identical(debuggingState(FALSE), TRUE),
          identical(debuggingState(), FALSE),
          identical(debuggingState(TRUE), FALSE),
          identical(icuGetCollate(), "ICU not in use"),
          is.null(icuSetCollate()),
          identical(libcurlVersion(), ""),
          identical(tryCatch(browserText(), error = conditionMessage), "no browser context to query"),
          identical(tryCatch(browserCondition(), error = conditionMessage), "no browser context to query"),
          identical(tryCatch(browserSetDebug(), error = conditionMessage), "no browser context to query"))

# parseNamespaceFile & namespaceImportFrom
pkgdir <- tempfile("pkgtest")
dir.create(file.path(pkgdir, "demo"), recursive = TRUE)
writeLines(c("export(foo, bar)", "S3method(print, demo_cls)"), file.path(pkgdir, "demo", "NAMESPACE"))
parsed <- parseNamespaceFile("demo", pkgdir)
stopifnot(identical(parsed$exports, c("foo", "bar")),
          identical(nrow(parsed$S3methods), 1L),
          identical(parsed$S3methods[1L, 1L:2L], c("print", "demo_cls")))
unlink(pkgdir, recursive = TRUE)
e <- new.env(parent = emptyenv())
namespaceImportFrom(e, asNamespace("stats"), "median")
stopifnot(exists("median", envir = e, inherits = FALSE))
"#,
    );
    assert!(output.error.is_none(), "{}", output.output);
}

#[test]
fn graphics_utils_100pct_and_grid_core_primitives_work_end_to_end() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session.eval_full(
        r#"
# graphics::plot and utils::osVersion
stopifnot(is.function(graphics::plot),
          is.character(utils::osVersion), length(utils::osVersion) == 1L, nzchar(utils::osVersion))

# grid core primitives, drawing, units, viewports, and grob trees
library(grid)
stopifnot(identical(unitType(unit(1:2, "inches")), c("inches", "inches")),
          identical(unit.length(unit.c(unit(1, "cm"), unit(2, "inches"))), 2L),
          is.unit(unit.rep(unit(1, "mm"), 3L)),
          is.unit(unit.pmin(unit(1, "inches"), unit(2, "cm"))),
          is.unit(unit.pmax(unit(1, "inches"), unit(2, "cm"))),
          is.unit(unit.psum(unit(1, "inches"), unit(2, "cm"))),
          inherits(arrow(), "arrow"))

tf <- tempfile(fileext = ".svg")
svg(tf, width = 5, height = 5)
grid.newpage()
pushViewport(plotViewport(c(3, 3, 2, 2), name = "plot_vp"))
stopifnot(identical(current.viewport()$name, "plot_vp"),
          identical(explode(current.vpPath()), "plot_vp"))
grid.rect(name = "bg", gp = gpar(col = "black", fill = "white"))
grid.lines(x = c(0.1, 0.5, 0.9), y = c(0.2, 0.8, 0.3), name = "ln", gp = gpar(col = "blue", lwd = 2))
grid.segments(x0 = 0.1, y0 = 0.1, x1 = 0.9, y1 = 0.9, name = "sg", gp = gpar(col = "red"))
grid.polygon(x = c(0.2, 0.4, 0.3), y = c(0.2, 0.2, 0.5), name = "pg", gp = gpar(fill = "green", col = "black"))
grid.points(x = unit(c(0.3, 0.7), "npc"), y = unit(c(0.4, 0.6), "npc"), name = "pt", gp = gpar(col = "purple"))
grid.xaxis(at = c(0, 0.5, 1), name = "xa")
grid.yaxis(at = c(0, 0.5, 1), name = "ya")
grid.abline(intercept = 0.1, slope = 0.5, units = "npc")
grid.grill()
grid.null(name = "nl")
nms <- getNames()
stopifnot("bg" %in% nms, "ln" %in% nms, "sg" %in% nms, "pg" %in% nms, "pt" %in% nms)
stopifnot(inherits(grid.get("ln"), "lines"))
grabbed <- grid.grab()
stopifnot(inherits(grabbed, "gTree"), length(childNames(grabbed)) >= 5L)
popViewport()
dev.off()
svg_text <- paste(readLines(tf), collapse = "\n")
stopifnot(nchar(svg_text) > 200L, grepl("<path", svg_text, fixed = TRUE))
unlink(tf)

# grob trees, frames, vpStack / vpList / vpTree
gt <- gTree(name = "root")
gt <- addGrob(gt, rectGrob(name = "r1"))
gt <- addGrob(gt, linesGrob(name = "l1"))
stopifnot(identical(childNames(gt), c("r1", "l1")))
gt <- setGrob(gt, "r1", circleGrob(name = "c1"))
stopifnot(identical(childNames(gt), c("c1", "l1")))
gt <- removeGrob(gt, "l1")
stopifnot(identical(childNames(gt), "c1"))
fg <- placeGrob(frameGrob(layout = grid.layout(2, 2)), rectGrob(name = "cell"), row = 1, col = 2)
stopifnot(inherits(fg, "frame"), "cell" %in% childNames(fg))
stopifnot(identical(depth(vpStack(viewport(), viewport())), 2L),
          inherits(vpList(viewport(), viewport()), "vpList"),
          inherits(vpTree(viewport(), vpList(viewport())), "vpTree"))
"#,
    );
    assert!(output.error.is_none(), "{}", output.output);
}
