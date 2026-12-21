use r_runtime::embed::PureSession;

#[test]
fn anonymous_connections_match_gnu_without_creating_files() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    let result = session
        .eval_output(&format!(
            "{{\n{}\n}}",
            include_str!("../../../website/tests/fixtures/anonymous-contract.R")
        ))
        .unwrap();
    assert_eq!(result.trim(), "[1] TRUE");
    assert!(session.list_files().is_empty());
}

#[test]
fn binary_records_and_offsets_survive_across_calls() {
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    let result = session.eval_output(r#"
        writeBin(c("hello", "", "β"), "records.bin")
        con <- file("records.bin", "rb")
        stopifnot(identical(readBin(con, "character", n=0), character()),
                  identical(readBin(con, character()), "hello"),
                  identical(readBin(con, "character", 2), c("", "β")))
        close(con)
        bytes <- as.raw(c(65, 0))
        con <- rawConnection(bytes)
        stopifnot(identical(summary(con)$description, "bytes"),
                  identical(readBin(con, "character", 3), "A"),
                  identical(readBin(bytes, "character", 3), c("A", "", "")))
        close(con)
        a <- file("append.bin", "ab")
        b <- file("append.bin", "ab")
        writeBin(as.raw(1), a)
        writeBin(as.raw(2), b)
        writeBin(as.raw(3), a)
        close(a)
        close(b)
        stopifnot(identical(readBin("append.bin", raw(), 3), as.raw(1:3)))
        for (endian in c("big", "little")) {
            bytes <- writeBin(c(-2L, 300L), raw(), size=2, endian=endian)
            stopifnot(identical(readBin(bytes, "int", n=2, size=2, endian=endian), c(-2L,300L)))
            bytes <- writeBin(c(1.5, -2), raw(), size=4, endian=endian)
            stopifnot(identical(readBin(bytes, double(), n=2, size=4, endian=endian), c(1.5,-2)))
        }
        stopifnot(withVisible(writeBin(1L, raw()))$visible, !withVisible(writeBin(1L, "value.bin"))$visible)
        TRUE
    "#).unwrap();
    assert_eq!(result.trim(), "[1] TRUE");
}

#[test]
fn gzcon_reads_browser_connection_bytes_without_changing_the_source() {
    // A single-member gzip stream for alpha\t1\nbeta\t2\n.
    const GZIP: &[u8] = &[
        31, 139, 8, 0, 0, 0, 0, 0, 2, 255, 75, 204, 41, 200, 72, 228, 52, 228, 74, 74, 45, 73, 228,
        52, 226, 2, 0, 93, 220, 253, 18, 15, 0, 0, 0,
    ];
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    session.import_file("wrapped.gz", GZIP);
    session.import_file("bad.gz", &[31, 139, 7, 1, 2]);
    let result = session
        .eval_output(
            r#"
        con <- file('wrapped.gz', 'rb')
        wrapped <- gzcon(con)
        stopifnot(identical(class(wrapped), c('gzcon', 'connection')),
                  identical(class(con), c('file', 'connection')),
                  identical(readLines(wrapped), c('alpha\t1', 'beta\t2')))
        close(wrapped)
        bad <- file('bad.gz', 'rb')
        failed <- tryCatch({ gzcon(bad); FALSE }, error = function(e) TRUE)
        stopifnot(failed)
        close(bad)
        stopifnot(identical(1 + 1, 2))
        TRUE
    "#,
        )
        .unwrap();
    assert_eq!(result.trim(), "[1] TRUE");
    assert_eq!(session.export_file("wrapped.gz").unwrap(), GZIP);
}

#[test]
fn count_fields_temporary_opens_browser_and_gzip_connections() {
    // gzip-compressed "alpha beta\n1 2 # tail\n\n\"a b\" c\n" with mtime zero.
    const GZIP: &[u8] = &[
        31, 139, 8, 0, 0, 0, 0, 0, 0, 255, 75, 204, 41, 200, 72, 84, 72, 74, 45, 73, 228, 50, 84,
        48, 82, 80, 86, 40, 73, 204, 204, 225, 226, 82, 2, 138, 41, 41, 36, 115, 1, 0, 193, 20,
        168, 29, 31, 0, 0, 0,
    ];
    let mut session = PureSession::try_new().expect("initialize session");
    session.enable_browser_files();
    session.import_file("fields.txt", b"alpha beta\n1 2 # tail\n\n\"a b\" c\n");
    session.import_file("fields.gz", GZIP);
    let result = session
        .eval_output(
            r#"
        f <- file('fields.txt')
        stopifnot(identical(utils::count.fields(f, comment.char='#'), c(2L,2L,2L)), !isOpen(f))
        f <- file('fields.txt')
        stopifnot(identical(utils::count.fields(f, comment.char=''), c(2L,4L,2L)), !isOpen(f))
        z <- gzfile('fields.gz')
        stopifnot(identical(utils::count.fields(z, comment.char='#'), c(2L,2L,2L)), !isOpen(z))
        TRUE
    "#,
        )
        .unwrap();
    assert_eq!(result.trim(), "[1] TRUE");
    assert_eq!(session.export_file("fields.gz").unwrap(), GZIP);
}
