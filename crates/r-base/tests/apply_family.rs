#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn folds_grouping_simplification_and_outer_follow_base_methods() {
    Session::try_new().expect("initialize session").eval_script(r#"
stopifnot(identical(Reduce("-",1:4,init=8,right=TRUE,accumulate=TRUE), c(6,-5,7,-4,8)),
          identical(Reduce("-",1:4,init=8), -2),
          identical(Reduce("+",1:4,accumulate=TRUE,simplify=FALSE),list(1L,3L,6L,10L)),
          identical(Reduce(c,1:3,init=0L,accumulate=TRUE),list(0L,0:1,0:2,0:3)),
          identical(Reduce("+",integer(0),9L),9L))
group <- factor(c("x","z","x"), levels=c("x","y","z"))
stopifnot(identical(tapply(1:3,group,function(x)sum(x),simplify=FALSE),
                    array(list(4L,NULL,2L),3L,dimnames=list(c("x","y","z")))),
          identical(tapply(1:3,group,sum,default=12L),
                    array(c(4L,12L,2L),3L,dimnames=list(c("x","y","z")))),
          identical(tapply(1:3,group), c(1L,3L,1L)),
          identical(tryCatch(tapply(1:4,1:2,sum),error=conditionMessage),
                    "arguments must have same length"))
stopifnot(identical(sapply(1:3,function(x)list(a=x,b=x+1)),
                    matrix(list(1L,2,2L,3,3L,4),2,3,dimnames=list(c("a","b"),NULL))),
          identical(sapply(1:3,function(x)list(x)),list(1L,2L,3L)))
wrong <- tryCatch(outer(1:2,1:3,function(x,y)1),error=conditionMessage)
absent <- tryCatch(outer(1:2,1:3,"nonexistent"),error=identity)
stopifnot(identical(wrong,"dims [product 6] do not match the length of object [1]"),
          inherits(absent,"objectNotFoundError"),
          identical(conditionMessage(absent),"object 'nonexistent' of mode 'function' was not found"),
          identical(outer(1:2,1:3,paste,sep="-"),matrix(c("1-1","2-1","1-2","2-2","1-3","2-3"),2,3)))
"#).unwrap();
}
