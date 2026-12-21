#![forbid(unsafe_code)]
use r_base::session::Session;

// Edit a copy of the GNU fixture exactly as the production profiler does.
// The call and promise source expressions remain unchanged on the wire.
fn edited(bytes: &[u8], index: i32) -> (Vec<u8>, usize) {
    let mut payload = bytes.to_vec();
    let needle = [12_i32, 20, 0, 1].map(i32::to_be_bytes).concat();
    let pos = payload.windows(needle.len()).position(|x| x == needle);
    assert!(pos.is_some(), "needle not found in bytecode fixture");
    let offset = pos.unwrap_or(0);
    payload[offset + 4..offset + 8].copy_from_slice(&16_i32.to_be_bytes());
    payload[offset + 8..offset + 12].copy_from_slice(&index.to_be_bytes());
    (payload, offset)
}

fn install(session: &mut Session, name: &str, payload: &[u8]) {
    let raw = payload
        .iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let res = session.eval_script(&format!("{name} <- unserialize(as.raw(c({raw})))"));
    assert!(res.is_ok(), "install failed: {res:?}");
}

fn compiled_promise(bytes: &[u8], index: i32) -> Result<Session, r_base::session::BootstrapError> {
    let mut session = Session::try_new()?;
    install(&mut session, "f", &edited(bytes, index).0);
    Ok(session)
}

#[test]
fn compiled_literal_promises_and_retained_source_survive_roundtrip() {
    let mut session = compiled_promise(
        include_bytes!("fixtures/gnu-bytecode-calls/identity-promise.rds"),
        0,
    )
    .expect("initialize session");
    session
        .eval_script(
            r#"
invisible(compiler::enableJIT(0L))
stopifnot(identical(f(41L),quote(x)),
          identical(f(stop("argument should remain lazy")),quote(x)),
          identical(body(f),quote(identity(x))))
invisible(gc())
g <- unserialize(serialize(f,NULL))
stopifnot(identical(g(99L),quote(x)))
invisible(capture.output(d<-compiler::disassemble(g)))
stopifnot(identical(d[[2]][[2]],as.name("GETFUN.OP")),
          identical(d[[3]][[3]][[2]][[2]],as.name("LDCONST.OP")))
invisible(compiler::enableJIT(3L))
stopifnot(identical(f(42L),quote(x)))
identity <- function(x) { invisible(gc()); list(substitute(x),x,sys.call()) }
stopifnot(identical(f(1L),list(quote(x),quote(x),quote(identity(x)))))
"#,
        )
        .unwrap();
}

#[test]
fn mixed_imported_promises_keep_lookup_order_and_gc_roots() {
    let mut session = compiled_promise(
        include_bytes!("fixtures/gnu-bytecode-calls/pair-promise.rds"),
        1,
    )
    .expect("initialize session");
    session
        .eval_script(
            r#"
target <- function(a,b) {
    invisible(gc())
    list(substitute(a),a,b,b)
}
count <- 0L
result <- f(stop("not forced"), { count <<- count+1L; 17L })
stopifnot(identical(result,list(quote(x),quote(target(x,y)),17L,17L)),
          identical(count,1L))
target <- list
stopifnot(identical(f(stop("not evaluated"), { invisible(gc()); 5L }),
                    list(quote(target(x,y)), 5L)))
target <- is.null
noted <- FALSE
invisible(tryCatch(f(stop("not evaluated"), { noted <<- TRUE; 1L }), error=identity))
stopifnot(noted)
target <- function(a,b) a
stopifnot(identical(f(stop("unused"),stop("also unused")),quote(target(x,y))))
"#,
        )
        .unwrap();
}

#[test]
fn malformed_literal_indexes_cannot_execute_the_retained_expression() {
    for index in [-1, i32::MAX] {
        let mut session = compiled_promise(
            include_bytes!("fixtures/gnu-bytecode-calls/identity-promise.rds"),
            index,
        )
        .expect("initialize session");
        session
            .eval_script(
                r#"
            stopifnot(identical(tryCatch(f(42L),error=conditionMessage),
                                "invalid byte code constant"))
        "#,
            )
            .unwrap();
    }
}

