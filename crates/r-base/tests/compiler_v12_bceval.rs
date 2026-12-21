#![forbid(unsafe_code)]
use r_base::session::Session;
use r_core::object::{BytecodeChunk, RObject};
use std::rc::Rc;

/// Replace constant 0 (source metadata) of a compiled closure's bytecode body
/// with `stop("fell back to AST")` so any fallback to the AST interpreter fails
/// immediately.
fn get_global(session: &mut Session, name: &str) -> r_core::ValueId {
    let sym = session.interner.intern_symbol(name);
    let found = r_core::env::lookup_in_frame(&session.heap, session.global_env, sym);
    assert!(found.is_some(), "global `{name}` must exist");
    found.map_or(r_core::ValueId::NIL, |b| b.value)
}

fn poison_closure_bytecode(session: &mut Session, fn_name: &str, trap: r_core::ValueId) {
    let fun = get_global(session, fn_name);
    let bc = session.heap.compiled_body(fun);
    assert!(
        bc.is_some(),
        "closure `{fn_name}` must have a compiled bytecode body"
    );
    let Some(bc) = bc else {
        return;
    };
    let obj = session.heap.object(bc);
    assert!(
        matches!(obj, Some(RObject::Bytecode(_))),
        "compiled body for `{fn_name}` is not bytecode: {obj:?}"
    );
    let Some(RObject::Bytecode(c)) = obj else {
        return;
    };
    let chunk = c.clone();
    let mut constants = chunk.constants.clone();
    constants[0] = trap;
    let new_bc = session.heap.alloc(RObject::Bytecode(Rc::new(BytecodeChunk {
        code: chunk.code.clone(),
        constants,
    })));
    session.heap.register_compiled_body(fun, new_bc);
}

