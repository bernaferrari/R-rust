local({
    expect_match <- function(pattern, subject, position, length) {
        match <- regexpr(pattern, subject, perl = TRUE)
        stopifnot(
            identical(as.integer(match), as.integer(position)),
            identical(attr(match, "match.length"), as.integer(length))
        )
    }

    stopifnot(
        identical(grepl("a(*FAIL)b|ab", "ab", perl = TRUE), TRUE),
        identical(grepl("(a)(*F)b", "ab", perl = TRUE), FALSE),
        identical(grepl("a(*FAIL:X)b|ab", "ab", perl = TRUE), TRUE),
        identical(grepl("a(*F:X)b|ab", "ab", perl = TRUE), TRUE)
    )
    expect_match("a(*FAIL)b", "ab", -1L, -1L)

    expect_match("a(*ACCEPT)c", "abc", 1L, 1L)
    stopifnot(identical(
        sub("a(*ACCEPT)c", "<0>", "abc", perl = TRUE),
        "<0>bc"
    ))
    accept_capture <- regexpr("(a)(*ACCEPT)(z)", "az", perl = TRUE)
    stopifnot(
        identical(as.integer(accept_capture), 1L),
        identical(attr(accept_capture, "match.length"), 1L),
        identical(as.integer(attr(accept_capture, "capture.start")), c(1L, 0L)),
        identical(as.integer(attr(accept_capture, "capture.length")), c(1L, 0L))
    )
    expect_match("a(*ACCEPT:X)c", "abc", 1L, 1L)

    stopifnot(
        identical(grepl("a+(*COMMIT)b", "aacaab", perl = TRUE), FALSE),
        identical(grepl("a+(*COMMIT)b", "xxaab", perl = TRUE), TRUE),
        identical(grepl("a+(*COMMIT:X)b", "aacaab", perl = TRUE), FALSE)
    )
    expect_match("a+(*COMMIT)b", "xxaab", 3L, 3L)
    stopifnot(identical(
        grepl("(*NO_START_OPT)(*COMMIT)abc", "xyzabc", perl = TRUE),
        FALSE
    ))

    stopifnot(
        identical(grepl("a+(*PRUNE)b", "aacaab", perl = TRUE), TRUE),
        identical(grepl("a+(*PRUNE:X)b", "aacaab", perl = TRUE), TRUE)
    )
    expect_match("a+(*PRUNE)b", "aacaab", 4L, 3L)

    stopifnot(
        identical(grepl("a+(*SKIP)b", "aaaacb", perl = TRUE), FALSE),
        identical(grepl("a+(*SKIP)b", "aaabc", perl = TRUE), TRUE),
        identical(grepl("a+(*SKIP:X)b", "aaabc", perl = TRUE), TRUE)
    )
    expect_match("a+(*SKIP)b", "aaabc", 1L, 4L)

    stopifnot(
        identical(grepl("a+(*THEN)b", "aacaab", perl = TRUE), TRUE),
        identical(grepl("a+(*THEN:abc def)b", "aacaab", perl = TRUE), TRUE)
    )
    expect_match("a+(*THEN)b", "aacaab", 4L, 3L)

    stopifnot(
        identical(grepl("a(*MARK:X)b", "ab", perl = TRUE), TRUE),
        identical(grepl("a(*:X)b", "ab", perl = TRUE), TRUE),
        identical(grepl("a(*SKIP:Z)b", "ab", perl = TRUE), TRUE)
    )

    compile_error <- function(pattern) {
        warnings <- character()
        message <- tryCatch(
            withCallingHandlers(
                {
                    grepl(pattern, "ab", perl = TRUE)
                    ""
                },
                warning = function(w) {
                    warnings <<- c(warnings, conditionMessage(w))
                    invokeRestart("muffleWarning")
                }
            ),
            error = function(e) conditionMessage(e)
        )
        list(message = message, warnings = warnings)
    }
    expect_invalid <- function(pattern, reason, at) {
        result <- compile_error(pattern)
        stopifnot(
            identical(result$message, paste0("invalid regular expression '", pattern, "'")),
            identical(result$warnings, paste0(
                "PCRE pattern compilation error\n\t'", reason, "'\n\tat '", at, "'"
            ))
        )
    }
    expect_invalid("a(*MARK)b", "(*MARK) must have an argument", ")b")
    expect_invalid("a(*MARK:)b", "(*MARK) must have an argument", ")b")
    expect_invalid("a(*:)b", "(*MARK) must have an argument", ")b")
    expect_invalid("a(*FAIL)?b", "quantifier does not follow a repeatable item", "b")
    expect_invalid("a(*)b", "quantifier does not follow a repeatable item", ")b")
    expect_invalid("a(*UNKNOWN:x)zz", "(*VERB) not recognized or malformed", ":x)zz")
    expect_invalid("a(*Fail)b", "(*VERB) not recognized or malformed", ")b")
    TRUE
})
