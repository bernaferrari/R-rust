#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn scan_and_read_table_honor_field_start_quotes_like_gnu() {
    let mut session = Session::new();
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
    Session::new()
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
    Session::new()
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
