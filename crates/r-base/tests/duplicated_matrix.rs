#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn duplicated_matrix_margin_zero_preserves_array_attributes_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"m. <- cbind(M=c(3,2,7,2),F=c(6,2,7,2))
rownames(m.) <- LETTERS[1:4]
dm <- duplicated(m., MARGIN=0)
cat('dm',paste(dm,collapse=','),'attrs',paste(names(attributes(dm)),collapse=','),'dim',paste(dim(dm),collapse=','),'dnr',paste(rownames(dm),collapse=','),'dnc',paste(colnames(dm),collapse=','),'\n')
cat('vec',paste(duplicated(as.vector(m.)),collapse=','),'anym',anyDuplicated(m.,MARGIN=0),'anyv',anyDuplicated(as.vector(m.),MARGIN=0),'\n')
"#,
        )
        .expect("duplicated matrix probe");
    assert_eq!(
        output,
        "dm FALSE,FALSE,FALSE,TRUE,FALSE,TRUE,TRUE,TRUE attrs dim,dimnames dim 4,2 dnr A,B,C,D dnc M,F \nvec FALSE,FALSE,FALSE,TRUE,FALSE,TRUE,TRUE,TRUE anym 4 anyv 4 \n"
    );
}
