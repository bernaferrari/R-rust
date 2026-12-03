local({
    expect_match <- function(pattern, subject, position, length) {
        match <- regexpr(pattern, subject, perl = TRUE)
        stopifnot(
            identical(as.integer(match), as.integer(position)),
            identical(attr(match, "match.length"), as.integer(length))
        )
    }
    for (spelling in c("positive_lookahead", "pla")) {
        expect_match(paste0("a(*", spelling, ":b)"), "ab", 1L, 1L)
        expect_match(paste0("a(*", spelling, ":b)"), "ac", -1L, -1L)
    }
    for (spelling in c("negative_lookahead", "nla")) {
        expect_match(paste0("a(*", spelling, ":c)"), "ab", 1L, 1L)
        expect_match(paste0("a(*", spelling, ":b)"), "ab", -1L, -1L)
    }
    for (spelling in c("positive_lookbehind", "plb")) {
        expect_match(paste0("(*", spelling, ":a)b"), "xab", 3L, 1L)
        expect_match(paste0("(*", spelling, ":a)b"), "xcb", -1L, -1L)
    }
    for (spelling in c("negative_lookbehind", "nlb")) {
        expect_match(paste0("(*", spelling, ":a)b"), "xcb", 3L, 1L)
        expect_match(paste0("(*", spelling, ":a)b"), "xab", -1L, -1L)
    }

    capture <- regexpr("a(*positive_lookahead:(b))", "xab", perl = TRUE)
    stopifnot(
        identical(as.integer(capture), 2L),
        identical(attr(capture, "match.length"), 1L),
        identical(as.integer(attr(capture, "capture.start")), 3L),
        identical(as.integer(attr(capture, "capture.length")), 1L)
    )
    repeated <- gregexpr("a(*positive_lookahead:(b))", "abab", perl = TRUE)[[1L]]
    stopifnot(
        identical(as.integer(repeated), c(1L, 3L)),
        identical(attr(repeated, "match.length"), c(1L, 1L)),
        identical(as.integer(attr(repeated, "capture.start")), c(2L, 4L)),
        identical(as.integer(attr(repeated, "capture.length")), c(1L, 1L))
    )
    stopifnot(
        identical(gsub("a(*positive_lookahead:(b))", "X", "abab", perl = TRUE), "XbXb"),
        identical(gsub("(*positive_lookbehind:(a))b", "X", "abab", perl = TRUE), "aXaX")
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
    expect_invalid("a(*positive_lookahead)", "(*alpha_assertion) not recognized", "")
    expect_invalid("a(*positive_lookahead))", "(*alpha_assertion) not recognized", ")")
    expect_invalid("a(*positive_lookahead?:b)", "(*alpha_assertion) not recognized", ":b)")
    expect_invalid("a(*positive_lookahead-x)zz", "(*alpha_assertion) not recognized", "x)zz")
    expect_invalid("a(*unknown)zz", "(*alpha_assertion) not recognized", "zz")
    expect_invalid("a(*unknown:x)zz", "(*alpha_assertion) not recognized", ":x)zz")
    expect_invalid("a(*positive_lookahead:b", "missing closing parenthesis", "")
    expect_invalid("a(*positive_lookahead:))", "unmatched closing parenthesis", "")
    TRUE
})
