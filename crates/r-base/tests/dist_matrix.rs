#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn dist_and_as_matrix_handle_zero_and_labelled_sizes_like_gnu() {
    let mut session = Session::new();
    let output = session
        .eval_script(
            r#"x <- matrix(,0,0)
d <- dist(x)
cat('d len',length(d),'size',attr(d,'Size'),'class',paste(class(d),collapse=','),'method',attr(d,'method'),'diag',attr(d,'Diag'),'upper',attr(d,'Upper'),'labelsnull',is.null(attr(d,'Labels')),'\n')
m <- as.matrix(d)
cat('m dim',paste(dim(m),collapse=','),'len',length(m),'type',typeof(m),'sum',sum(m),'\n')
print(d)
print(m)
d1 <- dist(matrix(1:4,2,2))
cat('d1',format(d1,digits=8),'size',attr(d1,'Size'),'labelsnull',is.null(attr(d1,'Labels')),'\n')
print(as.matrix(d1))
"#,
        )
        .expect("dist matrix probe");
    assert_eq!(
        output,
        concat!(
            "d len 0 size 0 class dist method euclidean diag FALSE upper FALSE labelsnull TRUE \n",
            "m dim 0,0 len 0 type double sum 0 \n",
            "dist(0)\n",
            "<0 x 0 matrix>\n",
            "d1 1.4142136 size 2 labelsnull TRUE \n",
            "         1        2\n",
            "1 0.000000 1.414214\n",
            "2 1.414214 0.000000\n",
        )
    );
}
