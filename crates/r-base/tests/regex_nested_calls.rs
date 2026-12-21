#![forbid(unsafe_code)]
use r_base::session::{Session, SessionError};
use r_core::eval::{EvalError, RSignal};

const PCRE_PARITY_SCRIPT: &str = r#"
for (p in c("(?<A>a)(?<B>(?&A)b)(?&B)", "(a)((?1)b)(?2)", "(a)((?-2)b)(?-1)", "(?<A>a)(?<B>(?P>A)b)(?P>B)", "(?<A>a)(?<B>\\g<A>b)\\g<B>", "(?<A>a)(?<B>\\g'A'b)\\g'B'")) {
    x <- c("aabab","aaabb","aab","aababab","aabAb")
    stopifnot(identical(grepl(p,x,perl=TRUE),c(TRUE,FALSE,FALSE,TRUE,FALSE)))
    stopifnot(identical(as.integer(regexec(p,x[1],perl=TRUE)[[1]]),c(1L,1L,2L)))
    stopifnot(identical(sub(p,"<\\1,\\2>",x[1],perl=TRUE),"<a,ab>"))
}
p <- "(?<A>[az])(?<B>(?&A)b)(?<C>(?&B)c)(?&C)"
v <- "aabzbczbc"
stopifnot(identical(unname(regmatches(v,regexec(p,v,perl=TRUE))[[1]]),c(v,"a","ab","zbc")))
stopifnot(grepl("(?<B>(?&A)b)(?<A>a)(?&B)","abaab",perl=TRUE))
stopifnot(grepl("(?&B)(?<A>a)(?<B>(?&A)b)","abaab",perl=TRUE))
stopifnot(identical(grepl("(?i:(?<A>a))(?<B>(?&A)b)(?&B)",c("aAbAb","aabAb","aABAB"),perl=TRUE),c(TRUE,TRUE,FALSE)))
stopifnot(identical(grepl("(?<A>a)(?i:(?<B>(?&A)b))(?&B)",c("aaBaB","aAbab","aabAB"),perl=TRUE),c(TRUE,FALSE,FALSE)))
p <- "(?<A>(?<z>a|z))(?<B>(?&A)b)(?&B)+"
v <- "aabzbab"
stopifnot(identical(unname(regmatches(v,regexec(p,v,perl=TRUE))[[1]]),c(v,"a","a","ab")))

# Recursive subroutines: (?R), (?0), (?1), (?+1), (?&name), (?P>name), \g<...>, (?(DEFINE)...)
stopifnot(identical(
    unlist(regmatches("x((a)(b(c)))y", regexec("\\((?:[^()]|(?R))*\\)", "x((a)(b(c)))y", perl = TRUE))),
    "((a)(b(c)))"
))
stopifnot(identical(
    grepl("^(a(?1)?b)$", c("ab", "aabb", "aaabbb", "aab", "abb"), perl = TRUE),
    c(TRUE, TRUE, TRUE, FALSE, FALSE)
))
stopifnot(identical(
    unlist(regmatches("aabb", regexec("^((a)(?1)?b)$", "aabb", perl = TRUE))),
    c("aabb", "aabb", "a")
))
stopifnot(identical(
    unlist(regmatches("abac", regexec("^(a(b|c))(?1)$", "abac", perl = TRUE))),
    c("abac", "ab", "b")
))
stopifnot(identical(
    grepl("^(?<A>a|b(?&A)c)$", c("a", "bac", "bbacc", "bbac"), perl = TRUE),
    c(TRUE, TRUE, TRUE, FALSE)
))
stopifnot(grepl("^(?(DEFINE)(?<A>a(?&A)?b))(?&A)$", "aaabbb", perl = TRUE))
stopifnot(grepl("^(?(DEFINE)(?<A>aa|a))(?&A)a$", "aa", perl = TRUE))
stopifnot(grepl("^(?+1)(a)$", "aa", perl = TRUE))
stopifnot(grepl("^(a\\g<1>?b)$", "aabb", perl = TRUE))
stopifnot(grepl("^(?<A>a\\g<A>?b)$", "aabb", perl = TRUE))
stopifnot(grepl("^(?<A>a\\g'A'?b)$", "aabb", perl = TRUE))
stopifnot(grepl("^(?<A>a(?P>A)?b)$", "aabb", perl = TRUE))
stopifnot(identical(grepl("^((a|b)\\2)(?1)$", c("aabb", "aaba"), perl = TRUE), c(TRUE, FALSE)))
stopifnot(identical(grepl("^(a)(?<B>\\1b)(?&B)$", c("aab", "aabab"), perl = TRUE), c(FALSE, TRUE)))
stopifnot(identical(
    unname(unlist(regmatches("axay", regexec("^(?<B>(a)(x|y))(?&B)$", "axay", perl = TRUE)))),
    c("axay", "ax", "a", "x")
))
stopifnot(grepl("^((?:a(?1)|))$", "aaa", perl = TRUE))

# Left recursion warns with exact PCRE2 nested recursion message and returns FALSE
for (bad in c("(?R)", "(?<A>(?&A)a)", "(?<A>(?&B))(?<B>(?&A))")) {
    warns <- character()
    res <- withCallingHandlers(
        grepl(bad, "a", perl = TRUE),
        warning = function(w) {
            warns <<- c(warns, conditionMessage(w))
            invokeRestart("muffleWarning")
        }
    )
    stopifnot(identical(res, FALSE))
    stopifnot(any(grepl("nested recursion at the same subject position", warns, fixed = TRUE)))
}

