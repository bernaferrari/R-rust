use r_base::session::Session;

#[test]
fn original_reg_tests_1d_alternation() {
    let code = r#"
chvec <- c(".BCD", "yz", "AB", "wyz")
patt <- "ABC|xyz"
stopifnot(identical(c(list(0L[0]), rep(list(1:4), 2)),
    lapply(0:2, function(m) agrep(patt, chvec, max.distance=m, fixed=FALSE))
))
"#;
    assert_eq!(
        Session::try_new()
            .expect("initialize session")
            .eval_script(code)
            .unwrap(),
        ""
    );
}

#[test]
fn approximate_ere_matches_the_pinned_gnu_matrix() {
    let code = r#"
chvec <- c(".BCD","yz","AB","wyz","xyyz","ABC","z","a.b","a|b","",NA)
for(pat in c("ABC|xyz","^(ABC|xyz)$","^a.b$","a\\|b","(AB|xy)+z","^A[BC]{1,2}","[xy]+z$","[^a]B","A.*D")) {
 for(m in c(0,1,2)) cat(pat, m, agrep(pat, chvec, max.distance=m, fixed=FALSE), "\n")
}
count <- 0L
pattern <- function() {count <<- count+1L; "ABC|xyz"}
print(agrepl(pattern(),chvec, max.distance=1,fixed=FALSE))
print(count)
"#;
    assert_eq!(
        Session::try_new()
            .expect("initialize session")
            .eval_script(code)
            .unwrap(),
        concat!(
            "ABC|xyz 0 6 \n",
            "ABC|xyz 1 1 2 3 4 5 6 \n",
            "ABC|xyz 2 1 2 3 4 5 6 7 \n",
            "^(ABC|xyz)$ 0 6 \n",
            "^(ABC|xyz)$ 1 2 3 4 5 6 \n",
            "^(ABC|xyz)$ 2 2 3 4 5 6 7 \n",
            "^a.b$ 0 8 9 \n",
            "^a.b$ 1 8 9 \n",
            "^a.b$ 2 2 3 4 6 7 8 9 \n",
            "a\\|b 0 9 \n",
            "a\\|b 1 8 9 \n",
            "a\\|b 2 8 9 \n",
            "(AB|xy)+z 0  \n",
            "(AB|xy)+z 1 2 3 4 5 6 \n",
            "(AB|xy)+z 2 1 2 3 4 5 6 7 \n",
            "^A[BC]{1,2} 0 3 6 \n",
            "^A[BC]{1,2} 1 1 3 6 \n",
            "^A[BC]{1,2} 2 1 2 3 4 5 6 7 8 9 10 \n",
            "[xy]+z$ 0 2 4 5 \n",
            "[xy]+z$ 1 2 4 5 7 \n",
            "[xy]+z$ 2 1 2 3 4 5 6 7 8 9 10 \n",
            "[^a]B 0 1 3 6 \n",
            "[^a]B 1 1 2 3 4 5 6 7 8 9 \n",
            "[^a]B 2 1 2 3 4 5 6 7 8 9 10 \n",
            "A.*D 0  \n",
            "A.*D 1 1 3 6 \n",
            "A.*D 2 1 2 3 4 5 6 7 8 9 10 \n",
            " [1]  TRUE  TRUE  TRUE  TRUE  TRUE  TRUE FALSE FALSE FALSE FALSE FALSE\n",
            "[1] 1\n",
        )
    );
}

#[test]
fn matched_options_names_bounds_and_gc_follow_gnu() {
    let code = r#"
xx <- c(a="ab", b="abc", c="axc", d="a|b", e="ABC", f="aaa", g=NA_character_, h="")
p <- function(x) tryCatch(cat(typeof(x),"|",paste(x,collapse=","),"|",paste(names(x),collapse=","),"\n",sep=""),error=function(e)cat("error|",conditionMessage(e),"\n",sep=""))
p(agrep("abc",xx,0,NULL,TRUE,TRUE,FALSE,FALSE))
p(agrepl("a|b",xx,0,NULL,TRUE,FALSE,FALSE))
p(agrep(fixed=FALSE,max.distance=0,x=xx,pattern="a|b",value=TRUE))
p(agrep("abc",xx,max.distance=1,costs=c(substitutions=2)))
p(agrep("abc",xx,max.distance=list(cost=1,deletions=0)))
p(agrep(NA_character_,xx))
p(agrepl(NA_character_,xx))
p(agrepl("abc",xx))
p(agrep("",xx))
p(agrep("(",xx,fixed=FALSE))
p(agrep("abc",xx,-1))
p(agrep("abc",xx,0,costs=c(-1,1,1)))
p(agrep("a|b",xx,max.distance=0,fixed=FALSE))
n <- 0L
once <- function(x) { n <<- n + 1L; gc(); x }
p(agrep(once("abc"),once(xx),value=once(TRUE),fixed=once(FALSE),max.distance=once(0)))
p(n)
p(agrep("A|B",xx,max.distance=0,fixed=FALSE,ignore.case=TRUE,value=TRUE))
p(agrep("A|B",xx,max.distance=0,fixed=TRUE,ignore.case=TRUE,value=TRUE))
p(agrep("^[[:alpha:]]{3}$",xx,max.distance=0,fixed=FALSE))
p(agrep("^(a?)*$",xx,max.distance=0,fixed=FALSE))
"#;
    assert_eq!(
        Session::try_new()
            .expect("initialize session")
            .eval_script(code)
            .unwrap(),
        concat!(
            "character|abc,ABC|b,e\n",
            "logical|TRUE,TRUE,TRUE,TRUE,TRUE,TRUE,FALSE,FALSE|\n",
            "character|ab,abc,axc,a|b,aaa|a,b,c,d,f\n",
            "integer|1,2|\n",
            "integer|1,2,3|\n",
            "integer|NA,NA,NA,NA,NA,NA,NA,NA|\n",
            "integer|NA,NA,NA,NA,NA,NA,NA,NA|\n",
            "logical|TRUE,TRUE,TRUE,FALSE,FALSE,FALSE,FALSE,FALSE|\n",
            "error|'pattern' must be a non-empty character string\n",
            "error|regcomp error:  'Missing ')''\n",
            "error|match distance components must be non-negative\n",
            "error|cost components must be non-negative\n",
            "integer|1,2,3,4,6|\n",
            "character|abc|b\n",
            "integer|5|\n",
            "character|ab,abc,axc,a|b,ABC,aaa|a,b,c,d,e,f\n",
            "character|a|b|d\n",
            "integer|2,3,5,6|\n",
            "integer|6,8|\n",
        )
    );
}

