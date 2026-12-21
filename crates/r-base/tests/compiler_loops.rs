#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn compiled_loops_bind_counter_values_and_preserve_visibility() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
local({
    f <- compiler::cmpfun(function(x) {s <- 0L; for(i in x) s <- s + i; s})
    g <- compiler::cmpfun(function(x) {while(x < 5L) x <- x + 1L; x})
    h <- compiler::cmpfun(function(x) {for(i in x) x <- NULL; i})
    n <- 0L
    stopifnot(identical(f({n <- n + 1L; gc(); 1:10}), 55L), n == 1L,
              identical(f(integer()), 0L), identical(f(list(2L,4L,5L)), 11L),
              identical(g(1L),5L), identical(g(8L),8L),
              identical(h(factor(c("dog","cat"))), "cat"),is.null(h(NULL)))
    loop <- compiler::compile(quote(for(i in x) y <- i))
    e <- new.env()
    e$x <- 1:3
    current <- NULL
    writes <- list()
    makeActiveBinding("i", function(value){
        if (missing(value)) return(current)
        invisible(gc())
        writes[[length(writes)+1L]] <<- typeof(value)
        current <<- value
    },e)
    res <- withVisible(eval(loop,e))
    stopifnot(!res$visible,is.null(res$value),identical(e$y,3L),
              identical(writes,list("NULL","integer","integer","integer")))
    lockBinding("i",e)
    stopifnot(inherits(try(eval(loop,e),silent=TRUE),"try-error"))
})
local({
    f <- compiler::cmpfun(function(x) {s <- 0L; for(i in x) s <- s + i; s})
    g <- compiler::cmpfun(function(x) {while(x < 5L) x <- x + 1L; x})
    stopifnot(identical(tryCatch(f(environment()),error=conditionCall),
                        quote(for(i in x) s <- s + i)),
              identical(tryCatch(g(NA_integer_),error=conditionCall),
                        quote(while(x < 5L) x <- x + 1L)),
              identical(tryCatch(g(1:3),error=conditionCall),
                        quote(while(x < 5L) x <- x + 1L)))
})
`+.loop_operand` <- function(e1,e2) {
    stopifnot(identical(substitute(e1),quote(s)),identical(substitute(e2),quote(i)))
    unclass(e1) + unclass(e2)
}
sum_loop <- function(x) {s <- 0L; for(i in x) s <- s+i; s}
for (sum_fn in list(sum_loop, compiler::cmpfun(sum_loop))) {
    forced <- 0L
    got <- sum_fn({forced <- forced + 1L; list(structure(3L,class="loop_operand"),2L)})
    stopifnot(identical(got, 5L), forced == 1L)
}
"##,
        )
        .unwrap();
}

