#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn fixed_position_functions_warn_in_gnu_order_and_survive_gc() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        ignore <- "argument 'ignore.case = TRUE' will be ignored"
        perl <- "argument 'perl = TRUE' will be ignored"
        check <- function(f, expected) {
            seen <- character()
            z <- withCallingHandlers(
                f("a", "A", ignore.case=TRUE, perl=TRUE, fixed=TRUE),
                warning=function(w) {
                    seen <<- c(seen, conditionMessage(w))
                    invisible(gc())
                    invokeRestart("muffleWarning")
                })
            if (is.list(z)) z <- z[[1L]]
            stopifnot(identical(as.integer(z), -1L), identical(seen, expected))
        }
        check(regexpr, c(ignore, perl))
        check(gregexpr, c(ignore, perl))
        check(regexec, c(perl, ignore))
        check(gregexec, c(ignore, perl, perl, ignore))
        stopifnot(regexec("a", "A", ignore.case=NA)[[1L]] == -1L,
                  regexec("a", "A", ignore.case=c(TRUE, FALSE))[[1L]] == 1L,
                  regexec(".", "é", fixed=logical(), useBytes=NA)[[1L]] == 1L)
    "#,
        )
        .unwrap();
}

#[test]
fn byte_captures_follow_the_whole_input_vector_and_preserve_offsets() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        m <- regexec("(.)(.)", "é", useBytes=TRUE)[[1L]]
        stopifnot(identical(as.integer(m), c(1L, 1L, 2L)),
                  identical(attr(m, "match.length"), c(2L, 1L, 1L)),
                  identical(attr(m, "index.type"), "bytes"),
                  identical(attr(m, "useBytes"), TRUE))
        stopifnot(regexec("x", "éx", useBytes=TRUE)[[1L]] == 3L,
                  regexec("x", "éx")[[1L]] == 2L,
                  regexpr("x", "İx", ignore.case=TRUE) == 2L,
                  regexec("á", "Á", ignore.case=TRUE, useBytes=TRUE)[[1L]] == -1L)
        z <- rawToChar(as.raw(c(255L, 97L)))
        Encoding(z) <- "bytes"
        m <- regexpr("a", c(z, "éa", NA_character_), fixed=TRUE)
        stopifnot(identical(as.integer(m), c(2L, 3L, NA_integer_)),
                  identical(attr(m, "index.type"), "bytes"))
        for (x in regexec("(.)(.)", c(z, "é"))) {
            stopifnot(identical(attr(x, "match.length"), c(2L, 1L, 1L)))
        }
    "#,
        )
        .unwrap();
}

#[test]
fn perl_global_empty_matches_advance_one_byte_with_character_offsets() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        m <- gregexpr("a*", c("", "éα你", "a", NA_character_), perl=TRUE)
        positions <- c(1L, 2L, 2L, 3L, 3L, 4L, 4L)
        stopifnot(m[[1L]] == 1L, attr(m[[1L]], "match.length") == 0L,
                  identical(as.integer(m[[2L]]), positions),
                  all(attr(m[[2L]], "match.length") == 0L),
                  m[[3L]] == 1L, attr(m[[3L]], "match.length") == 1L,
                  is.na(m[[4L]]), gregexpr("a*", "")[[1L]] == -1L)
        m <- gregexpr("a*", "éα你", perl=TRUE, useBytes=TRUE)[[1L]]
        stopifnot(identical(as.integer(m), 1:7))
        m <- gregexec("()", "éα你", perl=TRUE)[[1L]]
        stopifnot(identical(dim(m), c(2L, 7L)),
                  identical(as.integer(m[1L, ]), positions),
                  identical(as.integer(m[2L, ]), positions))
        m <- gregexpr("(?=(.))", "你a", perl=TRUE)[[1L]]
        stopifnot(identical(as.integer(attr(m, "capture.start")), c(1L, 2L, 2L, 2L)),
                  identical(as.integer(attr(m, "capture.length")), c(1L, 2L, 1L, 1L)))
        m <- gregexpr("(?=é)", "éé", perl=TRUE)[[1L]]
        stopifnot(identical(as.integer(m), 1:2))
        m <- gregexpr("(?=é)|(?<!é)", "éa", perl=TRUE)[[1L]]
        stopifnot(identical(as.integer(m), c(1L, 3L)))
        m <- gregexpr("(?=é)|(?<=é)", "éa", perl=TRUE)[[1L]]
        stopifnot(identical(as.integer(m), c(1L, 2L, 2L)))
        for (p in c("(?=a)|(?=\\W)", "(?=é)|(?=©)", "(?=é)|(?=[a©])", "(?=é)|(?=\\x{a9})")) {
            expected <- if (p %in% c("(?=a)|(?=\\W)", "(?=é)|(?=[a©])")) 1:2 else 1L
            stopifnot(identical(as.integer(gregexpr(p, "éa", perl=TRUE)[[1L]]), expected))
        }
        m <- gregexpr("(*NO_START_OPT)(?=a)|(?=\\W)", "éa", perl=TRUE)[[1L]]
        stopifnot(identical(as.integer(m), c(1L, 2L, 2L)))
    "#,
        )
        .unwrap();
}

#[test]
fn tre_uses_original_case_and_preserves_non_utf8_pattern_bytes() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        stopifnot(identical(grepRaw("a",charToRaw("Aa"),ignore.case=TRUE,all=TRUE),1:2))
        stopifnot(identical(grepRaw(charToRaw("é"),charToRaw("aé"),all=TRUE),2L))
        stopifnot(identical(grepRaw(as.raw(255),as.raw(c(1,255)),all=TRUE),2L))
        x <- c("é", "Á", "π", "Σ", "中", "1")
        stopifnot(identical(grepl("[^[:alpha:]]", x), c(FALSE, FALSE, FALSE, FALSE, FALSE, TRUE)),
                  identical(gsub("[[:alpha:]]", "!", x), c("!", "!", "!", "!", "!", "1")),
                  identical(as.integer(regexpr("[[:upper:]]", x)), c(-1L, 1L, -1L, 1L, -1L, -1L)))
        stopifnot(identical(as.integer(regexpr("σ", c("Σ", "ς", "σ"), ignore.case=TRUE)),
                            c(1L, -1L, 1L)))
        stopifnot(identical(gsub("([[:upper:]])", "<\\1>", c("é","É","1"), ignore.case=TRUE),
                            c("<é>", "<É>", "1")))
    "#,
        )
        .unwrap();
}
