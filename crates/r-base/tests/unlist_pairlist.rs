#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn tagged_pairlists_flatten_like_lists_with_nested_names_and_complex_values() {
    Session::try_new().expect("initialize session").eval_script(r##"
## unlist(<pairlist w/ list>, recursive=FALSE), PR#17950
l.ex <- list(a = list(1:5, LETTERS[1:5]), b = "Z", c = NA)
stopifnot(identical(
    unlist(as.pairlist(l.ex), recursive = FALSE),
    unlist(            l.ex , recursive = FALSE)))
##
l2 <- list(a = "a", b = quote(b), c = pi+2i)# no list-entries
stopifnot(
    identical(
        unlist(as.pairlist(l2), recursive = FALSE) -> ul2,
        unlist(as.pairlist(l2))),
    identical(ul2, unlist(l2, recursive = FALSE)))
## lost content in R <= 4.0.3  ('FIXME' in source went lost in 2006)
stopifnot(identical(ul2, l2),
          identical(unlist(as.pairlist(l.ex), recursive=FALSE),list(a1=1:5,a2=LETTERS[1:5],b="Z",c=NA)),
          identical(unlist(as.pairlist(l.ex), use.names=FALSE),c(as.character(1:5),LETTERS[1:5],"Z",NA_character_)),
          identical(names(unlist(as.pairlist(l.ex))),c(paste0("a",1:10),"b","c")),
          identical(unlist(list(a=as.pairlist(list(1,2)))),c(a1=1,a2=2)),
          identical(unlist(list(a=list(1,b=2,3))), c(a1=1,a.b=2,a3=3)),
          identical(unlist(list(a=list(b=1,2))), c(a.b=1,a=2)),
          identical(unlist(list(raw=as.raw(255),z="a",t=TRUE,n=NA_real_)),c(raw="ff",z="a",t="TRUE",n=NA_character_)))
"##).unwrap();
}
