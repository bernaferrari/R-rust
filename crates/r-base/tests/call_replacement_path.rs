#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn recursive_replacement_preserves_calls_and_deparses_the_deep_left_operand() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
## Wrong deparse()ing: not setting parens around ' if(..) .. else .. ' --- PR#18232
## from Duncan Murdoch -- e1 and e2 are obviously different expressions :
e1 <- quote(5 *  if (TRUE) 2 else 3 /4)
e2 <- quote(5 * (if (TRUE) 2 else 3)/4) # evaluating differently
stopifnot(eval(e1) == 10, eval(e2) == 2.5)
## an equivalent version of e2 (same parse tree, but ..):
ie <- 2:3; e2[[ie]] # (if (TRUE) 2 else 3)
e3 <- e2 ; (e3[[ie]] <- e3[[c(2,3,2)]]) # missing the parens '( . )'
e3 ## e3 behaves *still* like e2:
stopifnot(eval(e3) == 2.5,
          deparse(e3) == deparse(e2))
## in R <= 4.1.x, e3 looked (i.e. was deparsed) like e1 -- wrongly
stopifnot(identical(e2, quote(5 * (if (TRUE) 2 else 3)/4)))
cond <- quote(if (TRUE) 2 else 3)
stopifnot(identical(deparse(call("*", cond, 4)), "(if (TRUE) 2 else 3) * 4"),
          identical(deparse(call("*", 4, cond)), "4 * if (TRUE) 2 else 3"),
          identical(deparse(call("/", call("*", 5, cond), 4)), "5 * (if (TRUE) 2 else 3)/4"),
          identical(deparse(call("*", call("+", 5, cond), 4)), "(5 + if (TRUE) 2 else 3) * 4"))
z <- quote(f(a = g(b = h(c = 1)), d = 3))
z0 <- z
z[[c(2, 2, 2)]] <- quote(x + y)
stopifnot(identical(z, quote(f(a = g(b = h(c = x + y)), d = 3))),
          identical(z0, quote(f(a = g(b = h(c = 1)), d = 3))))
z[[c("a", "b", "c")]] <- 7
stopifnot(identical(z, quote(f(a = g(b = h(c = 7)), d = 3))))
z[[c(2, 2, 2)]] <- NULL
stopifnot(identical(z, quote(f(a = g(b = h()), d = 3))))
"##,
        )
        .unwrap();
}
