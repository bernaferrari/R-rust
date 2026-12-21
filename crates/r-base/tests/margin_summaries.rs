#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn margin_wrappers_match_arguments_once_and_restore_dimension_names() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
m <- matrix(c(NA,NaN,1,4,2,NA),2,dimnames=list(c("a","b"), LETTERS[1:3]))
count <- 0L
res <- rowSums(x={count <- count + 1L; m}, na.rm=TRUE)
stopifnot(identical(count,1L),identical(res,c(a=3,b=4)),
          identical(res,rowSums(m,TRUE)),
          identical(colMeans(m,TRUE),c(A=NaN,B=2.5,C=2)),
          identical(colMeans(data.frame(a=1L:3L,b=3L:1L)),c(a=2,b=2)))
z <- array(1:12,c(2,3,2),dimnames=list(i=c("a","b"),j=letters[1:3],k=c("A","B")))
stopifnot(identical(rowMeans(z,FALSE,2L),matrix(as.double(4:9),2,3,dimnames=dimnames(z)[1:2])),
          identical(colSums(z),matrix(c(3,7,11,15,19,23),3,2,dimnames=dimnames(z)[2:3])),
          identical(colMeans(z,FALSE,2L),c(A=3.5,B=9.5)))
"#,
        )
        .unwrap();
}

#[test]
fn internal_margins_reduce_only_the_requested_rectangle_and_check_their_arguments() {
    Session::try_new().expect("initialize session").eval_script(r#"
stopifnot(identical(.colMeans(1:7,2L,3L),c(1.5,3.5,5.5)),
          identical(.rowSums(1:7,2L,3L),c(9,12)),
          identical(.colSums(c(TRUE,NA,FALSE,TRUE),2L,2L),c(NA,1)),
          identical(.rowMeans(c(NA,3L,4L,1L),2L,2L,TRUE),c(4,2)),
          identical(.rowMeans(numeric(),2L,0L),c(NaN,NaN)),
          identical(.colSums(numeric(),0L,2L),c(0,0)),
          identical(.colSums(1:6,"2",3.4,"T"),c(3,7,11)))
mixed <- c(NaN, NA_real_, NA_real_, NaN)
stopifnot(identical(.colSums(mixed,2,2), c(NA_real_,NA_real_)),
          identical(.rowSums(mixed,2,2,TRUE), c(0,0)))
cm <- matrix(complex(real=c(1,NaN,5,7), imaginary=c(2,4,NaN,8)),2)
stopifnot(identical(Re(rowSums(cm)), c(6,NaN)),
          identical(Im(rowSums(cm)), c(NaN,12)),
          identical(rowSums(cm,TRUE),c(1+2i,7+8i)),
          identical(colMeans(cm,TRUE),c(1+2i,7+8i)),
          identical(rowMeans(matrix(c(Inf,1,-Inf,6),2)),c(NaN,3.5)))
local({
    rowMeans <- function(...) stop("shadowed")
    stopifnot(identical(.Internal(rowMeans(c(1L,NA,3L,4L), {gc();2L}, 2L, TRUE)),c(2,4)))
})
err <- function(expr) tryCatch(expr,error=conditionMessage)
stopifnot(identical(err(rowSums(1:5)), "'x' must be an array of at least two dimensions"),
          identical(err(colMeans(cm,dims=2L)), "invalid 'dims'"),
          identical(err(rowSums(cm,dims=c(1L,2L))), "invalid 'dims'"),
          identical(err(.colSums(numeric(),1L,2L)), "'x' is too short"),
          identical(err(.colSums("a",1L,1L)), "'x' must be numeric or complex"),
          identical(err(.colSums(1:6,-1L,2L)), "invalid 'n' argument"),
          identical(err(.rowSums(1:6,2L,-1L)), "invalid 'p' argument"),
          identical(err(.rowSums(1:6,NA_integer_,2L)), "vector size cannot be NA"),
          identical(err(.rowSums(1:6,NaN,2L)), "vector size cannot be NA/NaN"),
          identical(err(.colSums(1:6,2L,3L,NA)), "invalid 'na.rm' argument"),
          identical(err(.Internal(colSums(1:4))), "1 argument passed to .Internal(colSums) which requires 4"))
"#).unwrap();
}

#[test]
fn compact_prefix_needs_only_the_result_and_large_empty_margins_are_budgeted() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 512 * 1024);
    // GNU serialize(1:1000000, NULL, ascii=TRUE) supplies a compact
    // input independently of the colon operator's dense allocation policy.
    session
        .eval_script(
            r#"
wire <- charToRaw("A\n3\n263936\n197888\n5\nUTF-8\n238\n2\n1\n262153\n14\ncompact_intseq\n2\n1\n262153\n4\nbase\n2\n13\n1\n13\n254\n14\n3\n1000000\n1\n1\n254\n")
stopifnot(identical(.rowSums(unserialize(wire), 2, 3), c(9,12)))
"#,
        )
        .unwrap();
    let err = session
        .eval_script(".colMeans(numeric(),0L,1000000L)")
        .unwrap_err();
    assert!(err.to_string().contains("memory limit exceeded"), "{err}");
    assert!(!session.heap.limits.memory_cap_tripped);
    assert_eq!(session.eval_script("1L").unwrap(), "[1] 1\n");
}