#[test]
fn compiler_lowers_v12_math_builtins_switch_subset_and_complex_assign() {
    Session::try_new().expect("initialize session")
        .eval_script(
            r#"
library(compiler)
invisible(enableJIT(0L))

ops <- function(expr, opt = 2L) {
    bc <- compile(expr, options = list(optimize = opt))
    raw <- .Internal(disassemble(bc))[[2L]]
    # Decode opcode names via compiler:::bcDecode
    decoded <- compiler:::bcDecode(raw)
    vapply(decoded, function(x) if (is.symbol(x)) as.character(x) else as.character(x), "")
}

# 1. LOG, LOGBASE, and all 24 MATH1 functions (exact GNU v12 indices 0..23)
stopifnot(
    "BASEGUARD.OP" %in% ops(quote(log(x))),
    "LOG.OP" %in% ops(quote(log(x))),
    !("BASEGUARD.OP" %in% ops(quote(log(x)), opt = 3L)),
    "LOG.OP" %in% ops(quote(log(x)), opt = 3L),
    "LOGBASE.OP" %in% ops(quote(log(x, 2)))
)

math1_names <- c(
    "floor", "ceiling", "sign", "expm1", "log1p",
    "cos", "sin", "tan", "acos", "asin", "atan",
    "cosh", "sinh", "tanh", "acosh", "asinh", "atanh",
    "lgamma", "gamma", "digamma", "trigamma", "cospi", "sinpi", "tanpi"
)
for (idx in seq_along(math1_names)) {
    expr <- call(math1_names[idx], quote(x))
    bc2 <- compile(expr, options = list(optimize = 2L))
    d2 <- .Internal(disassemble(bc2))[[2L]]
    # 12, BASEGUARD(123), call, skip, GETVAR(20), x, MATH1(118), call, fn_idx, RETURN(1)
    stopifnot(
        identical(d2[2L], 123L),
        identical(d2[7L], 118L),
        identical(d2[9L], idx - 1L)
    )
    bc3 <- compile(expr, options = list(optimize = 3L))
    d3 <- .Internal(disassemble(bc3))[[2L]]
    stopifnot(identical(d3[4L], 118L), identical(d3[6L], idx - 1L))
}

# 2. Guarded builtins (GETBUILTIN + CALLBUILTIN)
for (e in list(quote(abs(x)), quote(log10(x)), quote(log2(x)), quote(trunc(x)),
               quote(is.numeric(x)), quote(length(x)), quote(c(x, y, 1)))) {
    toks <- ops(e, opt = 2L)
    stopifnot("BASEGUARD.OP" %in% toks, "GETBUILTIN.OP" %in% toks, "CALLBUILTIN.OP" %in% toks)
    toks3 <- ops(e, opt = 3L)
    stopifnot(!("BASEGUARD.OP" %in% toks3), "GETBUILTIN.OP" %in% toks3, "CALLBUILTIN.OP" %in% toks3)
}

# 3. DOLLAR
stopifnot("DOLLAR.OP" %in% ops(quote(x$a)))

# 4. SWITCH (named, fallthrough, numeric, non-tail, and duplicate defaults -> CALLSPECIAL)
stopifnot(
    "SWITCH.OP" %in% ops(quote(switch(x, a = 1, b = 2, 99))),
    "SWITCH.OP" %in% ops(quote(switch(x, a = , b = 2, 99))),
    "SWITCH.OP" %in% ops(quote(switch(x, 10, 20, 30))),
    "SWITCH.OP" %in% ops(quote({ y <- switch(x, a = 1, b = 2); y })),
    "CALLSPECIAL.OP" %in% ops(quote(switch(x, a = 1, 2, 3)))
)

# 5. Subsetting (1D, 2D, 3D, [[, missing index, named drop=FALSE)
stopifnot(
    all(c("STARTSUBSET_N.OP", "GETVAR_MISSOK.OP", "VECSUBSET.OP") %in% ops(quote(x[i]))),
    all(c("STARTSUBSET_N.OP", "MATSUBSET.OP") %in% ops(quote(m[i, j]))),
    all(c("STARTSUBSET_N.OP", "SUBSET_N.OP") %in% ops(quote(a[i, j, k]))),
    all(c("STARTSUBSET2_N.OP", "VECSUBSET2.OP") %in% ops(quote(x[[i]]))),
    all(c("STARTSUBSET2_N.OP", "MATSUBSET2.OP") %in% ops(quote(m[[i, j]]))),
    all(c("STARTSUBSET.OP", "DOMISSING.OP", "DFLTSUBSET.OP") %in% ops(quote(m[, j]))),
    all(c("STARTSUBSET.OP", "SETTAG.OP", "DFLTSUBSET.OP") %in% ops(quote(m[i, j, drop = FALSE])))
)

# 6. Complex & nested assignments
stopifnot(
    all(c("STARTASSIGN.OP", "STARTSUBASSIGN_N.OP", "VECSUBASSIGN.OP", "ENDASSIGN.OP") %in% ops(quote(x[i] <- v))),
    all(c("STARTASSIGN.OP", "STARTSUBASSIGN_N.OP", "MATSUBASSIGN.OP", "ENDASSIGN.OP") %in% ops(quote(m[i, j] <- v))),
    all(c("STARTASSIGN.OP", "STARTSUBASSIGN.OP", "DOMISSING.OP", "DFLTSUBASSIGN.OP", "ENDASSIGN.OP") %in% ops(quote(m[, j] <- v))),
    all(c("STARTASSIGN.OP", "STARTSUBASSIGN2_N.OP", "VECSUBASSIGN2.OP", "ENDASSIGN.OP") %in% ops(quote(x[[i]] <- v))),
    all(c("STARTASSIGN.OP", "DOLLARGETS.OP", "ENDASSIGN.OP") %in% ops(quote(x$a <- v))),
    all(c("STARTASSIGN.OP", "DUP2ND.OP", "DOLLAR.OP", "SWAP.OP", "DOLLARGETS.OP", "ENDASSIGN.OP") %in% ops(quote(x$a$b <- v))),
    all(c("STARTASSIGN.OP", "SETTER_CALL.OP", "ENDASSIGN.OP") %in% ops(quote(names(x) <- v))),
    all(c("STARTASSIGN.OP", "DUP2ND.OP", "STARTSUBSET2_N.OP", "VECSUBSET2.OP", "SWAP.OP", "SETTER_CALL.OP", "STARTSUBASSIGN2_N.OP", "VECSUBASSIGN2.OP", "ENDASSIGN.OP") %in% ops(quote(names(x[[1]]) <- v))),
    all(c("STARTASSIGN.OP", "GETTER_CALL.OP", "SWAP.OP", "SETTER_CALL.OP", "ENDASSIGN.OP") %in% ops(quote(names(dimnames(x)) <- v))),
    all(c("STARTASSIGN2.OP", "STARTSUBASSIGN_N.OP", "VECSUBASSIGN.OP", "ENDASSIGN2.OP") %in% ops(quote(x[1] <<- v)))
)

# 7. Non-symbol call heads via CHECKFUN
stopifnot(
    "CHECKFUN.OP" %in% ops(quote(base::length(x))),
    "CHECKFUN.OP" %in% ops(quote(f(x)(y)))
)
"#,
        )
        .unwrap();
}

