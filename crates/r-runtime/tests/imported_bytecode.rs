#![forbid(unsafe_code)]
use r_base::session::Session;

// Edit a copy of the GNU fixture exactly as the production profiler does.
// The call and promise source expressions remain unchanged on the wire.
fn edited(bytes: &[u8], index: i32) -> (Vec<u8>, usize) {
    let mut payload = bytes.to_vec();
    let needle = [12_i32, 20, 0, 1].map(i32::to_be_bytes).concat();
    let offset = payload
        .windows(needle.len())
        .position(|x| x == needle)
        .unwrap();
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
    session
        .eval_script(&format!("{name} <- unserialize(as.raw(c({raw})))"))
        .unwrap();
}

fn compiled_promise(bytes: &[u8], index: i32) -> Session {
    let mut session = Session::new();
    install(&mut session, "f", &edited(bytes, index).0);
    session
}

#[test]
fn compiled_literal_promises_and_retained_source_survive_roundtrip() {
    let mut session = compiled_promise(
        include_bytes!("fixtures/gnu-bytecode-calls/identity-promise.rds"),
        0,
    );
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
    );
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
        );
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
    let mut session = compiled_promise(bytes, 0);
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
