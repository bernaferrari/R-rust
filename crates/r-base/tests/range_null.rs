#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn range_omits_null_only_after_summary_dispatch() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
stopifnot(identical(range(1:3,NULL), c(1L,3L)),
          identical(range(NULL,1:3,NULL,-4L), c(-4L,3L)),
          identical(range(4,if(FALSE)1L,2),c(2,4)),
          identical(range(NULL,c(Inf,1,2),finite=TRUE), c(1,2)))
Summary.range_probe <- function(...,na.rm=FALSE) length(list(...))
stopifnot(identical(range(structure(1,class="range_probe"),NULL),2L))
 "#,
        )
        .unwrap();
}
