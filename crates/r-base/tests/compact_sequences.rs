#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn gnu_compact_integer_sequences_are_usable_before_expansion() {
    // GNU serialize(list(a=1:3,b=c("x",NA)), NULL, version=3).
    // Each operation receives a fresh lazy value.
    Session::try_new().expect("initialize session").eval_script(r#"
wire <- as.raw(c(88,10,0,0,0,3,0,4,7,0,0,3,5,0,0,0,0,5,85,84,70,45,56,0,0,2,19,0,0,0,2,0,0,0,238,0,0,0,2,0,0,0,1,0,4,0,9,0,0,0,14,99,111,109,112,97,99,116,95,105,110,116,115,101,113,0,0,0,2,0,0,0,1,0,4,0,9,0,0,0,4,98,97,115,101,0,0,0,2,0,0,0,13,0,0,0,1,0,0,0,13,0,0,0,254,0,0,0,14,0,0,0,3,64,8,0,0,0,0,0,0,63,240,0,0,0,0,0,0,63,240,0,0,0,0,0,0,0,0,0,254,0,0,0,16,0,0,0,2,0,4,0,9,0,0,0,1,120,0,0,0,9,255,255,255,255,0,0,4,2,0,0,0,1,0,4,0,9,0,0,0,5,110,97,109,101,115,0,0,0,16,0,0,0,2,0,4,0,9,0,0,0,1,97,0,4,0,9,0,0,0,1,98,0,0,0,254))
x <- list(a=1:3,b=c("x",NA))
decode <- function() unserialize(wire)
stopifnot(identical(decode(), x), identical(x, decode()), identical(decode(), decode()),
          identical(paste(decode()$a,collapse="|"), "1|2|3"),
          identical(mean(decode()$a), 2), identical(sum(decode()$a), 6L), identical(prod(decode()$a), 6),
          identical(min(decode()$a), 1L), identical(decode()$a[2], 2L),
          identical(c(decode()$a,4L), 1:4), identical(rep(decode()$a,2),rep(1:3,2)),
          identical(matrix(decode()$a,1), matrix(1:3,1)),
          identical(unlist(decode()), unlist(x)),
          identical(capture.output(cat(decode()$a)), "1 2 3"),
          identical(capture.output(dput(decode()$a)), "1:3"))
stopifnot(any(decode()$a),
          identical(match(decode()$a,2:4), c(NA_integer_,1L,2L)),
          identical(match(2:4,decode()$a), c(2L,3L,NA_integer_)),
          identical(sprintf("%d",decode()$a), c("1","2","3")),
          identical(letters[decode()$a], letters[1:3]),
          identical(matrix(1:9,3)[decode()$a,], matrix(1:9,3)),
          identical(atan2(decode()$a,1:3), atan2(1:3,1:3)),
          identical(unname(cbind(decode()$a,decode()$a)), matrix(1:3,3,2)),
          identical(unname(rbind(decode()$a,decode()$a)), matrix(1:3,2,3,byrow=TRUE)),
          identical(duplicated(list(decode()$a,1:3)),c(FALSE,TRUE)))
v <- matrix(1:9,3)
v[decode()$a,1] <- 5L
stopifnot(identical(v[,1],rep(5L,3)))
"#).unwrap();
}

#[test]
fn compact_reductions_do_not_require_a_dense_payload() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 2 * 1024 * 1024);
    // GNU serialize(10000000:1, NULL, ascii=TRUE), 40 MB when dense.
    session.eval_script(r#"
desc <- charToRaw("A\n3\n263936\n197888\n5\nUTF-8\n238\n2\n1\n262153\n14\ncompact_intseq\n2\n1\n262153\n4\nbase\n2\n13\n1\n13\n254\n14\n3\n10000000\n10000000\n-1\n254\n")
stopifnot(identical(sum(unserialize(desc)),50000005000000),
          identical(sum(unserialize(desc), 2L),50000005000002),
          identical(sum(unserialize(desc), 2+1i),50000005000002+1i),
          identical(mean(unserialize(desc)),5000000.5),
          identical(min(unserialize(desc)),1L),
          identical(max(unserialize(desc)),10000000L),
          any(unserialize(desc)),all(unserialize(desc)))
cross <- charToRaw("A\n3\n263936\n197888\n5\nUTF-8\n238\n2\n1\n262153\n14\ncompact_intseq\n2\n1\n262153\n4\nbase\n2\n13\n1\n13\n254\n14\n3\n3\n-1\n1\n254\n")
stopifnot(any(unserialize(cross)), !all(unserialize(cross)),
          identical(sum(unserialize(cross)), 0L))
"#).unwrap();
}

#[test]
fn long_integer_ranges_stay_compact_through_inspection_and_indexing() {
    let mut session = Session::try_new().expect("initialize session");
    session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 4 * 1024 * 1024);
    let output = session.eval_script(r#"
x <- -199900000:2e9
n <- 2199900001
stopifnot(identical(length(x), n), identical(typeof(x), "integer"),
          is.integer(x), is.numeric(x), is.vector(x), is.atomic(x),
          identical(mean(x), 900050000),
          identical(min(x), -199900000L), identical(max(x), 2000000000L),
          identical(x[c(1, 2, 0, n, n+1, NA)], c(-199900000L,-199899999L,2000000000L,NA_integer_,NA_integer_)),
          identical(x[[n]], 2000000000L))
invisible(gc())
y <- 2e9:-199900000
stopifnot(identical(y[c(n,1,n)], c(-199900000L,2000000000L,-199900000L)),
          identical(y[[n]], -199900000L), identical(sum(x),sum(y)),
          identical((-199900000:2e9)[{invisible(gc()); 1:3}], -199900000:-199899998),
          identical((2e9:-199900000)[[{invisible(gc()); n}]], -199900000L))

.Internal(inspect(x))
stopifnot(identical(.Internal(address(x)),.Internal(address(x))),
          .Internal(named(x)) >= 0L, .Internal(refcnt(x)) >= 0L)
stopifnot(identical(length(x[-1L]), n - 1),
          identical(x[-c(1L,2L)][[1L]], -199899998L),
          identical(y[-n][[n-1]], -199899999L),
          identical(x[FALSE], integer()), identical(length(x[TRUE]), n),
          identical(x[-(n+1)][[n]], 2000000000L),
          identical(tryCatch(x[c(-1, 1)], error=conditionMessage),
                    "only 0's may be mixed with negative subscripts"))
for (op in list(function() c(x), function() x[-2L], function() x[c(TRUE,FALSE)])) {
    err <- tryCatch(op(), error=conditionMessage)
    stopifnot(is.character(err), err %in% c("memory limit exceeded", "allocation is too large"))
}
invisible(gc())
stopifnot(identical(length(x), n), identical(x[[n]], 2000000000L))
"#).unwrap();
    assert_eq!(output, "rport <integer> (len=2199900001)\n");
}
