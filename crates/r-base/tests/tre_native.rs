#![forbid(unsafe_code)]
use r_base::session::Session;
use r_core::locale::NativeEncoding;

#[test]
fn tre_distinguishes_native_bytes_wide_diagnostics_and_agrep_substitution() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = NativeEncoding::Ascii;
    let result = session.eval_full(
        r#"
        native <- rawToChar(as.raw(c(206,177)))
        marked <- intToUtf8(945)
        p <- "[[:alpha:]]"
        stopifnot(identical(grep(p,c("a",native)),1:2))
        withCallingHandlers(
          stopifnot(identical(grep(p,c("a",native,marked)),1L)),
          warning=function(w) {
              cat(conditionMessage(w),"\n",sep="")
              invokeRestart("muffleWarning")
          })
        stopifnot(identical(agrep(p,c("a",native,marked),fixed=FALSE,max.distance=0),1:2))
    "#,
    );
    assert_eq!(result.error, None);
    assert_eq!(
        result.stdout,
        "unable to translate '<ce><b1>' to a wide string\ninput string 2 is invalid\n"
    );
    assert!(result.stderr.is_empty());
}

#[test]
fn c_locale_native_regex_positions_are_distinct_from_explicit_byte_attributes() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = NativeEncoding::Ascii;
    session
        .eval_script(
            r#"
        native <- rawToChar(as.raw(c(206,177)))
        marked <- intToUtf8(945)
        plain <- regexpr("[^[:alnum:]]",native)
        stopifnot(identical(as.integer(plain),2L), is.null(attr(plain,"useBytes")),
                  identical(as.integer(gregexpr(".",native)[[1]]),1:2))
        z <- suppressWarnings(regexpr(".",c(native,marked)))
        stopifnot(identical(as.integer(z),c(-1L,1L)))
        err <- tryCatch(suppressWarnings(regexec(".",c(native,marked))),error=conditionMessage)
        stopifnot(identical(err,"input string 1 is invalid in this locale"))
    "#,
        )
        .unwrap();
}

#[test]
fn substitution_class_escapes_follow_tre_instead_of_unicode_decimal_digits() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = NativeEncoding::Utf8;
    session
        .eval_script(
            r#"
        arabic <- intToUtf8(0x662L)
        stopifnot(identical(gsub("\\d", "X", arabic), arabic),
                  identical(sub("\\D", "X", arabic), "X"))
    "#,
        )
        .unwrap();
    session.heap.io.native_encoding = NativeEncoding::Ascii;
    session
        .eval_script(
            r#"
        em <- intToUtf8(0x2003L)
        stopifnot(identical(gsub("\\s", "X", em), em),
                  identical(sub("\\S", "X", em), "X"))
    "#,
        )
        .unwrap();
}

#[test]
fn gregexec_reslices_unmarked_native_text_in_the_original_units() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.io.native_encoding = NativeEncoding::Ascii;
    session
        .eval_script(
            r#"
        native <- rawToChar(as.raw(c(206,177)))
        z <- substring(native,1:2,1:2)
        stopifnot(identical(charToRaw(z[1]),as.raw(206)),
                  identical(charToRaw(z[2]),as.raw(177)),
                  all(Encoding(z)=="unknown"),
                  identical(as.integer(gregexec(".", native)[[1]]),1:2))
    "#,
        )
        .unwrap();
    session.heap.io.native_encoding = NativeEncoding::Utf8;
    session.eval_script(r#"
        one <- substr(native,1,1)
        stopifnot(identical(Encoding(one),"unknown"), identical(charToRaw(one),charToRaw(native)))
        bad <- rawToChar(as.raw(c(97,255,98)))
        stopifnot(identical(substr(bad,1,1),"a"),
                  identical(tryCatch(substr(bad,2,2),error=conditionMessage),"invalid multibyte string at '<ff>b'"))
    "#).unwrap();
}

#[test]
fn caseless_word_lists_fit_the_tagged_search_budget() {
    Session::try_new().expect("initialize session").eval_script(r#"
        pattern <- "^(a|an|and|are|as|at|be|but|by|en|for|if|in|is|nor|not|of|on|or|per|so|the|to|v[.]?|via|vs[.]?|from|into|than|that|with)$"
        stopifnot(identical(grepl(pattern, c("THE","from","Vs.","notable"), ignore.case=TRUE),
                            c(TRUE,TRUE,TRUE,FALSE)))
        stopifnot(identical(tools::toTitleCase("a tale of two cities"), "a Tale of Two Cities"))
    "#).unwrap();
}

#[test]
fn tre_word_boundaries_do_not_consume_literal_letters() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        x <- c("cannot do", "cannotb", "cannot!", "cannot", "cannot3")
        boundary <- c(TRUE,FALSE,TRUE,TRUE,FALSE)
        stopifnot(identical(grepl("cannot\\b",x),boundary),
                  identical(grepl("cannot\\B",x),!boundary),
                  grepl("cannot\\b.* data frame","cannot xtfrm data frames"),
                  grepl("cannot\\\\b","cannot\\b"))
    "#,
        )
        .unwrap();
}

#[test]
fn tre_word_assertions_share_zero_width_semantics_across_searches() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
        e <- tryCatch(`!`(), error=identity)
        stopifnot(grepl("0 argument.*\\<1", conditionMessage(e)))
        x <- c("A1"," 1","1?","1A","_1","?", "", "Ω1")
        stopifnot(identical(grepl("\\<1",x), c(FALSE,TRUE,TRUE,TRUE,FALSE,FALSE,FALSE,FALSE)),
                  identical(as.integer(regexpr("1\\>",x)), c(2L,2L,1L,-1L,2L,-1L,-1L,2L)),
                  identical(sub("(\\<1)","[\\1]"," 1x")," [1]x"),
                  identical(agrep("\\<1",x,max.distance=0,fixed=FALSE),c(2L,3L,4L)),
                  all(grepl("^\\b",x)), !any(grepl("^\\B",x)),
                  grepl("a\\B_", "a_"), !grepl("a\\B_", "a _"))
        stopifnot(identical(gsub("\\<", "#", "abcd"), "#a#b#c#d"),
                  identical(gsub("\\b", "#", "abcd"), "#a#b#c#d#"),
                  identical(gsub("^\\b", "#", "abcd"), "#abcd"),
                  identical(as.integer(gregexpr("\\B", "abcd")[[1]]), c(2L,4L)))
    "##,
        )
        .unwrap();
}
