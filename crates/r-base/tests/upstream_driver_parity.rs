#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn quit_terminates_cleanly_with_status_and_runs_last_hooks() {
    let mut session = Session::try_new().expect("initialize session");
    let full = session.eval_full(
        r#"
.Last <- function() cat("ran-last\n")
warning("before-quit")
q("no", status = 0L, runLast = TRUE)
stop("must not execute after q()")
"#,
    );
    assert!(full.error.is_none(), "unexpected error: {:?}", full.error);
    assert_eq!(full.quit_status, Some(0));
    assert!(
        full.output.contains("ran-last"),
        "expected .Last() output, got: {}",
        full.output
    );
    assert!(
        full.output.contains("Warning message:\nbefore-quit"),
        "expected flushed warning without 'In addition:', got: {}",
        full.output
    );

    let mut nonzero = Session::try_new().expect("initialize session");
    let full = nonzero.eval_full(r#"quit("no", status = 7L, runLast = FALSE); stop("never")"#);
    assert!(full.error.is_none(), "unexpected error: {:?}", full.error);
    assert_eq!(full.quit_status, Some(7));
}

#[test]
fn pcre_config_stack_and_sys_getenv_full_listing() {
    let mut session = Session::try_new().expect("initialize session");
    session.enable_host_process_capabilities();
    session
        .eval_script(
            r#"
stopifnot(identical(unname(pcre_config()["stack"]), FALSE))

Sys.setenv(RPORT_UPSTREAM_TEST_VAR = "hello-env")
on.exit(Sys.unsetenv("RPORT_UPSTREAM_TEST_VAR"), add = TRUE)

all_named <- Sys.getenv()
stopifnot(
    inherits(all_named, "Dlist"),
    identical(all_named[["RPORT_UPSTREAM_TEST_VAR"]], "hello-env")
)

all_unnamed <- Sys.getenv(names = FALSE)
stopifnot(
    is.null(names(all_unnamed)),
    "hello-env" %in% all_unnamed
)

raw_pairs <- Sys.getenv(character())
stopifnot(
    is.null(names(raw_pairs)),
    "RPORT_UPSTREAM_TEST_VAR=hello-env" %in% raw_pairs
)
"#,
        )
        .unwrap();
}

#[test]
fn cbind_dataframe_recall_xtabs_citation_and_deparse_rd() {
    // Nested tools::parse_Rd(\Sexpr{...}) reaches ~1.8 MiB before the debug
    // evaluator's unwind reserve on a 2 MiB default worker thread. Give this
    // fixture the configured debug stack without changing any eval limits.
    let run = || {
        Session::try_new()
            .expect("initialize session")
            .eval_script(
                r#"
# 1. cbind(data.frame, matrix) delegates to base::cbind.data.frame
df <- data.frame(a = 1:3)
m <- matrix(11:16, 3, 2, dimnames = list(NULL, c("x", "y")))
cb <- cbind(df, m)
stopifnot(
    is.data.frame(cb),
    identical(names(cb), c("a", "x", "y")),
    identical(cb$x, 11:13),
    identical(cb$y, 14:16)
)

# 2. Recall() inside a promise argument (stats::kernel)
k <- stats::kernel("daniell", c(1, 1))
stopifnot(inherits(k, "tskernel"), length(k$coef) == 3L)

# 3. xtabs() with explicit exclude and factor NA levels
f <- factor(c("a", NA, "b", NA), exclude = NULL)
xt <- xtabs(~ f, exclude = NULL)
stopifnot(identical(as.integer(xt), c(1L, 1L, 2L)))

# 4. citation(), registered S3 $/NextMethod dispatch, file.access on builtin library
cit <- citation()
stopifnot(
    inherits(cit, "citation"),
    identical(unname(file.access(system.file(package = "base"), 5)), 0L),
    length(format(cit)) > 0L
)
cit$year <- "2026"
stopifnot(identical(cit$year, "2026"))

# 5. tools::parse_Rd dynamicFlag and C_deparseRd (via as.character.Rd)
rd <- tools::parse_Rd(textConnection("\\name{t}\n\\title{T}\n\\Sexpr{1+1}\n"))
sexpr <- Filter(function(el) identical(attr(el, "Rd_tag"), "\\Sexpr"), rd)[[1L]]
stopifnot(identical(attr(sexpr, "dynamicFlag"), 10L))
dep <- paste(as.character(rd), collapse = "")
stopifnot(is.character(dep), grepl("\\\\Sexpr\\{1\\+1\\}", dep))
"#,
            )
            .unwrap();
    };
    if cfg!(debug_assertions) {
        std::thread::Builder::new()
            .stack_size(r_core::eval::DEFAULT_EVAL_STACK_BUDGET)
            .spawn(run)
            .unwrap()
            .join()
            .unwrap();
    } else {
        run();
    }
}

#[test]
fn utf16_and_ucs2_file_connections_decode_cleanly() {
    let mut session = Session::try_new().expect("initialize session");
    session.enable_host_process_capabilities();
    session
        .eval_script(
            r#"
write_utf16 <- function(path, text, endian = "little", bom = TRUE) {
    codes <- utf8ToInt(text)
    raws <- raw(0)
    if (bom) {
        raws <- if (endian == "little") as.raw(c(0xff, 0xfe)) else as.raw(c(0xfe, 0xff))
    }
    for (cp in codes) {
        lo <- as.raw(cp %% 256L)
        hi <- as.raw((cp %/% 256L) %% 256L)
        raws <- c(raws, if (endian == "little") c(lo, hi) else c(hi, lo))
    }
    writeBin(raws, path)
}

for (spec in list(
    list(enc = "UCS-2LE", endian = "little", bom = TRUE),
    list(enc = "UCS-2BE", endian = "big", bom = TRUE),
    list(enc = "UTF-16LE", endian = "little", bom = FALSE),
    list(enc = "UTF-16BE", endian = "big", bom = FALSE)
)) {
    tf <- tempfile()
    on.exit(unlink(tf), add = TRUE)
    write_utf16(tf, "alpha\nbeta\n", endian = spec$endian, bom = spec$bom)
    con <- file(tf, "r", encoding = spec$enc)
    lines <- readLines(con)
    close(con)
    stopifnot(identical(lines, c("alpha", "beta")))
}
"#,
        )
        .unwrap();
}

#[test]
fn s4_default_prototype_and_inherits_s3_extension() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
library(methods)
proto <- defaultPrototype()
stopifnot(isS4(proto))

setClass("T4Xlm", slots = c(eps = "numeric"), contains = "lm")
setClass("T4Ylm", slots = c(header = "character"), contains = "T4Xlm")
on.exit({
    removeClass("T4Ylm")
    removeClass("T4Xlm")
}, add = TRUE)

ctl <- c(4.17, 5.58, 5.18, 6.11, 4.50, 4.61, 5.17, 4.53, 5.33, 5.14)
trt <- c(4.81, 4.17, 4.41, 3.59, 5.87, 3.83, 6.03, 4.89, 4.32, 4.69)
group <- gl(2, 10, 20, labels = c("Ctl", "Trt"))
weight <- c(ctl, trt)
fit <- lm(weight ~ group)

y <- new("T4Ylm", fit, header = "h", eps = 0.1)
stopifnot(
    isS4(y),
    inherits(y, "lm"),
    identical(inherits(y, c("T4Ylm", "T4Xlm", "lm", "oldClass"), which = TRUE), 1:4)
)
"#,
        )
        .unwrap();
}
