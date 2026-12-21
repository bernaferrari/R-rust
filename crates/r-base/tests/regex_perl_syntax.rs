#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn pcre_classes_codepoints_and_extended_graphemes_match_gnu() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        x <- c("a", "é", "你", "🙂", "á", "👩‍💻", "🇵🇹", "\r\n", "각", "क्क",
               "1️⃣", "👍🏼", "🏴‍☠️", "a\u200db", "\u0600x", "\r", "\n", "ᄀᄀ", "ᅡᆨ", "ᆨᆨ")
        stopifnot(all(attr(regexpr("\\X",x,perl=TRUE),"match.length") ==
                      c(1,1,1,1,2,3,2,2,3,2,3,2,4,2,2,1,1,2,2,2)))
        stopifnot(!grepl("\\X\\p{M}", "é", perl=TRUE))
        z <- c("A", " ", "\t", "\v", "\u00a0", "\u180e", "\u2028", "1")
        stopifnot(identical(grep("\\h",z,perl=TRUE), c(2L,3L,5L,6L)),
                  identical(grep("[\\v]",z,perl=TRUE), c(4L,7L)),
                  identical(grepl("\\H",z,perl=TRUE), !grepl("[\\h]",z,perl=TRUE)))
        stopifnot(grepl("\\N{U+00E9}","é",perl=TRUE),
                  grepl("[\\N{U+002E}]","é.b",perl=TRUE),
                  !grepl("(?s)\\N","\n",perl=TRUE))
        stopifnot(grepl("\\p{Greek}", "\u0301", perl=TRUE),
                  !grepl("\\p{sc=Greek}", "\u0301", perl=TRUE),
                  grepl("\\p{L&}", "É", perl=TRUE),
                  grepl("[\\p{Xwd}]", "_", perl=TRUE),
                  !grepl("\\p{Xan}", "_", perl=TRUE))
    "#,
        )
        .unwrap();
}

#[test]
fn pcre_compile_warning_reasons_and_suffixes_match_gnu() {
    Session::try_new().expect("initialize session").eval_script(r#"
        check <- function(pattern, reason, at) {
            seen <- character()
            err <- withCallingHandlers(tryCatch(regexpr(pattern,"ab",perl=TRUE),error=conditionMessage),
                warning=function(w) {
                    seen <<- c(seen,conditionMessage(w))
                    invokeRestart("muffleWarning")
                })
            stopifnot(identical(err,paste0("invalid regular expression '",pattern,"'")),
                      identical(seen,paste0("PCRE pattern compilation error\n\t'",reason,"'\n\tat '",at,"'")))
        }
        stopifnot(grepl("(?x)a#\\q","a",perl=TRUE),
                  grepl("(?x)a#\\x","a",perl=TRUE),
                  grepl("(?x:a#\\q\n)b","ab",perl=TRUE))
        check("(?<=a+)b", "length of lookbehind assertion is not limited","(?<=a+)b")
        check("(?<=a{1,256})b", "branch too long in variable-length lookbehind assertion","(?<=a{1,256})b")
        check("(?=a\\K)b", "\\K is not allowed in lookarounds (but see PCRE2_EXTRA_ALLOW_LOOKAROUND_BSK)", "")
        check("[\\q]", "unrecognized character follows \\", "]")
        check("(?P<1>a)", "subpattern name must start with a non-digit", ">a)")
        check("(?<a>a)|(?<a>b)", "two named subpatterns have the same name (PCRE2_DUPNAMES not set)", "b)")
        check("\\k<missing>", "reference to non-existent subpattern", "missing>")
        check("(?q)", "unrecognized character after (? or (?-", ")")
        stopifnot(grepl("(?<=a{1,2})b","aab",perl=TRUE),
                  grepl("(?<=a|bc)b","bcb",perl=TRUE),
                  grepl("(?<=a{256})b", paste0(strrep("a",256), "b"), perl=TRUE))
    "#).unwrap();
}

#[test]
fn branch_reset_and_duplicate_names_keep_logical_capture_slots() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        m <- regexpr("(?|a(b)|c(d)(e))(f)", c("abf","cdef","x"), perl=TRUE)
        stopifnot(identical(as.integer(attr(m,"capture.start")), c(2L,2L,-1L,0L,3L,-1L,3L,4L,-1L)))
        m <- regexpr("(?|a(?<t>b)|c(?<t>d))",c("ab","cd"),perl=TRUE)
        stopifnot(identical(attr(m,"capture.names"),"t"),
                  identical(as.integer(attr(m,"capture.start")),c(2L,2L)))
        m <- regexpr("(?J)(?<t>a)|(?<t>b)",c("a","b"),perl=TRUE)
        stopifnot(identical(attr(m,"capture.names"),c("t","t")),
                  identical(as.integer(attr(m,"capture.start")),c(1L,0L,0L,1L)))
        stopifnot(identical(gsub("(?|a(b)|c(d))","<\\1>","ab cd",perl=TRUE),"<b> <d>"))
    "#,
        )
        .unwrap();
}

