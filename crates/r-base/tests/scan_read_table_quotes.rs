#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn scan_and_read_table_honor_field_start_quotes_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"x <- c("a b' c",
"'d e' f g",
"h i 'j",
"k l m'")
y <- data.frame(V1 = c("a", "d e", "h"), V2 = c("b'", "f", "i"), V3 = c("c", "g", "j\nk l m"))
f <- tempfile()
writeLines(x, f)
cat('count',paste(count.fields(f),collapse=','),'\n')
z <- read.table(f)
cat('z dim',dim(z),'class',class(z),'\n')
print(z)
cat('ident',identical(z,y),'\n')
cat('scan',paste(scan(f,''),collapse='|'),'\n')
"#,
        )
        .expect("scan/read.table quote probe");
    assert_eq!(
        output,
        concat!(
            "count 3,3,NA,3 \n",
            "z dim 3 3 class data.frame \n",
            "   V1 V2       V3\n",
            "1   a b'        c\n",
            "2 d e  f        g\n",
            "3   h  i j\\nk l m\n",
            "ident TRUE \n",
            "scan a|b'|c|d e|f|g|h|i|j\nk l m \n",
        )
    );
}

#[test]
fn fixed_width_records_preserve_fields_and_forward_table_options() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
        f <- tempfile()
        writeLines(c("123ABC123", "123#3 123", "123XYZ123"), f)
        x <- read.fwf(f, c(3,3,3), comment.char = "")
        stopifnot(identical(x$V2, c("ABC", "#3 ", "XYZ")))
        writeLines(c("ignore", '10x "A" ', "20x B   ", "30x C   "), f)
        for (strip in c(FALSE, TRUE)) {
            x <- read.fwf(f, c(2,-1,5), skip = 1, n = 2, strip.white = strip,
                          col.names = c("id", "my name"))
            stopifnot(identical(x$id, c(10L, 20L)),
                      identical(x$my.name, if (strip) c('"A"', "B") else c(' "A" ', " B   ")))
        }
        writeLines(c(" 1ab", " 2cd", " 3ef", " 4gh"), f)
        x <- read.fwf(f, list(c(2, 2), c(2, 2)), buffersize = 2)
        stopifnot(identical(x$V1, c(1L, 3L)), identical(x$V4, c("cd", "gh")))
        writeLines(c("12a#x", "34b  "), f)
        x <- read.fwf(f, c(2, 0, 3))
        stopifnot(identical(x$V2, c(NA, NA)), identical(x$V3, c("a", "b  ")))
        unlink(f)
    "##,
        )
        .unwrap();
}

#[test]
fn delimited_reader_respects_quotes_and_comment_boundaries() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
        x <- read.table(text = c("# skip", "id,label", '1," a # b "', "2, c # comment"),
                        sep = ",", header = TRUE, strip.white = TRUE, row.names = "id")
        stopifnot(identical(x$label, c(" a # b ", "c")))
        x <- read.csv(text = c("id,label", '1,"a,b"', "2,#still data"))
        stopifnot(identical(x$label, c("a,b", "#still data")))
    "##,
        )
        .unwrap();
}

#[test]
fn bounded_scan_leaves_open_connections_at_the_next_field() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
f <- tempfile()
cat("TITLE extra line", "235 335 535 735", "115 135 175", file=f, sep="\n")
con <- file(f, open="r")
res <- scan(con, skip=1, n=2, quiet=TRUE)
for (i in 1:3) res <- c(res, scan(con, n=2, quiet=TRUE))
close(con)
unlink(f)
stopifnot(identical(res, c(235, 335, 535, 735, 115, 135, 175)))
con <- textConnection(c("1 2", "3   4", "5 6"))
stopifnot(identical(scan(con,nmax=2,flush=TRUE,quiet=TRUE),c(1,3)),
          identical(readLines(con),c("4","5 6")))
close(con)
con <- textConnection(c("a,b,  c,d", "e,f"))
stopifnot(identical(scan(con, "", sep=",", n=2, quiet=TRUE),c("a","b")),
          identical(readLines(con),c("  c,d","e,f")))
close(con)
con <- textConnection(c("'a b'  'c d' #comment", "e f"))
stopifnot(identical(scan(con, "", n=1, quiet=TRUE), "a b"),
          identical(scan(con, "", nmax=1, comment.char='#',quiet=TRUE), "c d"),
          identical(readLines(con), "e f"))
