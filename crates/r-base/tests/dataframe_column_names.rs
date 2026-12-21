#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn vector_column_names_use_deparse1_width_backticks_and_line_joining() {
    Session::try_new().expect("initialize session").eval_script(r#"
x1 <- array(1:9, c(3, 3, 3))
FUN <- function(x1, x2, x3, x4) cbind(x1[, 1, 1:2], x1[, 2, 1:2])[, 1]
d <- as.data.frame(FUN(x1[1:3,,], x2=c("a","b"), x3=c("a","b"), x4=c("a","b")))
stopifnot(identical(names(d), 'FUN(x1[1:3, , ], x2 = c("a", "b"), x3 = c("a", "b"), x4 = c("a", "b"))'))
`a b` <- 1:3
stopifnot(identical(names(as.data.frame(`a b`)),"a b"),
          identical(names(as.data.frame({ y <- 1:3; y })), "{     y <- 1:3     y }"),
          identical(names(as.data.frame(1:3,nm="custom")), "custom"))
q <- as.call(c(list(as.name("c")),as.list(1:210)))
d <- eval(as.call(list(as.name("as.data.frame"),q)))
stopifnot(identical(names(d),deparse1(q)))
"#).unwrap();
}