#[test]
fn bceval_executes_all_v12_opcodes_directly_with_poisoned_source() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
library(compiler)
invisible(enableJIT(0L))

f_math <- cmpfun(function(x) {
    c(
        floor(x), ceiling(x), sign(x), expm1(x), log1p(x),
        cos(x), sin(x), tan(x), acos(0.5), asin(0.5), atan(x),
        cosh(x), sinh(x), tanh(x), acosh(2.0), asinh(x), atanh(0.5),
        lgamma(3.0), gamma(4.0), digamma(2.0), trigamma(2.0),
        cospi(0.5), sinpi(0.5), tanpi(0.25),
        log(x), log(x, 2),
        abs(-x), log10(100), log2(8), trunc(x)
    )
})

f_guard <- cmpfun(function(x) {
    floor(x)
})

f_builtins <- cmpfun(function(x, y) {
    list(is.numeric(x), length(x), c(x, y, 99))
})

f_switch_named <- cmpfun(function(k) {
    switch(k, a = 10L, b = , c = 30L, 99L)
})

f_switch_nontail <- cmpfun(function(k) {
    y <- switch(k, x = "found-x", y = "found-y")
    list(y = y, is_null = is.null(y))
})

f_switch_num <- cmpfun(function(k) {
    switch(k, "one", "two", "three")
})

f_subset <- cmpfun(function(v, m, a, i, j, k) {
    list(
        v1 = v[i],
        m1 = m[i, j],
        m_col = m[, j],
        m_nodrop = m[i, j, drop = FALSE],
        a1 = a[i, j, k],
        v2 = v[[i]],
        m2 = m[[i, j]]
    )
})

f_dollar <- cmpfun(function(lst) {
    lst$beta
})

f_assign <- cmpfun(function() {
    v <- c(10, 20, 30)
    v_copy <- v
    v[2] <- 99

    m <- matrix(1:6, nrow = 2)
    m[1, 2] <- 88L
    m[, 3] <- c(70L, 80L)

    lst <- list(a = list(b = 1L), c = c(10L, 20L))
    lst$a$b <- 42L
    names(lst$c) <- c("p", "q")
    lst[[2]][1] <- 11L

    dm <- matrix(1:4, nrow = 2, dimnames = list(c("r1", "r2"), c("c1", "c2")))
    names(dimnames(dm)) <- c("rows", "cols")

    list(v = v, v_copy = v_copy, m = m, lst = lst, dm = dm)
})

f_super <- cmpfun(function() {
    box <- c(1L, 2L, 3L)
    inner <- cmpfun(function() {
        box[2L] <<- 55L
        invisible(NULL)
    })
    inner()
    box
})

f_checkfun <- cmpfun(function(x) {
    make_adder <- function(k) function(z) z + k
    c(base::length(x), make_adder(10L)(5L))
})

f_prom <- cmpfun(function(a, b) {
    capture <- function(expr, use) {
        s <- substitute(expr)
        if (use) list(s, expr) else list(s, NULL)
    }
    list(
        lazy = capture(a + b + stop("must not force"), FALSE),
        forced = capture(a + b, TRUE)
    )
})

f_s3_once <- cmpfun(function(maker) {
    maker()[1L]
})