#[test]
fn resolved_builtins_force_bytecode_and_specials_keep_the_original_call() {
    let bytes = include_bytes!("fixtures/gnu-bytecode-calls/identity-promise.rds");
    let mut session = compiled_promise(bytes, 0).expect("initialize session");
    let (mut bytes, offset) = edited(bytes, 1);
    // Replace the nested constant pool's shared-call reference with
    // a serialized NULL, keeping the retained source and shape intact.
    let slot = &mut bytes[offset + 28..offset + 36];
    assert_eq!(
        &*slot,
        [243_i32, 0].map(i32::to_be_bytes).concat().as_slice()
    );
    slot.copy_from_slice(&[0_i32, 254].map(i32::to_be_bytes).concat());
    install(&mut session, "g", &bytes);
    session
        .eval_script(
            r#"
stopifnot(is.null(g(stop("source expression must remain unforced"))))
identity <- is.symbol
stopifnot(f(41L), !g(41L))
identity <- is.null
stopifnot(!f(41L), g(41L))
identity <- list
stopifnot(identical(f(41L), list(quote(x))),
          identical(g(41L), list(NULL)))
identity <- quote
stopifnot(identical(f(41L), quote(x)),
          identical(g(41L), quote(x)))
identity <- expression
stopifnot(identical(g(41L), expression(x)))
identity <- substitute
stopifnot(identical(g(41L), 41L))
identity <- function(x) { invisible(gc()); list(substitute(x), x, x) }
stopifnot(identical(f(1L), list(quote(x), quote(x), quote(x))),
          identical(g(1L), list(quote(x), NULL, NULL)))
body(f) <- quote(x)
stopifnot(identical(f(7L), 7L), is.null(g(1L)[[2L]]))
"#,
        )
        .unwrap();
}

const VECTOR_SETTER: &[u8] =
    include_bytes!("fixtures/gnu-bytecode-vecsubassign2/vecsubassign2.rds");

// Edit a code word in the XDR stream. The retained source and constant pool
// are untouched, so interpreting the source cannot satisfy the mutation tests.
fn replace_word(index: usize, value: i32) -> Vec<u8> {
    let mut payload = VECTOR_SETTER.to_vec();
    let header = [12_i32, 20, 1, 61].map(i32::to_be_bytes).concat();
    let pos = payload.windows(header.len()).position(|b| b == header);
    assert!(pos.is_some(), "header not found in bytecode fixture");
    let start = pos.unwrap_or(0) + index * 4;
    payload[start..start + 4].copy_from_slice(&value.to_be_bytes());
    payload
}

