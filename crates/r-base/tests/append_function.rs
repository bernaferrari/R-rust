#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn append_matches_gnus_insertion_lattice() {
    let mut session = Session::try_new().expect("initialize session");
    let output = session
        .eval_script(
            r#"cat('a',paste(append(1:5,0:1,after=3),collapse=','),'\n')
cat('zero',paste(append(1:3,4,after=0),collapse=','),'\n')
cat('end',paste(append(1:3,4,after=3),collapse=','),'\n')
cat('beyond',paste(append(1:3,4,after=8),collapse=','),'\n')
cat('char',paste(append(c('a','b'),'x',after=1),collapse=','),'\n')
"#,
        )
        .expect("append insertion lattice");
    assert_eq!(
        output,
        concat!(
            "a 1,2,3,0,1,4,5 \n",
            "zero 4,1,2,3 \n",
            "end 1,2,3,4 \n",
            "beyond 1,2,3,4 \n",
            "char a,x,b \n",
        )
    );
}