#[test]
fn bceval_executes_nested_loops_control_flow_short_circuit_and_baseguard() {
    Session::try_new().expect("initialize session")
        .eval_script(
            r##"
library(compiler)

# Nested for loops with next, break, and early return
nested <- cmpfun(function(n, stop_at) {
    total <- 0L
    for (i in 1:n) {
        if (i == 2L) next
        for (j in 1:n) {
            if (j == 3L) break
            total <- total + i * 10L + j
            if (total >= stop_at) return(total)
        }
    }
    total
})
stopifnot(
    identical(nested(4L, 9999L), (11L + 12L) + (31L + 32L) + (41L + 42L)),
    identical(nested(4L, 50L), 11L + 12L + 31L)
)

# Sequential loops: for + while + repeat with break/next
seq_loops <- cmpfun(function(n) {
    s <- 0L
    for (i in seq_len(n)) {
        if (i == 2L) next
        s <- s + i
    }
    k <- 0L
    while (k < n) {
        k <- k + 1L
        if (k == 1L) next
        if (k == 4L) break
        s <- s + k * 10L
    }
    r <- 0L
    repeat {
        r <- r + 1L
        if (r == 2L) next
        s <- s + r * 100L
        if (r == 3L) break
    }
    s
})
stopifnot(identical(seq_loops(5L), (1L + 3L + 4L + 5L) + (20L + 30L) + (100L + 300L)))

# Short-circuit && and || preserve side-effect avoidance, NA propagation, and errors
hits <- 0L
bump <- function(v) { hits <<- hits + 1L; v }
and_fn <- cmpfun(function(a, b) a && bump(b))
or_fn <- cmpfun(function(a, b) a || bump(b))
stopifnot(
    identical(and_fn(FALSE, TRUE), FALSE), hits == 0L,
    identical(and_fn(TRUE, TRUE), TRUE), hits == 1L,
    identical(and_fn(NA, FALSE), FALSE), hits == 2L,
    identical(and_fn(NA, TRUE), NA), hits == 3L,
    identical(or_fn(TRUE, FALSE), TRUE), hits == 3L,
    identical(or_fn(FALSE, TRUE), TRUE), hits == 4L,
    identical(or_fn(NA, TRUE), TRUE), hits == 5L,
    identical(or_fn(NA, FALSE), NA), hits == 6L,
    inherits(try(and_fn(c(TRUE, FALSE), TRUE), silent = TRUE), "try-error"),
    inherits(try(or_fn("bad", TRUE), silent = TRUE), "try-error")
)

# Parenthesized visibility (VISIBLE) and super-assignment (SETVAR2)
local({
    outer_val <- 0L
    set_both <- cmpfun(function(v) {
        outer_val <<- v + 1L
        (y <- v * 2L)
    })
    res <- withVisible(set_both(5L))
    stopifnot(res$visible, identical(res$value, 10L), identical(outer_val, 6L))

    inv_super <- cmpfun(function(v) outer_val <<- v)
    res2 <- withVisible(inv_super(42L))
    stopifnot(!res2$visible, identical(res2$value, 42L), identical(outer_val, 42L))
})

# BASEGUARD fallback at optimize = 1 and optimize = 2 (shadowed function vs non-function local)
local({
    f1 <- cmpfun(function(x) { `+` <- function(a, b) a * b; x + 3L }, options = list(optimize = 1L))
    f2 <- cmpfun(function(x) { `+` <- 99L; x + 3L }, options = list(optimize = 1L))
    f3 <- cmpfun(function(x) { sqrt <- function(a) a + 10; sqrt(x) }, options = list(optimize = 2L))
    f4 <- cmpfun(function(x) { sqrt <- 99L; sqrt(x) }, options = list(optimize = 2L))
    f5 <- cmpfun(function(x) { s <- 0L; for (i in 1:x) s <- s + i; s }, options = list(optimize = 1L))
    stopifnot(
        identical(f1(4L), 12L),
        identical(f2(4L), 7L),
        identical(f3(4), 14),
        identical(f4(9), 3),
        identical(f5(5L), 15L)
    )
})

# Unary ops, power, vector &/|, and all is.* predicates at optimize = 2 and 3
for (opt in 2:3) {
    ops <- cmpfun(function(x, y) {
        list(
            neg = -x,
            pos = +x,
            not = !c(TRUE, FALSE),
            pow = x ^ y,
            band = c(TRUE, FALSE) & c(TRUE, TRUE),
            bor = c(TRUE, FALSE) | c(FALSE, FALSE),
            sq = sqrt(4),
            ex = exp(0),
            sa = seq_along(c("a", "b", "c")),
            sl = seq_len(3L),
            preds = c(
                is.null(NULL), is.logical(TRUE), is.integer(1L), is.double(1.5),
                is.complex(1i), is.character("a"), is.symbol(quote(x)), is.object(structure(1L, class = "k"))
            )
        )
    }, options = list(optimize = opt))
    out <- ops(3, 2)
    stopifnot(
        identical(out$neg, -3),
        identical(out$pos, 3),
        identical(out$not, c(FALSE, TRUE)),
        identical(out$pow, 9),
        identical(out$band, c(TRUE, FALSE)),
        identical(out$bor, c(TRUE, FALSE)),
        identical(out$sq, 2),
        identical(out$ex, 1),
        identical(out$sa, 1:3),
        identical(out$sl, 1:3),
        identical(out$preds, rep(TRUE, 8L))
    )
}
"##,
        )
        .unwrap();
}

#[test]
fn bceval_executes_directly_with_poisoned_source_metadata() {
    use r_core::eval::jit::eval_bytecode;
    use r_core::object::{BytecodeChunk, RObject};
    use std::rc::Rc;

    // Compile rich multi-loop/if/&&/<<- functions, replace constant[0] (source)
    // with stop("fell back to source!"), and verify eval_bytecode executes the
    // bytecode VM directly without touching retained source.
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r##"
library(compiler)
bc_nested <- compile(quote({
    s <- 0L
    for (i in 1:4) {
        if (i == 2L) next
        for (j in 1:3) {
            if (j == 3L) break
            s <- s + i * 10L + j
        }
    }
    if (s > 100L && s < 200L) s else -1L
}), options = list(optimize = 3L))
bc_repeat <- compile(quote({
    k <- 0L
    repeat {
        k <- k + 1L
        if (k == 5L) break
    }
    k
}), options = list(optimize = 3L))
poison <- quote(stop("fell back to source!"))
"##,
        )
        .unwrap();

    for (name, expected) in [("bc_nested", 169_i32), ("bc_repeat", 5_i32)] {
        let bc_sym = session.interner.intern_symbol(name);
        let poison_sym = session.interner.intern_symbol("poison");
        let bc_id = r_core::env::lookup_in_frame(&session.heap, session.global_env, bc_sym)
            .expect("compiled bytecode")
            .value;
        let poison_id = r_core::env::lookup_in_frame(&session.heap, session.global_env, poison_sym)
            .expect("poison expr")
            .value;
        let poisoned = {
            let chunk = match session.heap.object(bc_id) {
                Some(RObject::Bytecode(c)) => c.clone(),
                other => panic!("expected bytecode, got {other:?}"),
            };
            let mut constants = chunk.constants.clone();
            constants[0] = poison_id;
            session.heap.alloc(RObject::Bytecode(Rc::new(BytecodeChunk {
                code: chunk.code.clone(),
                constants,
            })))
        };
        let env = r_core::env::new_environment(&mut session.heap, session.global_env);
        let result = eval_bytecode(&mut session.heap, &mut session.interner, poisoned, env)
            .expect("bcEval must execute directly without falling back to poisoned source");
        assert!(
            matches!(session.heap.object(result), Some(RObject::Integer(v)) if v == &[expected]),
            "unexpected result for {name}: {:?}",
            session.heap.object(result)
        );
    }
}