#[test]
fn compiled_double_bracket_replacement_preserves_dispatch_visibility_and_order() {
    let mut session = Session::try_new().expect("initialize session");
    install(&mut session, "f", VECTOR_SETTER);
    install(
        &mut session,
        "single",
        include_bytes!("fixtures/gnu-bytecode-subassignment/double.rds"),
    );
    session
        .eval_script(
            r#"
original <- list(a=1L,b=2L)
stopifnot(identical(f(original,2L,9L),list(a=1L,b=9L)),
          identical(original,list(a=1L,b=2L)),
          identical(f(c(1L,2L),1L,8L),c(8L,2L)),
          identical(f(original,"b",NULL),list(a=1L)),
          identical(f(original,2L,quote(a+b)),list(a=1L,b=quote(a+b))),
          identical(withVisible(single(original,quote(y))),list(value=quote(y),visible=FALSE)))
order <- character()
record <- function(label, x) { order <<- c(order,label); invisible(gc()); x }
z <- f(record("lhs", original),record("index",2L),record("rhs",8L))
stopifnot(identical(order,c("rhs","lhs","index")),identical(z,list(a=1L,b=8L)))
'[[<-.probe' <- function(x,i,value) {
    invisible(gc())
    list(substitute(x),substitute(i),substitute(value),value)
}
obj <- structure(list(1),class="probe")
stopifnot(identical(f(obj,stop("lazy"),2L),list(quote(`*tmp*`),quote(i),quote(v),2L)))
stopifnot(identical(tryCatch(f(original,,1L),error=conditionMessage),"missing subscript"))
"#,
        )
        .unwrap();
    for (name, index, value) in [
        ("rhs", 2, 6),
        ("idx", 9, 1),
        ("result", 16, 1),
        ("lit", 1, 16),
        ("key", 8, 16),
    ] {
        install(&mut session, name, &replace_word(index, value));
    }
    session
        .eval_script(
            r#"
invisible(compiler::enableJIT(0L))
stopifnot(identical(body(f),body(rhs)),identical(body(f),body(idx)),
          identical(rhs(original,2L,stop("unused")),list(a=1L,b=2L)),
          identical(idx(original,stop("unused"),1L),list(a=1L,b=2L)),
          identical(result(original,1L,9L),9L),
          identical(lit(original,2L,stop("unused")),list(a=1L,b=quote(v))),
          identical(key(original,stop("unused"),9L),list(a=1L,b=2L,i=9L)))
invisible(gc())
invisible(compiler::enableJIT(3L))
g <- unserialize(serialize(rhs,NULL))
stopifnot(identical(g(c(5L,6L),2L,stop("unused")),c(5L,2L)))
"#,
        )
        .unwrap();
}

#[test]
fn compiled_double_bracket_rejects_empty_stack_bad_joins_and_constants_before_forcing() {
    let mut session = Session::try_new().expect("initialize session");
    for (index, value) in [
        (1, 111),
        (1, 108),
        (7, 11),
        (7, 13),
        (7, -1),
        (7, i32::MAX),
        (6, -1),
        (9, i32::MAX),
        (11, 1),
        (13, 0),
    ] {
        install(&mut session, "bad", &replace_word(index, value));
        session
            .eval_script(
                r#"
touched <- FALSE
msg <- tryCatch(bad(list(1L), 1L, { touched <<- TRUE; 7L }), error=conditionMessage)
stopifnot(identical(msg,"invalid byte code constant"), !touched)
"#,
            )
            .unwrap();
    }
}

#[test]
fn imported_numeric_switch_merges_shadowed_call_and_direct_no_match() {
    let mut session = Session::try_new().expect("initialize session");
    let bytes = include_bytes!("fixtures/gnu-bytecode-calls/switch-merge.rds");
    install(&mut session, "f", bytes);
    session
        .eval_script(
            r#"
hits <- 0L
shadow <- function(msg) {
    stopifnot(identical(msg, "empty alternative in numeric switch"))
    invisible(gc())
    hits <<- hits + 1L
    27L
}
stopifnot(identical(withVisible(f(1L, shadow)), list(value=NULL, visible=TRUE)),
          identical(f(2, stop("lazy")), 2L), is.null(f(3L, shadow)),
          identical(f(as.raw(2), shadow), 2L), hits == 1L,
          identical(tryCatch(f(1L, base::stop), error=conditionMessage),
                    "empty alternative in numeric switch"),
          identical(tryCatch(f("a", shadow), error=conditionMessage),
                    "numeric EXPR required for 'switch' without named alternatives"))
g <- unserialize(serialize(f, NULL))
stopifnot(identical(.Internal(disassemble(.Internal(bodyCode(f))))[[2L]],
                    .Internal(disassemble(.Internal(bodyCode(g))))[[2L]]),
          is.null(g(1L, shadow)), hits == 2L, identical(g(2L, shadow), 2L))
"#,
        )
        .unwrap();
    let needle = [12_i32, 20, 1, 102].map(i32::to_be_bytes).concat();
    let offset = bytes
        .windows(needle.len())
        .position(|w| w == needle)
        .unwrap();
    // At pc 14, POP would work after the synthetic call, but underflow
    // on the direct no-match branch. Also reject jumps into operands and
    // bad constants before evaluating the selector.
    for (index, value) in [(14, 4_i32), (16, 22), (20, i32::MAX), (11, -1)] {
        let mut corrupt = bytes.to_vec();
        let start = offset + 4 * index;
        corrupt[start..start + 4].copy_from_slice(&value.to_be_bytes());
        install(&mut session, "bad", &corrupt);
        session
            .eval_script(
                r#"
touched <- FALSE
msg <- tryCatch(bad({ touched <<- TRUE; 1L }, base::stop), error=conditionMessage)
stopifnot(identical(msg, "invalid byte code constant"), !touched)
"#,
            )
            .unwrap();
    }
    session
        .eval_script("stopifnot(identical(f(2L, shadow), 2L), hits == 2L)")
        .unwrap();
}

