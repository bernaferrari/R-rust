#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn pcre_code_units_preserve_partial_utf8_matches_and_suffixes() {
    Session::try_new().expect("initialize session").eval_script(r#"
        for (replacement in c("\\U\\1","\\L\\1")) {
            msg <- tryCatch(sub("(\\C)", replacement, "é", perl=TRUE), error=conditionMessage)
            stopifnot(identical(charToRaw(msg), c(charToRaw("invalid input '"),as.raw(195L),charToRaw("' in 'utf8towcs'"))))
        }
        z <- c("a","é","你","🙂")
        stopifnot(identical(grepl("^\\C$",z,perl=TRUE),c(TRUE,FALSE,FALSE,FALSE)),
                  identical(grepl("^\\C.$",z,perl=TRUE),c(FALSE,TRUE,TRUE,TRUE)))
        m <- gregexpr("(\\C)(\\C)", "🙂", perl=TRUE)[[1L]]
        stopifnot(identical(as.integer(m),1:2),
                  identical(attr(m,"match.length"),c(1L,2L)),
                  identical(as.integer(attr(m,"capture.start")),c(1L,2L,2L,2L)),
                  all(attr(m,"capture.length")==1L))
        m <- gregexpr("\\C", "🙂a", perl=TRUE,useBytes=TRUE)[[1L]]
        stopifnot(identical(as.integer(m),1:5), all(attr(m,"match.length")==1L))
        m <- regexec("\\C(.)","你a",perl=TRUE)[[1L]]
        stopifnot(identical(as.integer(m),1:2),identical(attr(m,"match.length"),c(1L,2L)))
        stopifnot(identical(gsub("\\C","_","éa",perl=TRUE),"___"),
                  identical(charToRaw(sub("\\C","_","éa",perl=TRUE)),as.raw(c(95L,169L,97L))),
                  identical(charToRaw(sub("(\\C)(.)","[\\1]","éa",perl=TRUE)),as.raw(c(91L,195L,93L,97L))))
        stopifnot(identical(strsplit("🙂a","^\\C",perl=TRUE)[[1L]],rep("",5L)),
                  identical(charToRaw(strsplit("你","\\C{2}",perl=TRUE)[[1L]][2L]),as.raw(160L)))
        warn <- function(p) tryCatch(grepl(p,"é",perl=TRUE), warning=conditionMessage)
        stopifnot(identical(warn("[\\C]"),"PCRE pattern compilation error\n\t'escape sequence is invalid in character class'\n\tat ']'"),
                  identical(warn("(?<=\\C)a"),"PCRE pattern compilation error\n\t'\\C is not allowed in a lookbehind assertion in UTF-8 mode'\n\tat '(?<=\\C)a'"),
                  grepl("(?<=\\C)a","ba",perl=TRUE), grepl("\\Q\\C\\E","\\C",perl=TRUE))
    "#).unwrap();
}

