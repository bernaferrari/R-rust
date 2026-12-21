#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn binding_recycles_original_encoded_strings_and_coerces_other_cells() {
    Session::try_new().expect("initialize session")
        .eval_script(
            r#"
q <- "\u00e9"
Encoding(q) <- "bytes"
u <- "\u00e9"
x <- c(q,u,NA_character_)
stopifnot(identical(Encoding(cbind(q,q)),c("bytes","bytes")),
          identical(Encoding(rbind(q,q)),c("bytes","bytes")))
cols <- cbind(x,q,1L)
rows <- rbind(x,q,1L)
stopifnot(identical(Encoding(cols),c("bytes","UTF-8","unknown",rep("bytes",3),rep("unknown",3))),
          identical(Encoding(rows),c("bytes","bytes","unknown","UTF-8","bytes","unknown","unknown","bytes","unknown")),
          is.na(cols[3,1]),is.na(rows[1,3]),cols[1,3]=="1")
stopifnot(identical(Encoding(do.call(cbind,list(x,x))),rep(Encoding(x),2)),
          identical(Encoding(rbind(matrix(x,ncol=3),x)),rep(Encoding(x),each=2)))
rawq <- rawToChar(as.raw(c(255,129)))
Encoding(rawq) <- "bytes"
for (a in list(cbind(rawq,rawq),rbind(rawq,rawq))) {
    stopifnot(identical(Encoding(a),c("bytes","bytes")),
              identical(charToRaw(a[1]),as.raw(c(255,129))))
}
"#,
        )
        .unwrap();
}
