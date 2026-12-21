#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn live_file_input() {
    Session::try_new().expect("initialize session")
        .eval_script(
            r##"
p <- tempfile()
writeBin(as.raw(1:3), p)
r <- file(p, "rb")
w <- file(p, "ab")
writeBin(as.raw(4:5), w)
close(w)
stopifnot(identical(readBin(r,"raw",5),as.raw(1:5)))
w <- file(p,"ab")
writeBin(as.raw(6),w)
close(w)
stopifnot(identical(readBin(r,"raw",2),as.raw(6)), identical(seek(r,-1,origin="end"),6), identical(readBin(r,"raw",2),as.raw(6)))
writeBin(as.raw(7:8),p)
stopifnot(identical(seek(r,-1,origin="end"),6), identical(seek(r),1), identical(readBin(r,"raw",4),as.raw(8)))
close(r)
writeLines(c("a","b"),p)
r <- file(p,"r")
stopifnot(identical(readLines(r,1),"a"))
w <- file(p,"a")
writeLines(c("c","d"),w)
close(w)
stopifnot(identical(readLines(r),c("b","c","d")),identical(seek(r,0,origin="end"),8),identical(seek(r),8))
close(r)
payload <- strrep("z",4095)
writeBin(charToRaw(paste0(payload,"\r\ntwo\rthree\n")),p)
r <- file(p)
open(r,"rb")
stopifnot(identical(readLines(r,1),payload),identical(seek(r),4097),identical(readLines(r,1),"two"), identical(readLines(r,1),"three"))
close(r)
writeBin(c(payload,"b","cd"),p)
r <- file(p,"rb")
stopifnot(identical(readBin(r,"character",1),payload),identical(seek(r),4096),identical(readBin(r,"character",2),c("b","cd")))
close(r)
r <- file(p,"rb")
stopifnot(identical(readChar(r,c(1,4094),useBytes=TRUE),c("z",strrep("z",4094))), identical(seek(r),4095))
close(r)
r <- file(p,"wb")
invisible(serialize(1:2,r))
invisible(serialize("frame",r))
close(r)
r <- file(p,"rb")
stopifnot(identical(unserialize(r),1:2),identical(unserialize(r),"frame"))
close(r)
for (codec in list(gzfile,bzfile,xzfile)) {
    w <- codec(p,"wb")
    writeBin(as.raw(1:3),w)
    close(w)
    r <- codec(p,"rb")
    stopifnot(identical(readBin(r,"raw",1),as.raw(1)), identical(readBin(r,"raw",3),as.raw(2:3)))
    close(r)
}
invisible(unlink(p))
"##,
        )
        .unwrap();
}

#[test]
fn admitting_small_requests_does_not_depend_on_the_size_of_the_file() {
    let mut session = Session::try_new().expect("initialize session");
    r_core::vfile::enable_browser_files(&mut session.heap);
    let mut bytes = vec![b'x'; 1024 * 1024];
    bytes[..5].copy_from_slice(b"abc\n\0");
    r_core::vfile::import_browser_file(&mut session.heap, "data", bytes).unwrap();
    session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 256 * 1024);
    session
        .eval_script(
            r#"
r <- file("/data", "rb")
stopifnot(identical(readLines(r,1),"abc"),identical(seek(r),4))
invisible(seek(r,0))
stopifnot(identical(readBin(r,"character",1),"abc\n"),identical(seek(r),5))
invisible(seek(r,0))
stopifnot(identical(readChar(r,2,useBytes=TRUE),"ab"),identical(seek(r),2))
"#,
        )
        .unwrap();
    let error = session
        .eval_script("readBin(r,'raw',1000000)")
        .unwrap_err()
        .to_string();
    assert!(error.contains("memory limit exceeded"), "{error}");
    assert!(!session.heap.limits.memory_cap_tripped);
    session
        .eval_script(
            r#"
stopifnot(identical(seek(r),2), identical(readBin(r,"raw",1),charToRaw("c")))
invisible(seek(r,-1,origin="end"))
stopifnot(identical(readBin(r,"raw",1000000),charToRaw("x")))
close(r)
"#,
        )
        .unwrap();
}

#[test]
fn virtual_file_connection_observes_appends_without_a_snapshot() {
    let mut session = Session::try_new().expect("initialize session");
    r_core::vfile::enable_browser_files(&mut session.heap);
    session
        .eval_script(
            r#"
writeBin(as.raw(1:2),"/v")
r <- file("/v","rb")
w <- file("/v","ab")
writeBin(as.raw(3:4),w)
close(w)
stopifnot(identical(readBin(r,"raw",4),as.raw(1:4)))
close(r)
"#,
        )
        .unwrap();
}

#[test]
fn text_file_reads_transparently_decode_all_three_codecs() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
p <- tempfile()
for (codec in list(gzfile,bzfile,xzfile)) {
    w <- codec(p,"wb")
    writeBin(charToRaw("alpha\nbeta\ngamma\n"),w)
    close(w)
    r <- file(p,"rt")
    stopifnot(identical(readLines(r,1),"alpha"),
              identical(readLines(r,2),c("beta","gamma")),
              identical(readLines(r),character()))
    close(r)
    r <- file(p)
    stopifnot(identical(readLines(r,2),c("alpha","beta")))
    close(r)
    stopifnot(identical(readLines(p,n=2),c("alpha","beta")))
    r <- file(p,"rb")
    magic <- readBin(r,"raw",3)
    stopifnot(identical(magic,as.raw(c(31,139,8))) ||
              identical(magic,as.raw(c(66,90,104))) ||
              identical(magic,as.raw(c(253,55,122))))
    close(r)
}
invisible(unlink(p))
"#,
        )
        .unwrap();
}
