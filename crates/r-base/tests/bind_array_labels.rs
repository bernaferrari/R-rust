#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn bind_preserves_one_dimensional_labels_and_missing_names() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
z <- table(addNA(factor(c(1,1,3),levels=1:3)))
labels <- c("1","2","3",NA_character_)
stopifnot(identical(dimnames(rbind(z,z)),list(c("z","z"),labels)),
          identical(dimnames(cbind(z,z)),list(labels,c("z","z"))),
          identical(dimnames(rbind(table(z),table(z))), list(NULL,names(table(z)))))
u <- array(1:3,3,dimnames=list(c("a","b","c")))
stopifnot(identical(dimnames(rbind(1:3,u)),list(c("","u"),names(u))),
          identical(dimnames(cbind(1:3,u)),list(names(u),c("","u"))))
m <- matrix(1:4,2,dimnames=list(c("",""),c("",NA)))
stopifnot(identical(dimnames(rbind(m,m)),list(rep("",4),c("",NA))),
          identical(dimnames(cbind(m,m)),list(c("",""),rep(c("",NA),2))))
"#,
        )
        .unwrap();
}
