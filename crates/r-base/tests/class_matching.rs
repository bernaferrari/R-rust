#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn posixlt_matches_rows_before_promoting_lists_to_text() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
d <- as.POSIXlt("2018-01-01", tz="UTC")
stopifnot(identical(match(0,d), NA_integer_),
          identical(match(d,0), NA_integer_),
          identical(match(d,d), 1L),
          identical(match(d,integer()), rep(NA_integer_,11L)),
          identical(0 %in% d, FALSE),
          identical(mtfrm(d), as.list(d)),
          identical(xtfrm(d), as.double(as.POSIXct(d))))
x <- as.POSIXlt(c("2018-01-01","2018-01-02","2018-01-01",NA),tz="UTC")
y <- x[c(2,1,4)]
stopifnot(identical(match(x,y),c(2L,1L,2L,3L)),
          identical(match(y,x),c(2L,1L,4L)),
          identical(match(x,as.POSIXct(x)), rep(NA_integer_,4L)),
          identical(match(x,as.list(x)), c(1L,2L,1L,4L)),
          identical(x %in% x[2], c(FALSE,TRUE,FALSE,FALSE)))
"#,
        )
        .unwrap();
}

#[test]
fn date_character_matching_uses_a_fixed_ymd_format_in_both_directions() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
dates <- as.Date(c("2018-01-01","2018-01-02",NA))
labels <- c("2018-01-02","2018-01-01",NA,"17532","2018/01/01","2018-01-02Z")
stopifnot(identical(match(dates,labels),c(2L,1L,3L)),
          identical(match(labels,dates),c(2L,1L,3L,3L,3L,2L)),
          identical(match(17532,dates),1L),
          identical(match("17532",dates[1]), NA_integer_),
          identical(match(table=dates,x="2018-01-02"),2L),
          identical(as.character(dates[1]) %in% dates,TRUE))
"#,
        )
        .unwrap();
}

#[test]
fn match_and_membership_use_mtfrm_without_changing_xtfrm() {
    Session::try_new().expect("initialize session").eval_script(r#"
x <- structure(1:3,class="mark")
mtfrm.mark <- function(x) {
    stopifnot(identical(.Generic,"mtfrm"),identical(.Method,"mtfrm.mark"))
    gc()
    -unclass(x)
}
xtfrm.mark <- function(x) 42 - unclass(x)
stopifnot(identical(match(x,-1:-3),1:3), identical(match(-1:-3,x),1:3),
          identical(x %in% c(-1,-3),c(TRUE,FALSE,TRUE)),
          identical(xtfrm(x),c(41,40,39)))
stopifnot(identical(match(structure(1:3,class="mark"),structure(3:1,class="mark")),3:1))
local({
    mtfrm.mark <- function(x) rep(4L,length(x))
    stopifnot(identical(match(x,4L), rep(NA_integer_,3L)),
              identical(.Internal(match(x,4L,NA_integer_,NULL)),rep(1L,3L)))
})
mtfrm.mark <- function(x) rep(3L,4L)
stopifnot(identical(match(x,3),rep(1L,4L)))
mtfrm.mark <- function(x) stop("mtfrm failed")
stopifnot(identical(match(x,NULL),rep(NA_integer_,3L)),
          identical(match(NULL,x),integer()),
          identical(tryCatch(match(x,3L),error=conditionMessage),"mtfrm failed"))
as.character.other <- function(x) "short"
stopifnot(identical(tryCatch(match(structure(1:3,class="other"),"short"),error=conditionMessage),"cannot mtfrm"))
mtfrm.factor <- function(x) stop("factor must use labels")
stopifnot(identical(match(factor("a"),"a"),1L))
"#).unwrap();
}

#[test]
fn analysis_workloads_preserve_matching_csv_and_binomial_semantics() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(include_str!("fixtures/analysis-workloads.R"))
        .unwrap();
}

#[test]
fn selection_and_array_workloads_preserve_order_and_metadata() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(include_str!("fixtures/selection-and-arrays.R"))
        .unwrap();
}