trap_expr <- quote(stop("fell back to AST"))
"#,
        )
        .unwrap();

    let trap = get_global(&mut session, "trap_expr");
    for name in [
        "f_math",
        "f_guard",
        "f_builtins",
        "f_switch_named",
        "f_switch_nontail",
        "f_switch_num",
        "f_subset",
        "f_dollar",
        "f_assign",
        "f_super",
        "f_checkfun",
        "f_prom",
        "f_s3_once",
    ] {
        poison_closure_bytecode(&mut session, name, trap);
    }

    session
        .eval_script(
            r#"
# 1. MATH1 + LOG + LOGBASE + builtins
res_math <- f_math(1.75)
stopifnot(
    length(res_math) == 30L,
    identical(res_math[1L], 1),
    identical(res_math[2L], 2),
    identical(res_math[3L], 1),
    abs(res_math[19L] - 6) < 1e-12,
    abs(res_math[22L] - 0) < 1e-12,
    abs(res_math[23L] - 1) < 1e-12,
    abs(res_math[24L] - 1) < 1e-12,
    abs(res_math[25L] - log(1.75)) < 1e-12,
    abs(res_math[26L] - log(1.75, 2)) < 1e-12,
    identical(res_math[27L], 1.75),
    abs(res_math[28L] - 2) < 1e-12,
    abs(res_math[29L] - 3) < 1e-12,
    identical(res_math[30L], 1)
)

# 2. BASEGUARD fallback when shadowed dynamically in enclosing environment
stopifnot(identical(f_guard(3.5), 3))
shadow_env <- new.env(parent = globalenv())
shadow_env$floor <- function(z) -z
environment(f_guard) <- shadow_env
stopifnot(identical(f_guard(3.5), -3.5))

# 3. Guarded builtins including S3 Date dispatch
d1 <- as.Date("2026-01-01")
d2 <- as.Date("2026-01-02")
b_num <- f_builtins(c(1, 2), 3)
stopifnot(identical(b_num, list(TRUE, 2L, c(1, 2, 3, 99))))
b_date <- f_builtins(d1, d2)
stopifnot(identical(b_date[[1L]], FALSE), inherits(b_date[[3L]], "Date"))

# 4. SWITCH (named, fallthrough, numeric, empty numeric error, default, NA_character_, factor warning, non-tail)
stopifnot(
    identical(f_switch_named("a"), 10L),
    identical(f_switch_named("b"), 30L),
    identical(f_switch_named("c"), 30L),
    identical(f_switch_named("missing"), 99L),
    identical(f_switch_named(NA_character_), 99L),
    identical(f_switch_named(1L), 10L),
    identical(f_switch_named(3L), 30L),
    identical(f_switch_named(4L), 99L),
    identical(withVisible(f_switch_named(99L)), list(value = NULL, visible = FALSE))
)
err_empty <- tryCatch(f_switch_named(2L), error = conditionMessage)
stopifnot(identical(err_empty, "empty alternative in numeric switch"))

warn_msg <- NULL
fac_val <- withCallingHandlers(
    f_switch_num(factor("b", levels = c("a", "b", "c"))),
    warning = function(w) { warn_msg <<- conditionMessage(w); invokeRestart("muffleWarning") }
)
stopifnot(
    identical(fac_val, "two"),
    grepl('EXPR is a "factor"', warn_msg, fixed = TRUE)
)
stopifnot(
    identical(f_switch_nontail("x"), list(y = "found-x", is_null = FALSE)),
    identical(f_switch_nontail("z"), list(y = NULL, is_null = TRUE))
)

# 5. Subsetting + missing formal passed to GETVAR_MISSOK + DOLLAR
m <- matrix(1:6, nrow = 2)
a <- array(1:8, dim = c(2, 2, 2))
sub_res <- f_subset(c(10, 20, 30), m, a, 2L, 2L, 2L)
stopifnot(
    identical(sub_res$v1, 20),
    identical(sub_res$m1, 4L),
    identical(sub_res$m_col, c(3L, 4L)),
    identical(sub_res$m_nodrop, matrix(4L, nrow = 1, ncol = 1)),
    identical(sub_res$a1, 8L),
    identical(sub_res$v2, 20),
    identical(sub_res$m2, 4L)
)
sub_a <- f_subset(c(10, 20), m, a, 2L, 1L, 2L)
stopifnot(identical(sub_a$a1, 6L))
stopifnot(identical(f_dollar(list(alpha = 1, beta = 77L)), 77L))

# 6. Complex assignments, copy-on-write, nested $<- / [[<- / names<- / GETTER_CALL + SETTER_CALL
asgn <- f_assign()
stopifnot(
    identical(asgn$v, c(10, 99, 30)),
    identical(asgn$v_copy, c(10, 20, 30)),
    identical(asgn$m[1, 2], 88L),
    identical(asgn$m[, 3], c(70L, 80L)),
    identical(asgn$lst$a$b, 42L),
    identical(asgn$lst$c, c(p = 11L, q = 20L)),
    identical(names(dimnames(asgn$dm)), c("rows", "cols"))
)

# 7. Super-assignment complex LHS (`STARTASSIGN2` / `ENDASSIGN2`)
stopifnot(identical(f_super(), c(1L, 55L, 3L)))

# 8. CHECKFUN (`base::length(x)`, `make_adder(10L)(5L)`)
stopifnot(identical(f_checkfun(1:4), c(4L, 15L)))

# 9. Compiled nested promises (`MAKEPROM` + `substitute()` unwrapping)
pr <- f_prom(10L, 25L)
stopifnot(
    identical(pr$lazy[[1L]], quote(a + b + stop("must not force"))),
    is.null(pr$lazy[[2L]]),
    identical(pr$forced[[1L]], quote(a + b)),
    identical(pr$forced[[2L]], 35L)
)

# 10. S3 `[` dispatch via STARTSUBSET_N evaluates receiver ONCE
calls <- 0L
`[.mybox` <- function(x, i) list(unclass(x)[i], substitute(i))
s3_out <- f_s3_once(function() { calls <<- calls + 1L; structure(c(9L, 8L), class = "mybox") })
stopifnot(identical(calls, 1L), identical(s3_out, list(9L, 1L)))
"#,
        )
        .unwrap();
}

