#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn general_eigenvalues_balance_large_row_and_column_scales() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
v <- function(x) eigen(x,symmetric=FALSE,only.values=TRUE)$values
stopifnot(identical(v(matrix(c(0,1e-100,1e100,0),2)),c(1,-1)),
          identical(v(matrix(c(0,1e200,-1e-200,0),2)),c(1i,-1i)),
          identical(v(diag(c(-2,3,2,0))),c(3,-2,2,0)))
for (scale in c(1e-300,1,1e300)) {
    z <- v(matrix(c(1,2,3,4),2)*scale)/scale
    stopifnot(max(abs(z - (5+c(1,-1)*sqrt(33))/2)) < 1e-13)
}
"#,
        )
        .unwrap();
}

#[test]
fn nonsymmetric_values_and_eigenvectors_agree() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
for(a in list(matrix(c(0,1,-1,0),2),matrix(c(1,2,3,4),2),
              matrix(c(1,2,-3,4,8,-4,1,3,0),3),matrix(c(1,2,-3,4),2))) {
    z <- eigen(a,symmetric=FALSE)
    v <- eigen(a,symmetric=FALSE,only.values=TRUE)
    stopifnot(is.null(v$vectors), max(abs(z$values-v$values)) < 1e-12,
              max(abs(a %*% z$vectors - z$vectors %*% diag(v$values))) < 1e-12)
}
"#,
        )
        .unwrap();
}

#[test]
fn classical_scaling_recovers_the_additive_constant_and_point_energy() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
o <- cmdscale(eurodist,k=1L,add=TRUE,eig=TRUE,x.ret=TRUE)
stopifnot(abs(o$ac-2132.6784951979384) < 1e-10,
          abs(sum(o$points^2)-o$eig[1]) < 1e-6)
plain <- cmdscale(eurodist,k=1L,add=FALSE,eig=TRUE)
stopifnot(plain$ac==0,abs(sum(plain$points^2)-plain$eig[1]) < 1e-6)
d <- as.dist(as.matrix(eurodist)[1:10,1:10])
fit <- cmdscale(d,k=1L,add=TRUE,eig=TRUE)
stopifnot(abs(fit$ac-1690.1711850423346) < 1e-10,
          abs(sum(fit$points^2)-fit$eig[1]) < 1e-6)
"#,
        )
        .unwrap();
    // The last two roots straddle zero on the pinned Darwin arm64
    // oracle. Linux's reference BLAS gives a different numerical rank.
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Session::try_new()
            .expect("initialize session")
            .eval_script(
                r#"
for (scale in c(0.5,1,2)) {
    x <- cmdscale(eurodist*scale,k=20L,add=TRUE,eig=TRUE)
    stopifnot(x$ac/scale==2132.6784951979384,sum(x$eig>0)==20L,ncol(x$points)==20L)
}
"#,
            )
            .unwrap();
    }
}

// Pinned Linux x86-64 GNU R reports these dimensions in reg-tests-1a
// (with the additive constant) and reg-tests-1b (without it).
#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
#[test]
fn classical_scaling_preserves_the_linux_oracle_ranks() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
a <- cmdscale(eurodist,k=1L,add=TRUE,eig=TRUE)
b <- cmdscale(eurodist,k=1L,add=FALSE,eig=TRUE)
stopifnot(sum(a$eig > 0) == 19L, sum(b$eig > 0) == 11L)
"#,
        )
        .unwrap();
}
