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
