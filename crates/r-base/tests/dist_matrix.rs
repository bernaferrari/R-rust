#![forbid(unsafe_code)]

use r_base::session::Session;

#[test]
fn dist_and_as_matrix_handle_zero_and_labelled_sizes_like_gnu() {
    let mut session = Session::try_new().expect("initialize session");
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

#[test]
fn as_dist_dispatches_and_preserves_or_overrides_display_flags() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
m <- matrix(c(0L, 2L, 3L, 2L, 0L, 4L, 3L, 4L, 0L), 3L)
colnames(m) <- letters[1:3]
x <- as.dist(m, diag = TRUE)
stopifnot(identical(attr(x, "Diag"), TRUE), identical(attr(x, "Upper"), FALSE),
          identical(attr(x, "Labels"), letters[1:3]), identical(as.vector(x), 2:4),
          identical(attr(x, "Size"), 3L), identical(as.dist(x), x))
y <- as.dist(x, upper = TRUE)
stopifnot(identical(attr(y, "Diag"), TRUE), identical(attr(y, "Upper"), TRUE),
          identical(attr(as.dist(y, diag = FALSE), "Diag"), FALSE))
as.dist.demo <- function(m, diag, upper) "dispatched"
stopifnot(identical(as.dist(structure(1, class="demo")), "dispatched"))
"#,
        )
        .expect("as dist dispatches and preserves or overrides display flags");
}

#[test]
fn native_distance_metrics_and_attributes_match_gnu() {
    Session::try_new().expect("initialize session")
        .eval_script(
            r#"
x <- rbind(a=c(1,2,NA,NaN,4), b=c(4,6,Inf,10,4), c=c(1,3,0,-Inf,4), d=c(0,0,0,0,0))
expected <- list(
    euclidean = c(sqrt(25/.6), sqrt(1/.6), sqrt(21/.6), Inf, Inf, Inf),
    maximum = c(4,1,4,Inf,Inf,Inf),
    manhattan = c(7/.6,1/.6,7/.6,Inf,Inf,Inf),
    canberra = c(1.8333333333333335, .33333333333333337, 5, 2.9333333333333336, 5, 5),
    binary = c(0,0,1,0,1,1),
    minkowski = c(5.3328992702294924,1.1856311014966876,4.9551545349337607,Inf,Inf,Inf))
for (m in names(expected)) {
    warnings <- character()
    d <- withCallingHandlers(dist(x, method=m, p=3, diag=TRUE, upper=TRUE),
        warning=function(w) {
            warnings <<- c(warnings,conditionMessage(w))
            invisible(gc())
            invokeRestart("muffleWarning")
        })
    stopifnot(isTRUE(all.equal(as.numeric(d), expected[[m]], tolerance=1e-14)),
              identical(attr(d,"Labels"), rownames(x)), identical(attr(d,"Size"), 4L),
              identical(attr(d,"method"), m), isTRUE(attr(d,"Diag")), isTRUE(attr(d,"Upper")),
              identical(attr(d,"p"), if (m=="minkowski") 3 else NULL),
              inherits(d,"dist"), is.call(attr(d,"call")),
              identical(warnings, rep("treating non-finite values as NA", if (m=="binary") 4 else 0)))
}
stopifnot(as.numeric(dist(rbind(c(2^53,1,1),c(0,0,0)),"manhattan")) == 2^53,
          identical(as.numeric(dist(matrix(0,2,3), "binary")), 0),
          is.na(dist(matrix(0,2,3), "canberra")),
          all(is.na(dist(matrix(numeric(),3,0)))),
          length(dist(matrix(0,0,2)))==0L,
          is.na(dist(matrix(c(Inf, Inf),2))),
          as.numeric(dist(matrix(c(Inf,-Inf),2), "canberra"))==1)
d <- .Call(stats:::C_Cdist, c(3L,4L,7L), 1L, list(tag=1), 2)
stopifnot(identical(d, structure(c(1,4,3),tag=1)),
          identical(.Call(stats:::C_Cdist, matrix(1:4,2), 1L, NULL, 2), sqrt(2)))
for (bad in c(0, -1, NA, Inf)) {
    msg <- tryCatch(dist(x, "minkowski", p=bad), error=conditionMessage)
    stopifnot(identical(msg, "distance(): invalid p"))
}
msg <- tryCatch(.Call(stats:::C_Cdist, x, 0L, list(), 2), error=conditionMessage)
stopifnot(identical(msg, "distance(): invalid distance"))
warnings <- character()
d <- withCallingHandlers(dist(matrix(c("0","1","2","oops"),2)),
    warning=function(w) {
        warnings <<- c(warnings,conditionMessage(w))
        invisible(gc())
        invokeRestart("muffleWarning")
    })
stopifnot(identical(as.numeric(d), sqrt(2)),
          identical(warnings, "NAs introduced by coercion"))
d <- withCallingHandlers(.Call(stats:::C_Cdist, matrix(1:4,2),
                               c("1","oops"), NULL, c("2","oops")),
                         warning=function(w) stop(conditionMessage(w)))
stopifnot(identical(d, sqrt(2)),
          identical(.Call(stats:::C_Cdist, array(1:8,c(2,2,2)), 1L, NULL, 2), sqrt(2)),
          identical(.Call(stats:::C_Cdist, array(1:3,3), 1L, NULL, 2), c(1,2,1)),
          identical(tryCatch(dist(x,"minkowski",p=list(3)), error=conditionMessage),
                    "distance(): invalid p"))
"#,
        )
        .expect("native distance metrics and attributes match gnu");
}
