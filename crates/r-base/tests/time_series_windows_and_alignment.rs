#![forbid(unsafe_code)]
use r_base::session::Session;
#[test]
fn time_series_windows_and_alignment() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"local({
x <- ts((1:10)/10,start=2.5,end=107.5,frequency=.2)
stopifnot(length(x)==22L,identical(tsp(x),c(2.5,107.5,.2)))
for (extend in c(FALSE,TRUE))
    stopifnot(identical(window(x,20,30,extend=extend),
                        structure(c(.5,.6),tsp=c(22.5,27.5,.2),class="ts")))
stopifnot(identical(as.vector(window(x,-2.5,12.5,extend=TRUE)), c(NA,.1,.2,.3)))
a <- ts(1:12,start=c(2000,3),frequency=4)
b <- window(a,c(2001,1),c(2002,4),frequency=2)
stopifnot(identical(tsp(b),c(2001,2002.5,2)), identical(as.vector(b),c(3L,5L,7L,9L)))
m <- window(ts(matrix(1:12,6)),0,3,extend=TRUE)
stopifnot(identical(dim(m),c(4L,2L)),identical(as.vector(m),c(NA,1:3,NA,7:9)))
stopifnot(identical(tryCatch(cbind(ts(1:2,start=.5),ts(1:2)),error=conditionMessage),
                    "not all series have the same phase"))
a <- ts(1:2)
b <- ts(1:2,start=2)
z <- cbind(a,b)
stopifnot(identical(z,ts.union(a,b)),identical(as.vector(z),c(1:2,NA,NA,1:2)),
          identical(as.vector(ts.intersect(a,b)),c(2L,1L)))
tt <- (0:3652)/365.25
t <- structure(tt,tsp=c(1981,1990.998631,365.25),class="ts")
stopifnot(isTRUE(all.equal(t, time(t)-1981,tolerance=1e-8)))
set.seed(7)
dd <- diff(ts(rnorm(60),frequency=12), differences=2)
stopifnot(isTRUE(all.equal(6*tsp(dd),c(7,35.5,72))),
          isTRUE(all.equal(dd[1:2],c(3.986498,-.22047961))))
})"#,
        )
        .unwrap();
}
