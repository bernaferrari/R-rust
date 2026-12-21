#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn deferred_warning_limit_applies_after_handlers_and_resets_on_change() {
    let result=Session::try_new().expect("initialize session").eval_full(r##"
stopifnot(identical(getOption("nwarnings"),50L))
for(i in 1:51) warning(i)
stopifnot(length(warnings())==50L)
options(nwarnings=12)
for (i in 1:11) warning(i)
for (i in 1:12) warning(i)
options(nwarnings=2)
count <- 0L
withCallingHandlers(for(i in 1:4) warning(i,call.=FALSE),warning=function(w)count<<-count+1L)
stopifnot(count==4L, identical(names(warnings()),c("1","2")))
{warning("before");options(nwarnings=2);warning("after")}
stopifnot(identical(names(warnings()),"after"))
stopifnot(identical(tryCatch(options(nwarnings=0),error=conditionMessage),"invalid value for 'nwarnings'"))
"##);
    assert!(result.error.is_none(), "{}", result.output);
    assert_eq!(
        result.stderr,
        "There were 50 or more warnings (use warnings() to see the first 50)\nThere were 11 warnings (use warnings() to see them)\nThere were 12 or more warnings (use warnings() to see the first 12)\nWarning messages:\n1: 1 \n2: 2 \nWarning message:\nafter \n"
    );
}