#[test]
fn subroutine_calls_restore_captures_while_relative_references_compare_text() {
    Session::try_new().expect("initialize session").eval_script(r#"
        for (p in c("([ab])(?1)", "([ab])\\g<1>", "(?<x>[ab])(?&x)")) {
            m <- regexpr(p,c("aa","ab","ba","bb"),perl=TRUE)
            stopifnot(all(m == 1L), all(attr(m,"capture.start") == 1L))
        }
        for (p in c("([ab])\\g{-1}", "([ab])\\g{1}", "(?|(a)|(b))\\1")) {
            stopifnot(identical(grepl(p,c("aa","ab","ba","bb"),perl=TRUE),c(TRUE,FALSE,FALSE,TRUE)))
        }
        stopifnot(grepl("\\251","©",perl=TRUE),grepl("\\077","?",perl=TRUE),grepl("\\12","\n",perl=TRUE))
    "#).unwrap();
}

#[test]
fn closed_subroutines_restore_nested_captures_and_reject_zero_references() {
    Session::try_new().expect("initialize session").eval_script(r#"
        for (p in c("((a|b))(?1)", "(?<outer>(?<inner>a|b))(?&outer)", "(?<outer>(?<inner>a|b))\\g<outer>")) {
            m <- regexpr(p,c("aa","ab","ba","bb"),perl=TRUE)
            stopifnot(all(m == 1L), all(attr(m,"match.length")==2L),
                      identical(dim(attr(m,"capture.start")),c(4L,2L)),
                      all(attr(m,"capture.start")==1L),all(attr(m,"capture.length")==1L))
        }
        stopifnot(identical(grepl("^((a|b))(?1)\\2$", c("aba","abb","baa","bab"),perl=TRUE),c(TRUE,FALSE,FALSE,TRUE)))
        warn <- function(p) tryCatch(grepl(p,"a",perl=TRUE),warning=conditionMessage)
        for(p in c("\\g0","(a)\\g{0}","\\g{00}"))
            stopifnot(identical(warn(p),"PCRE pattern compilation error\n\t'reference to non-existent subpattern'\n\tat ''"))
        stopifnot(identical(warn("\\g{-0}"),"PCRE pattern compilation error\n\t'a relative value of zero is not allowed'\n\tat '{-0}'"))
    "#).unwrap();
}

#[test]
fn pcre_braced_octal_and_control_escapes_match_gnu_diagnostics() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = r_core::locale::NativeEncoding::Utf8;
    session
        .eval_script(
            r#"
        stopifnot(
            grepl("\\o{141}", "a", perl = TRUE),
            grepl("\\o{351}", "\u00e9", perl = TRUE),
            grepl("\\o{ 141 }", "a", perl = TRUE),
            grepl("[\\o{141}-\\o{143}]", "b", perl = TRUE),
            grepl("\\cA", "\x01", perl = TRUE),
            grepl("\\ca", "\x01", perl = TRUE),
            grepl("\\c[", "\x1b", perl = TRUE),
            grepl("\\c?", "\x7f", perl = TRUE),
            grepl("[\\c]]", "\x1d", perl = TRUE),
            grepl("[\\cA-\\cC]", "\x02", perl = TRUE),
            grepl("(?x)\\c ", "\x60", perl = TRUE),
            grepl("(*LIMIT_MATCH=5)\\o{141}", "a", perl = TRUE)
        )
        warn <- function(p, useBytes = FALSE) {
            tryCatch(grepl(p, "a", perl = TRUE, useBytes = useBytes), warning = conditionMessage)
        }
        stopifnot(
            identical(warn("\\o{}"), "PCRE pattern compilation error\n\t'digits missing after \\x or in \\x{} or \\o{} or \\N{U+}'\n\tat '}'"),
            identical(warn("\\o{"), "PCRE pattern compilation error\n\t'digits missing after \\x or in \\x{} or \\o{} or \\N{U+}'\n\tat ''"),
            identical(warn("\\o{8}"), "PCRE pattern compilation error\n\t'non-octal character in \\o{} (closing brace missing?)'\n\tat '}'"),
            identical(warn("\\o{77777777}"), "PCRE pattern compilation error\n\t'character code point value in \\x{} or \\o{} is too large'\n\tat '}'"),
            identical(warn("\\o{400}", useBytes = TRUE), "PCRE pattern compilation error\n\t'character code point value in \\x{} or \\o{} is too large'\n\tat '}'"),
            identical(warn("\\o"), "PCRE pattern compilation error\n\t'missing opening brace after \\o'\n\tat ''"),
            identical(warn("\\o1"), "PCRE pattern compilation error\n\t'missing opening brace after \\o'\n\tat '1'"),
            identical(warn("\\c"), "PCRE pattern compilation error\n\t'\\c at end of pattern'\n\tat ''"),
            identical(warn("\\c\u00e9a"), "PCRE pattern compilation error\n\t'\\c must be followed by a printable ASCII character'\n\tat 'a'")
        )
    "#,
        )
        .unwrap();
}
