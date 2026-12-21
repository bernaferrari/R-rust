#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn switch_requires_a_scalar_vector_before_forcing_alternatives() {
    Session::try_new().expect("initialize session").eval_script(r#"
bad <- function(x) tryCatch(switch(x, stop("unexpected"), 2), error=conditionMessage)
for (x in list(1:3, integer(), c("a","b"), quote(a+b), new.env(), NULL, list(1,2))) {
  stopifnot(identical(bad(x), "EXPR must be a length 1 vector"))
}
s <- charToRaw("A\n3\n263936\n197888\n5\nUTF-8\n238\n2\n1\n262153\n14\ncompact_intseq\n2\n1\n262153\n4\nbase\n2\n13\n1\n13\n254\n14\n3\n3\n-1\n1\n254\n")
stopifnot(identical(bad(unserialize(s)), "EXPR must be a length 1 vector"),
          identical(tryCatch(switch(1:3),error=conditionMessage), "EXPR must be a length 1 vector"),
          identical(tryCatch(switch(),error=conditionMessage), "'EXPR' is missing"),
          identical(switch(1L, 3, stop("unexpected")),3),
          is.null(switch(list(1), stop("unexpected"))))
"#).unwrap();
}