#[test]
fn bceval_executes_startloopcntxt_break_and_next_from_nested_try() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(
            r#"
c_trap <- quote(stop("fell back to AST"))
c_seq <- 1:5
c_sym_i <- quote(i)
c_sym_acc <- quote(acc)
c_sym_try <- quote(try)
c_call_try <- quote(try(if (i == 3L) break))
c_call_for <- quote(for (i in 1:5) try(if (i == 3L) break))
c_call_add <- quote(acc + i)
c_call_eq <- quote(i == 3L)
c_call_if <- quote(if (i == 3L) break)
c_call_break <- quote(break)
c_lit_3 <- 3L
acc <- 0L
"#,
        )
        .unwrap();
    let trap = get_global(&mut session, "c_trap");
    let seq_val = get_global(&mut session, "c_seq");
    let sym_i = get_global(&mut session, "c_sym_i");
    let sym_acc = get_global(&mut session, "c_sym_acc");
    let sym_try = get_global(&mut session, "c_sym_try");
    let call_try = get_global(&mut session, "c_call_try");
    let call_for = get_global(&mut session, "c_call_for");
    let call_add = get_global(&mut session, "c_call_add");
    let call_eq = get_global(&mut session, "c_call_eq");
    let call_if = get_global(&mut session, "c_call_if");
    let call_break = get_global(&mut session, "c_call_break");
    let lit_3 = get_global(&mut session, "c_lit_3");

    let nested_words: &[i32] = &[
        12, 20, 1, // GETVAR i
        16, 2, // LDCONST 3L
        51, 3, // EQ (i == 3L)
        3, 4, 13, // BRIFNOT -> 13
        40, 5, // CALLSPECIAL break
        1, // RETURN
        17, 15, 1, // LDNULL, INVISIBLE, RETURN
    ];
    let nested_bc = session.heap.alloc(RObject::Bytecode(Rc::new(BytecodeChunk {
        code: nested_words.iter().flat_map(|w| w.to_le_bytes()).collect(),
        constants: vec![trap, sym_i, lit_3, call_eq, call_if, call_break],
    })));

    let outer_words: &[i32] = &[
        12, // 0: VERSION
        16, 1, // 1: LDCONST 1:5
        11, 2, 3, 7, // 3: STARTFOR call_for, i, -> 7
        7, 1, 30, // 7: STARTLOOPCNTXT is_for=1, end=30
        2, 28, // 10: GOTO 28 (STEPFOR)
        20, 4, // 12: GETVAR acc
        20, 3, // 14: GETVAR i
        44, 5, // 16: ADD (acc + i)
        22, 4, // 18: SETVAR acc
        4, // 20: POP
        23, 6, // 21: GETFUN try
        29, 8, // 23: MAKEPROM nested_bc
        38, 7, // 25: CALL call_try
        4, // 27: POP
        12, 12, // 28: STEPFOR -> 12
        8, 1,  // 30: ENDLOOPCNTXT is_for=1
        13, // 32: ENDFOR
        4,  // 33: POP
        20, 4, // 34: GETVAR acc
        1, // 36: RETURN
    ];
    let outer_bc = session.heap.alloc(RObject::Bytecode(Rc::new(BytecodeChunk {
        code: outer_words.iter().flat_map(|w| w.to_le_bytes()).collect(),
        constants: vec![
            trap, seq_val, call_for, sym_i, sym_acc, call_add, sym_try, call_try, nested_bc,
        ],
    })));
    let global = session.global_env;
    let result = r_core::eval::jit::eval_bytecode(
        &mut session.heap,
        &mut session.interner,
        outer_bc,
        global,
    )
    .unwrap();
    assert!(
        matches!(session.heap.object(result), Some(RObject::Integer(v)) if v == &[6]),
        "expected acc == 1 + 2 + 3 == 6 after break inside try()"
    );
}
