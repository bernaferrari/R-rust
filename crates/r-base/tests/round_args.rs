#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn round_and_signif_match_internal_formals_before_positions() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"cat(round(pi, 2), round(x=pi, digits=2), round(d=2, x=pi), round(pi, d=2), '\n')
cat(signif(123.456, di=4), signif(di=4, x=123.456), '\n')
cat(all.equal(round(d=2, x=pi), 3.14), '\n')
"#,
        )
        .expect("round argument matching probe");
    assert_eq!(output, "3.14 3.14 3.14 3.14 \n123.5 123.5 \nTRUE \n");
}

/// GNU's do_Math2 behavior, byte-verified against the oracle: round first
/// matches the lenient (x, ...) formals and dispatches group methods BEFORE
/// strict (x, digits) matching, so extra arguments reach the method dispatch
/// without erroring; only the non-dispatched fallback — or the round.default
/// reached through NextMethod — re-matches strictly and reports the unused
/// argument with the VALUE deparsed. signif strict-matches first, so its
/// unused arguments error before any dispatch. Arguments evaluate exactly
/// once up front (evalListKeepMissing), substitute inside methods reads the
/// evaluated values, and multiple exact-x matches error before dispatch.
/// This is the behavior pretty.Date depends on: round(at, units = "days")
/// must reach round.Date instead of erroring in the primitive.
#[test]
fn round_dispatches_group_methods_before_strict_formal_matching() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"Math.foo <- function(x, ...) { cat('dispatched\n'); NextMethod() }
x <- structure(1.234, class='foo')
e0 <- tryCatch(round(x, 2, zz=7), error=function(e) paste('err', conditionMessage(e)))
cat('r1', e0, '\n')
e1 <- tryCatch(round(structure(1.5, class='foo'), { cat('fire\n'); 1 }), error=function(e) paste('err', conditionMessage(e)))
cat('r2', e1, '\n')
e2 <- tryCatch(format(round(as.POSIXct(1000000000, origin='1970-01-01', tz='UTC'), units='days')), error=function(e) paste('err', conditionMessage(e)))
cat('r3', e2, '\n')
e3 <- tryCatch(round(as.Date('2008-01-15'), units='days'), error=function(e) paste('err', conditionMessage(e)))
cat('r4', e3, '\n')
e4 <- tryCatch(signif(x, zzz=1), error=function(e) paste('err', conditionMessage(e)))
cat('r5', e4, '\n')
e5 <- tryCatch(signif(as.POSIXct(100, origin='1970-01-01', tz='UTC')), error=function(e) paste('err', conditionMessage(e)))
cat('r6', e5, '\n')
pp <- pretty(as.Date(c('2008-01-15','2012-05-15')))
cat('r7', paste(pp, collapse=','), '\n')
Math.bar <- function(x, ...) { cat('subst', deparse(substitute(x)), '\n'); NextMethod() }
y <- structure(2.5, class='bar')
e6 <- tryCatch(invisible(round(y+0, 0)), error=function(e) paste('err', conditionMessage(e)))
cat('r8 done\n')
e7 <- tryCatch(round(1.2, zz={cat('sidefx\n');3}), error=function(e) paste('err', conditionMessage(e)))
cat('r9', e7, '\n')
e8 <- tryCatch(round(x=1.2, x=2.3), error=function(e) paste('err', conditionMessage(e)))
cat('r10', e8, '\n')
e9 <- tryCatch(round(1.234, zz=7), error=function(e) paste('err', conditionMessage(e)))
cat('r11', e9, '\n')
"#,
        )
        .expect("round dispatch-before-matching probe");
    assert_eq!(
        output,
        concat!(
            "dispatched\n",
            "r1 err unused argument (zz = 7) \n",
            "fire\n",
            "dispatched\n",
            "r2 1.5 \n",
            "r3 2001-09-09 \n",
            "r4 err unused argument (units = \"days\") \n",
            "r5 err unused argument (zzz = 1) \n",
            "r6 err 'signif' not defined for \"POSIXt\" objects \n",
            "r7 2008-01-01,2009-01-01,2010-01-01,2011-01-01,2012-01-01,2013-01-01 \n",
            "subst structure(2.5, class = \"bar\") \n",
            "r8 done\n",
            "sidefx\n",
            "r9 err unused argument (zz = 3) \n",
            "r10 err formal argument \"x\" matched by multiple actual arguments \n",
            "r11 err unused argument (zz = 7) \n",
        )
    );
}

#[test]
fn pretty_date_methods_and_missing_calendar_components() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
        p <- methods("pretty")
        stopifnot(identical(as.character(p), c("pretty.Date","pretty.default","pretty.POSIXt")),
                  identical(attr(p,"info")$visible,c(FALSE,TRUE,FALSE)))
        d <- as.Date("2000-02-29") + c(0,365250)
        stopifnot(identical(attr(pretty(d),"labels"),as.character(seq(2000,3200,200))))
        lt <- as.POSIXlt(as.Date(c(NA_real_,0),origin="1970-01-01"),tz="UTC")
        stopifnot(identical(lt$zone,c("UTC","UTC")),identical(lt$gmtoff,c(0L,0L)),
                  identical(lt$year,c(NA_integer_,70L)))
    "#,
        )
        .unwrap();
}