#[test]
fn methods_switch_joins_keep_the_pinned_gnu_stream_through_gc_and_serialization() {
    let mut session = Session::try_new().expect("initialize session");
    session.eval_script(r#"
stopifnot(require(methods))
e <- asNamespace("methods")
for (name in c(".validDataPartClass", "asMethodDefinition", "getDataPart", "newBasic", "setMethod")) {
    f <- get(name, e, inherits=FALSE)
    invisible(gc())
    code <- .Internal(bodyCode(f))
    stopifnot(typeof(code) == "bytecode")
    d <- .Internal(disassemble(code))
    w <- d[[2L]]
    pool <- d[[3L]]
    pc <- c(.validDataPartClass=46L, asMethodDefinition=19L, getDataPart=202L, newBasic=18L, setMethod=782L)[[name]]
    stopifnot(w[[1L]] == 12L, identical(pool[[1L]], body(f)),
              identical(w[pc + c(-10L,-5L,-3L,-1L,1L)], c(102L,23L,34L,38L,17L)))
    jumps <- pool[[w[[pc - 6L]] + 1L]]
    stopifnot(any(jumps == pc - 6L), jumps[[length(jumps)]] == pc)
    g <- unserialize(serialize(f,NULL))
    invisible(gc())
    stopifnot(identical(.Internal(disassemble(.Internal(bodyCode(g))))[[2L]], w),
              identical(body(f),body(g)))
    cat(name, length(w), length(pool), pc, sum(w), "\n")
}
"#).unwrap();
}

#[test]
fn wire_versions_normalize_and_unknown_opcodes_never_execute_retained_source() {
    let fixture = include_bytes!("fixtures/gnu-bytecode-calls/identity-promise.rds");
    let needle = [12_i32, 23].map(i32::to_be_bytes).concat();
    let start = fixture
        .windows(needle.len())
        .position(|w| w == needle)
        .unwrap();
    let mut session = Session::try_new().expect("initialize session");
    for version in 8_i32..=13 {
        let mut bytes = fixture.to_vec();
        bytes[start..start + 4].copy_from_slice(&version.to_be_bytes());
        install(&mut session, "f", &bytes);
        if (9..=12).contains(&version) {
            session.eval_script("stopifnot(.Internal(disassemble(.Internal(bodyCode(f))))[[2L]][1L]==12L, f(42L)==42L)").unwrap();
        } else {
            session
                .eval_script("stopifnot(typeof(.Internal(bodyCode(f)))=='language', f(42L)==42L)")
                .unwrap();
        }
    }
    for opcode in [-1_i32, 129, i32::MAX] {
        let mut bytes = fixture.to_vec();
        bytes[start + 4..start + 8].copy_from_slice(&opcode.to_be_bytes());
        let raw = bytes
            .iter()
            .map(u8::to_string)
            .collect::<Vec<_>>()
            .join(",");
        session.eval_script(&format!("stopifnot(identical(tryCatch(unserialize(as.raw(c({raw}))),error=conditionMessage),'unknown instruction code'))")).unwrap();
    }
}