close(con)
con <- textConnection(c("1 2", "3 4", "5 6"))
stopifnot(identical(scan(con, list(0,0), n=2, quiet=TRUE),list(1,2)),
          identical(readLines(con), c("3 4","5 6")))
close(con)
"#,
        )
        .expect("bounded scan leaves open connections at the next field");
}

#[test]
fn seeking_a_buffered_text_file_reports_its_physical_offset() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
f <- tempfile()
cat("1 2 345 6\n7 8 9\n",file=f)
con <- file(f,"rt")
stopifnot(identical(scan(con,n=2,quiet=TRUE),c(1,2)),
          identical(seek(con,0),16), identical(seek(con),0),
          identical(readLines(con,1L),"1 2 345 6"),
          identical(seek(con),10),identical(seek(con,0),16))
close(con)
cat("first\n",strrep("x",5000),"\n",file=f,sep="")
con <- file(f,"r")
stopifnot(identical(readLines(con,1L),"first"),
          identical(seek(con),6), identical(seek(con,2),4096),
          identical(readLines(con,1L),"rst"),
          identical(seek(con,0,origin="current"),4098),
          identical(seek(con),6), identical(seek(con,0),4098))
close(con)
con <- file(f,"rb")
stopifnot(identical(readLines(con,1L),"first"), identical(seek(con,0),6))
close(con)
unlink(f)
"#,
        )
        .unwrap();
}

#[test]
fn whitespace_scan_pushes_one_byte_back_until_the_next_text_read() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
f <- tempfile()
txt <- "1 2 345 6\n7 8 9\n"
cat(txt,file=f)
for (mode in c("rt","rb","raw")) {
    con <- if(mode=="raw") rawConnection(charToRaw(txt),"r") else file(f,mode)
    stopifnot(identical(scan(con,n=2,quiet=TRUE),c(1,2)),
              identical(seek(con),5), identical(pushBackLength(con),1L),
              identical(scan(con,n=1,quiet=TRUE),345),
              identical(seek(con),9), identical(pushBackLength(con),1L),
              identical(readLines(con,n=1),"6"), identical(pushBackLength(con),0L))
    invisible(seek(con,0))
    invisible(scan(con,n=2,quiet=TRUE))
    old <- seek(con,0,origin="current")
    stopifnot(identical(old,if(mode=="rt") 16 else 5), identical(seek(con),5),
              identical(pushBackLength(con),0L), identical(readLines(con,1),"45 6"))
    invisible(seek(con,0))
    invisible(scan(con,n=2,quiet=TRUE))
    clearPushBack(con)
    stopifnot(identical(readLines(con,1),"45 6"))
    close(con)
}
unlink(f)
con <- rawConnection(charToRaw(txt),"r")
invisible(scan(con,n=2,quiet=TRUE))
stopifnot(identical(rawToChar(readBin(con,"raw",1)),"4"),
          identical(readLines(con,1),"35 6"))
close(con)
con <- textConnection("a,b,c")
stopifnot(identical(scan(con,"",n=2,sep=",",quiet=TRUE),c("a","b")),
          identical(pushBackLength(con),0L), identical(readLines(con),"c"))
close(con)
"#,
        )
        .unwrap();
}

#[test]
fn bounded_table_reads_leave_the_next_record_on_the_connection() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
        con <- textConnection(c("skip", "# ignored", "", "name,age",
            '"Léa', 'A",9', '# ignored', '"X,Y",10', 'Z,11', '末,12'))
        x <- read.csv(con, nrows=2L, comment.char="#", skip=1L)
        stopifnot(identical(x$name, c("Léa\nA", "X,Y")), identical(x$age, 9:10))
        y <- read.csv(con, nrows=1L, header=FALSE)
        stopifnot(identical(y$V1, "Z"), identical(readLines(con), "末,12"))
        close(con)
        con <- textConnection(c("7 8","9 10"))
        pushBack(c("1 2","3 4","5 6"), con)
        stopifnot(identical(scan(con, quiet=TRUE, nlines=1L), c(1,2)),
                  identical(scan(con, quiet=TRUE, nlines=2L, skip=1L), c(5,6,7,8)),
                  identical(readLines(con), "9 10"))
        close(con)
    "##,
        )
        .expect("read.table and scan consume only requested records");
}