# Variable-length script runs and atomic script runs
sr_subjects <- c(
    "abc", "a\u0430", "123", "a123", "a-b", "\u0430\u0431", "a\u0301",
    "\u3042\u30a2\u6f22", "\u3042\uac00", "\u6f22\uac00", "\u3042\u3105", "\u6f22\u3105",
    "1\u0661", "\u0661\u0662", "a\u0661", "\u0627\u0661", "\u06271", "0\uff10",
    "\u0627\u0640", "a\u0640", "\u0915\u0964", "a\u0964", "\ue000\ue001", "a\ue000"
)
sr_expected <- c(
    TRUE, FALSE, TRUE, TRUE, TRUE, TRUE, TRUE,
    TRUE, FALSE, TRUE, FALSE, TRUE,
    FALSE, TRUE, FALSE, TRUE, TRUE, FALSE,
    TRUE, FALSE, TRUE, FALSE, FALSE, FALSE
)
for (verb in c("script_run", "sr", "atomic_script_run", "asr")) {
    stopifnot(identical(grepl(paste0("^(*", verb, ":.+)$"), sr_subjects, perl = TRUE), sr_expected))
}
stopifnot(identical(
    unlist(regmatches("ab\u0430", regexec("^(*sr:.*)(.*)$", "ab\u0430", perl = TRUE))),
    c("ab\u0430", "\u0430")
))
stopifnot(identical(grepl("^(*asr:.*)(.*)$", "ab\u0430", perl = TRUE), FALSE))
stopifnot(identical(grepl("^(*sr:a+)a$", "aa", perl = TRUE), TRUE))
stopifnot(identical(grepl("^(*asr:a+)a$", "aa", perl = TRUE), FALSE))
stopifnot(identical(grepl("^(*sr:ab|a)b$", "ab", perl = TRUE), TRUE))
stopifnot(identical(grepl("^(*asr:ab|a)b$", "ab", perl = TRUE), FALSE))
stopifnot(identical(grepl("^(*asr:a\u0430|a)$", "a", perl = TRUE), TRUE))
stopifnot(identical(grepl("^(*asr:a\u0430|a)\u0430$", "a\u0430", perl = TRUE), FALSE))
stopifnot(identical(grepl("^(*sr:a\u0430|a)\u0430$", "a\u0430", perl = TRUE), TRUE))

# Restricted caseless backreferences
stopifnot(identical(
    grepl("(?ir)(.)\\1", c("kk", "kK", "Kk", "k\u212a", "\u212ak", "\u212a\u212a", "ss", "sS", "s\u017f", "\u017fs", "\u017f\u017f", "\u00e9\u00c9", "\u00c9\u00e9", "\u03c9\u2126", "\u03a9\u2126", "\u00c5\u212b"), perl = TRUE),
    c(TRUE, TRUE, TRUE, FALSE, FALSE, TRUE, TRUE, TRUE, FALSE, FALSE, TRUE, TRUE, TRUE, TRUE, TRUE, TRUE)
))
stopifnot(identical(grepl("(?ir)(?<x>..)\\k<x>", c("kskS", "ks\u212as", "k\u00e9K\u00c9"), perl = TRUE), c(TRUE, FALSE, TRUE)))
stopifnot(identical(grepl("(?i)(.)(?r:\\1)", c("kK", "k\u212a", "\u212a\u212a"), perl = TRUE), c(TRUE, FALSE, TRUE)))
stopifnot(identical(grepl("(?ir)(.)(?-r:\\1)", c("kK", "k\u212a", "s\u017f"), perl = TRUE), c(TRUE, TRUE, TRUE)))
stopifnot(identical(grepl("(?r)(.)(?i:\\1)", c("kK", "k\u212a", "\u00e9\u00c9"), perl = TRUE), c(TRUE, FALSE, TRUE)))
stopifnot(identical(grepl("(?ir)(?<x>.)(?P=x)", c("kK", "k\u212a", "\u017f\u017f"), perl = TRUE), c(TRUE, FALSE, TRUE)))
stopifnot(identical(grepl("(?ir)(.)\\g{1}", c("kK", "k\u212a", "\u00e9\u00c9"), perl = TRUE), c(TRUE, FALSE, TRUE)))
stopifnot(identical(grepl("(?ir)^((k)(?1)?\\2)$", c("kKKk", "kK\u212ak"), perl = TRUE), c(TRUE, FALSE)))
"#;

#[test]
fn nested_calls_restore_captures_and_definition_flags() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(PCRE_PARITY_SCRIPT)
        .unwrap();
}

#[test]
fn recursive_subroutine_respects_session_memory_cap_and_recovers() {
    let mut session = Session::try_new().expect("initialize session");
    let baseline = session.heap.payload_bytes();
    session.heap.limits.memory_cap_bytes = Some(baseline + 32 * 1024);
    let err = session
        .eval_script(
            r#"grepl("^(a(?1)?b)$", paste0(strrep("a", 200), strrep("b", 200)), perl = TRUE)"#,
        )
        .unwrap_err();
    assert!(
        matches!(
            err,
            SessionError::Eval(RSignal::Error(ref err))
                if matches!(
                    err.as_ref(),
                    EvalError::TypeError("memory limit exceeded") | EvalError::Condition(_)
                )
        ),
        "unexpected error: {err:?}"
    );
    session.heap.limits.memory_cap_bytes = None;
    session
        .eval_script(r#"stopifnot(grepl("^(a(?1)?b)$", "aabb", perl = TRUE))"#)
        .unwrap();
}
