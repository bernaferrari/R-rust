#![forbid(unsafe_code)]

use r_base::{call_primitive, session::Session};
use r_core::{
    eval::{EvalError, EvalResult, RSignal},
    id::ValueId,
    object::RObject,
    parser::parse_native_expressions,
    primitive_ids::{BRACE, FOR, IF, PrimitiveId, REPEAT, WHILE},
};

// do.call builds a language object and re-enters eval. Invoke the
// primitive registry explicitly to exercise the other entry point too.
fn registry(s: &mut Session, id: PrimitiveId, text: &str) -> EvalResult {
    let parsed = parse_native_expressions(text, &mut s.heap, &mut s.interner);
    assert!(parsed.is_ok(), "parse failed: {parsed:?}");
    let call = parsed.unwrap_or_default()[0];
    let call_obj = s.heap.object(call);
    assert!(
        matches!(call_obj, Some(RObject::Language { .. })),
        "expected a control form"
    );
    let Some(&RObject::Language { cdr, .. }) = call_obj else {
        return Ok(ValueId::NIL);
    };
    let before = s.heap.eval.eval_roots.frame_depth();
    let result = call_primitive(&mut s.heap, &mut s.interner, id, cdr, s.global_env);
    assert_eq!(s.heap.eval.eval_roots.frame_depth(), before);
    assert!(s.heap.eval.loop_frames.is_empty());
    result
}

#[test]
fn registry_control_forms_share_visibility_and_loop_safepoints() {
    let mut s = Session::try_new().expect("initialize session");
    let value = registry(
        &mut s,
        IF,
        "if (TRUE) invisible(3L) else stop('wrong branch')",
    )
    .unwrap();
    assert!(!s.heap.eval.visible);
    assert!(matches!(s.heap.object(value), Some(RObject::Integer(v)) if v == &[3]));
    let value = registry(&mut s, BRACE, "{ x <- 0L; 1L }").unwrap();
    assert!(s.heap.eval.visible);
    assert!(matches!(s.heap.object(value), Some(RObject::Integer(v)) if v == &[1]));
    assert_eq!(
        registry(&mut s, WHILE, "while (NA) break"),
        Err(RSignal::error(EvalError::TypeError(
            "missing value where TRUE/FALSE needed"
        )))
    );
    s.eval_script("seen <- character(); gctorture(TRUE)")
        .unwrap();
    for (id, source) in [
        (WHILE, "while (x < 3L) { x <- x + 1L; next }"),
        (REPEAT, "repeat { x <- x - 1L; if (!x) break }"),
        (
            FOR,
            "for (item in factor(c('b','a',NA))) seen <- c(seen,item)",
        ),
        (FOR, "for (item in list(1L,2L,3L)) x <- x + item"),
    ] {
        let before = s.heap.mid_eval_collection_count();
        assert_eq!(registry(&mut s, id, source), Ok(ValueId::NIL));
        assert!(!s.heap.eval.visible);
        assert!(s.heap.mid_eval_collection_count() >= before + 3, "{source}");
    }
    s.eval_script("gctorture(FALSE); stopifnot(x==6L,identical(seen,c('b','a',NA_character_)))")
        .unwrap();
}

#[test]
fn direct_and_do_call_control_forms_match_gnu() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
for (what in list("if", .Primitive("if"))) {
    x <- withVisible(do.call(what,list(FALSE,quote(stop("unselected")))))
    stopifnot(identical(x,withVisible(if(FALSE)stop("unselected"))))
    x <- withVisible(do.call(what,list(TRUE,quote(invisible(8L)),quote(stop("unselected")))))
    stopifnot(identical(x,withVisible(if(TRUE)invisible(8L) else stop("unselected"))))
}
x <- 0L
value <- withVisible(do.call("{",list(quote(x <- x+1L), quote(invisible(x)))))
stopifnot(identical(value,list(value=1L,visible=FALSE)),x==1L)
out <- integer()
v <- withVisible(do.call("while",list(quote(x<6L),quote({
    x <- x+1L
    if(x==3L) next
    if(x==5L) break
    out <- c(out,x)
}))))
stopifnot(identical(v,withVisible(while(FALSE)1)),identical(out,c(2L,4L)))
v <- withVisible(do.call(.Primitive("repeat"),list(quote({
    x <- x-1L
    if (x>1L) next
    break
}))))
stopifnot(identical(v,withVisible(repeat break)),x==1L)
e <- new.env()
e$result <- character()
labels <- factor(c("z","a",NA_character_))
v <- withVisible(do.call("for",list(quote(item),labels,
                   quote({gc();result<-c(result,item)})), envir=e))
direct <- character()
v0 <- withVisible(for(item in labels) direct <- c(direct,item))
stopifnot(identical(v,v0), identical(direct,c("z","a",NA_character_)),
          identical(e$result,direct), identical(e$item,NA_character_))
z <- 4L
do.call("for",list(quote(z),NULL,quote(stop("empty"))))
stopifnot(is.null(z))
f <- function() {
    on.exit(x <<- x+1L)
    do.call("for",list(quote(i),list(1L,2L,3L),quote({if(i==2L)return(i)})))
    42L
}
stopifnot(identical(f(),2L), x==2L)
messageOf <- function(expr) tryCatch(expr,error=conditionMessage)
stopifnot(identical(messageOf(do.call("while",list(NA,quote(break)))),
                    messageOf(while(NA)break)),
          identical(messageOf(do.call("if",list(c(TRUE,FALSE),0L))),
                    messageOf(if(c(TRUE,FALSE))0L)))
"#,
        )
        .unwrap();
}
