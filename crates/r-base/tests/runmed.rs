#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn running_medians_keep_missing_value_policy_and_window_contracts() {
    Session::try_new().expect("initialize session").eval_script(r#"
x <- c(NA, NA, 1:3/4)
z <- c(6,4,3,2,1,6,9,8,5,3)
for (alg in c("T","S")) {
  stopifnot(identical(runmed(x, 3, algorithm=alg), structure(c(1,1,1:3)/4,k=3L)),
            identical(runmed(z, 3, algorithm=alg, endrule="keep"),structure(c(6,4,3,2,2,6,8,8,5,3),k=3L)),
            identical(runmed(z, 3, algorithm=alg, endrule="constant"),structure(c(4,4,3,2,2,6,8,8,5,5),k=3L)),
            identical(runmed(integer(), 3, algorithm=alg),structure(numeric(),k=3L)),
            identical(runmed(1:5,1,algorithm=alg),structure(as.numeric(1:5),k=1L)),
            identical(tryCatch(runmed(x,3,algorithm=alg,na.action="fail"),error=conditionMessage),
                      'runmed(x, .., na.action="na.fail"): have NAs starting at x[1]'))
}
set.seed(119L)
for(k in c(1L,3L,7L,15L,31L)) {
  a <- sample(c(-4:4), 60L, replace=TRUE)
  b <- as.double(a)
  for(i in (1L+k%/%2L):(length(a)-k%/%2L)) b[i] <- median(a[(i-k%/%2L):(i+k%/%2L)])
  attr(b,"k") <- k
  stopifnot(identical(runmed(a,k,algorithm="S",endrule="keep"), b),
            identical(runmed(a,k,algorithm="T",endrule="keep"), b))
}

x14 <- c(NA,NA,NA,NA, 1:10/4)
rT <- runmed(x14,7,algorithm="T")
rS <- runmed(x14,7,algorithm="S")
stopifnot(identical(rT,rS),
          identical(c(rT),c(NaN,NaN,.5,.5,.5,.75,x14[-(1:6)])),
          identical(runmed(x14,7,na.action="na.omit")[-(1:4)], c(runmed(na.omit(x14),7))))
f <- function(x=12) eval(formals()$x,NULL,baseenv())
stopifnot(identical(f(),12))
"#).unwrap();
}