#[test]
fn scalar_limits_and_leading_byte_constraints_follow_active_pcre_mode() {
    Session::try_new().expect("initialize session").eval_script(r#"
        warn <- function(pattern, x) tryCatch(grepl(pattern,x,perl=TRUE), warning=conditionMessage)
        stopifnot(identical(warn("\\N{U+0041}","A"),
            "PCRE pattern compilation error\n\t'\\N{U+dddd} is supported only in Unicode (UTF) mode'\n\tat ''"),
            identical(warn("\\x{100}","a"),
            "PCRE pattern compilation error\n\t'character code point value in \\x{} or \\o{} is too large'\n\tat '}'"),
            grepl("(*UTF)\\N{U+0041}","A",perl=TRUE),
            grepl("\\x{100}","Ā",perl=TRUE))
        positions <- function(p) as.integer(gregexpr(p,"éa",perl=TRUE)[[1L]])
        stopifnot(identical(positions("(?=é)|(?=[^xy])"),1:2),
                  identical(positions("(?=é)|(?=[^x])"),c(1L,2L,2L)),
                  identical(positions("(?=é)|\\Q©\\E"),1L),
                  identical(positions("(?=é)|\\251"),1L),
                  identical(positions("(*NO_START_OPT)(?=é)|(?=©)"),1L),
                  identical(positions("(*NO_START_OPT)(?=é)|(?=[©®])"),1:2))
    "#).unwrap();
}

#[test]
fn pcre_ranges_negation_and_character_types_preserve_atom_boundaries() {
    Session::try_new().expect("initialize session").eval_script(r#"
        stopifnot(identical(grepl("^[^a]+$", c("x", "xa", "xx", "ax"),perl=TRUE),c(TRUE,FALSE,TRUE,FALSE)))
        for(p in c("[\\x{80}-\\x{ff}]","[\\N{U+0080}-\\N{U+00ff}]", "[\\x80-\\xff]"))
            stopifnot(identical(grepl(p,c("x","é","Ā"),perl=TRUE),c(FALSE,TRUE,FALSE)))
        warn <- function(p) tryCatch(grepl(p,"é",perl=TRUE),warning=conditionMessage)
        stopifnot(identical(warn("[ÿ-Áx]"),"PCRE pattern compilation error\n\t'range out of order in character class'\n\tat 'x]'"),
                  identical(warn("[a-\\d]"),"PCRE pattern compilation error\n\t'invalid range in character class'\n\tat ']'"))
        for(p in c("\\W","\\S","\\D","\\X","[^a]","[A-ÿ]","\\P{L}")) {
            stopifnot(identical(charToRaw(sub(paste0("\\C",p),"","🙂a",perl=TRUE)),as.raw(c(153,130,97))))
        }
        stopifnot(identical(sub("\\C.","","🙂a",perl=TRUE),"a"),
                  identical(sub("\\C[©]","","éa",perl=TRUE),"éa"),
                  identical(sub("\\C[©®]","","éa",perl=TRUE),"a"))
    "#).unwrap();
}

#[test]
fn pcre_empty_matches_resume_at_utf8_code_units_and_scalar_escapes_allow_blanks() {
    Session::try_new().expect("initialize session").eval_script(r#"
        for(p in c("\\H","\\V","\\X","[^a]")) {
            m <- gregexpr(paste0("(?=🙂)|",p),"🙂c",perl=TRUE)[[1L]]
            stopifnot(identical(as.integer(m),c(1L,2L,2L,2L,2L)),
                      identical(attr(m,"match.length"),c(0L,1L,1L,1L,1L)))
        }
        m <- gregexpr("(?=🙂)|.","🙂c",perl=TRUE)[[1L]]
        stopifnot(identical(as.integer(m),c(1L,2L,2L)),identical(attr(m,"match.length"),c(0L,3L,1L)))
        for(p in c("\\x{ 41 }","\\x{\t41}","[\\x{ 41 }-\\x{ 45 }]","\\N{U+41 }"))
            stopifnot(grepl(p,"éA",perl=TRUE))
    "#).unwrap();
}

#[test]
fn byte_mode_projects_captures_across_block_boundaries_and_lookaround() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
for (k in c(0L, 1L, 15L, 31L, 32L, 33L, 63L, 64L, 65L, 129L)) {
    prefix <- strrep("a", k)
    x <- paste0(prefix, "éxbéxb")
    for (p in c("(?<=é)(x)(?=b)", "(x)", "(x)|(z)")) {
        y <- gsub(p, "[\\1]", x, perl=TRUE, useBytes=TRUE)
        stopifnot(identical(charToRaw(y), charToRaw(paste0(prefix, "é[x]bé[x]b"))))
    }
    z <- gsub("(?<=(é))x(?=(b))", "\\2\\1", x, perl=TRUE, useBytes=TRUE)
    stopifnot(identical(charToRaw(z), charToRaw(paste0(prefix, "ébébébéb"))))
}

    for (k in c(16L, 32L, 64L, 257L)) {
        x <- strrep("é", k)
        stopifnot(identical(charToRaw(gsub("(é)", "[\\1]", x, perl=TRUE, useBytes=TRUE)),
                            charToRaw(strrep("[é]", k))))
    }
"##,
        )
        .expect("byte-mode global matching preserves original bytes");
}
