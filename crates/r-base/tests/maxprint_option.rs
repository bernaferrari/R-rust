#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn max_print_range_coercion_warns_then_rejects_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"probe <- function(label, expr) {
 z <- tryCatch({eval(expr); 'no-condition'}, warning=function(w) paste('warning',conditionMessage(w)), error=function(e) paste('error',conditionMessage(e)))
 cat(label,z,'value',getOption('max.print'),'\n')
}
probe('inf', quote(options(max.print=Inf)))
probe('neg2', quote(options(max.print=-2)))
probe('huge', quote(options(max.print=1e100)))
probe('intmax', quote(options(max.print=.Machine$integer.max)))
probe('zero', quote(options(max.print=0)))
probe('na', quote(options(max.print=NA)))
tools::assertCondition(options(max.print = Inf), "warning")
tools::assertError(options(max.print = -2))
tools::assertCondition(options(max.print = 1e100), "warning")
cat('assertions ok\n')
"#,
        )
        .expect("max.print probe");
    assert_eq!(
        output,
        concat!(
            "inf warning NAs introduced by coercion to integer range value 99999 \n",
            "neg2 error invalid value for 'max.print' value 99999 \n",
            "huge warning NAs introduced by coercion to integer range value 99999 \n",
            "intmax no-condition value 2147483647 \n",
            "zero error invalid value for 'max.print' value 2147483647 \n",
            "na error invalid value for 'max.print' value 2147483647 \n",
            "assertions ok\n",
        )
    );
}