#[test]
fn table_header_observes_logical_records_and_incomplete_final_lines() {
    Session::try_new().expect("initialize session").eval_script(r##"
        con <- textConnection(c("# ignored", "a,b", '"X', 'Y",9', "next"))
        x <- .External(utils:::C_readtablehead, con, 2L, "#", TRUE, '"', ",", FALSE)
        stopifnot(identical(x, c("a,b", '"X\nY",9')), identical(readLines(con), "next"))
        close(con)
        p <- tempfile()
        cat("x y\n1 2", file=p)
        msg <- tryCatch(read.table(p, header=TRUE), warning=conditionMessage)
        stopifnot(identical(msg, paste0("incomplete final line found by readTableHeader on '", p, "'")))
        unlink(p)
    "##).expect("bounded header lookahead reports the connection name");
}

#[test]
fn read_table_handles_escaped_and_doubled_quotes_in_probe_lines() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r##"
        tf <- tempfile()
        x <- c("6 'TV2  Shortland Street'",
               "2 'I don\\\'t watch TV at 7'",
               "1 'I\\\'m not bothered, whatever that looks good'",
               "2 'I channel surf'")
        writeLines(x, tf)
        d1 <- read.table(tf)
        stopifnot(identical(d1$V1, c(6L, 2L, 1L, 2L)),
                  identical(d1$V2, c("TV2  Shortland Street",
                                     "I don't watch TV at 7",
                                     "I'm not bothered, whatever that looks good",
                                     "I channel surf")))
        x2 <- c("6 'TV2  Shortland Street'",
                "2 'I don''t watch TV at 7'",
                "1 'I''m not bothered, whatever that looks good'",
                "2 'I channel surf'")
        writeLines(x2, tf)
        d2 <- read.table(tf, sep = " ")
        stopifnot(identical(d2, d1))
        unlink(tf)
    "##,
        )
        .expect("PR#7789 read.table escaped and doubled quotes");
}

#[test]
fn plain_records_preserve_empty_fields_and_partial_reads() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
csv <- 'a,b,c\n1,2,3\n4,"x,y",6\n7,"x\ny",9\n10,,12\n13,14,\n15,16,17\n18,19,20'
d <- read.csv(text=csv)
stopifnot(identical(d$a,c(1L,4L,7L,10L,13L,15L,18L)),
          identical(d$b,c("2","x,y","x\ny","","14","16","19")), is.na(d$c[5]))
con <- textConnection(c("ab,cd,,ef","gh,ij,kl,mn"))
first <- scan(con,"",sep=",",nmax=2,quiet=TRUE)
rest <- scan(con,"",sep=",",quiet=TRUE)
close(con)
stopifnot(identical(first,c("ab","cd")),identical(rest,c("","ef","gh","ij","kl","mn")))
"#,
        )
        .unwrap();
}

#[test]
fn decimal_records_retry_on_late_exceptions_and_respect_options() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
plain <- "a,b\n1,2\n-2,+3\n4,5\n6,7\n8,9\n10,11"
for (txt in list(plain, paste0(plain,"\n12,NA"), paste0(plain,"\n13,2.5"),
                 paste0(plain,'\n14,"1,2"'),paste0(plain,"\n15,"),paste0(plain,"\n16,1234567890"),
                 paste0(plain,"\n"),paste0(plain,"\n17,000003"))) {
    expected <- read.csv(text=txt,skip=0L)
    stopifnot(identical(read.csv(text=txt), expected))
}
stopifnot(identical(read.csv(text=plain)$a,c(1L,-2L,4L,6L,8L,10L)),
          is.na(read.csv(text=plain, na.strings="5")$b[3]),
          identical(read.csv(text=plain, nrows=1L)$a,1L),
          identical(read.csv(text=plain, colClasses="character")$b[2],"+3"),
          identical(read.csv(text="1,2\n3,4",header=FALSE)$V1,c(1L,3L)))
"#,
        )
        .unwrap();
}

#[test]
fn integer_text_still_dispatches_custom_character_conversion() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
calls <- 0L
type.convert.character <- function(x,...) {
    calls <<- calls + 1L
    rep(42L, length(x))
}
v <- read.csv(text="i,j\n1,2\n3,4\n5,6")
stopifnot(calls == 2L, identical(v$i,rep(42L,3L)),identical(v$i,v$j))
"#,
        )
        .unwrap();
}