#[test]
fn rejects_excessive_nesting_and_count_expansion_before_large_allocations() {
    let mut session = Session::try_new().expect("initialize session");
    for pattern in [
        "((x{255}){255}){255}".to_owned(),
        "(((){255}){255}){255}".to_owned(),
        format!("{}x{}", "(".repeat(4000), ")".repeat(4000)),
    ] {
        let code = format!("agrep('{pattern}', 'x', fixed=FALSE)");
        assert!(session.eval_script(&code).is_err());
    }
    assert_eq!(
        session
            .eval_script("agrep('a|b', c('a','b'), fixed=FALSE)")
            .unwrap(),
        "[1] 1 2\n"
    );
}

#[test]
fn zero_cost_uses_exact_matching_and_flags_follow_aslogical() {
    let code = r#"
x <- c("abc","Abc","axc","a|b","xxx")
print(agrep("abc", x, 0, costs=c(substitutions=0)))
print(agrep("abc", x, 0, ignore.case=NA, value=NA))
print(agrep("a|b", x, 0, fixed=NA, useBytes=NA))
print(agrep("abc", x, 0, ignore.case=c(TRUE,FALSE)))
print(agrep("abc", x, 0, ignore.case="T"))
"#;
    assert_eq!(
        Session::try_new()
            .expect("initialize session")
            .eval_script(code)
            .unwrap(),
        "[1] 1\n[1] 1\n[1] 4\n[1] 1 2\n[1] 1 2\n"
    );
}

#[test]
fn backreferences_only_match_when_tre_selects_its_exact_engine() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- c("abc", "ab", "aa", "a1")
stopifnot(identical(agrep("(a)\\1", x, 0, fixed=FALSE), 3L),
          identical(agrep("(a)\\1", x, 1, fixed=FALSE), integer()))
"#,
        )
        .unwrap();
}

#[test]
fn posix_substitution_advances_without_reanchoring_or_repeating_endpoints() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
inputs <- c("baaaac", "aaab", "a", "abc", "", "aaa", "aaaabaaac", "zz")
expected <- c("xbxcx","xbx","x","xbxcx","x","x","xbxcx","xzxzx")
for (bytes in c(FALSE,TRUE)) {
    stopifnot(identical(gsub("a*", "x", inputs, useBytes=bytes), expected),
              identical(gsub("^12", "x", "1212", useBytes=bytes), "x12"),
              identical(gsub("(a*)", "<\\1>", "baaaac", useBytes=bytes), "<>b<aaaa>c<>"),
              identical(gsub("", "x", "abc", useBytes=bytes), "xaxbxcx"))
}
stopifnot(identical(gsub("a*", "x", "éaaaβ"), "xéxβx"),
          identical(gsub("(a)", "[\\1]", "AaBA", ignore.case=TRUE), "[A][a]B[A]"),
          identical(gsub("^a|b", "x", "aaab"), "xaax"),
          identical(gsub("a", NA_character_, c("a","b")), c(NA_character_,"b")))
"#,
        )
        .expect("posix substitution advances without reanchoring or repeating endpoints");
}

#[test]
fn regmatches_replacement_uses_empty_and_inverted_partitions() {
    Session::try_new().expect("initialize session")
        .eval_script(
            r#"
x <- c(first="a12b3", second="xyz", third="4")
m <- gregexpr("[0-9]+", x)
stopifnot(identical(regmatches(x,m,invert=TRUE),list(first=c("a","b",""),second="xyz",third=c("",""))))
regmatches(x,m) <- list(c("X","Y"))
stopifnot(identical(x,c(first="aXbY", second="xyz", third="X")))
y <- c("abc","xyz","123")
regmatches(y,regexpr("a|2",y)) <- "A"
stopifnot(identical(y,c("Abc","xyz","1A3")))
regmatches(y,regexpr("A",y),invert=TRUE) <- list(c("<",">"))
stopifnot(identical(y,c("<A>","<","<A>")))
stopifnot(as.personList("Roeland Lastname")[[1]]$given[1] == "Roeland")
"#,
        )
        .expect("regmatches replacement uses empty and inverted partitions");
}
