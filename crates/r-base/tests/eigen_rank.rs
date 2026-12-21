#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn classical_scaling_principal_submatrices_keep_the_reference_rank() {
    // Pinned GNU R on Darwin arm64 uses the fused arithmetic policy.
    // The x86-64 glibc build uses a separate, noncontracting BLAS.
    let fused = !cfg!(all(
        target_os = "linux",
        target_arch = "x86_64",
        target_env = "gnu"
    ));
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script(if fused {
            "fused <- TRUE"
        } else {
            "fused <- FALSE"
        })
        .unwrap();
    session
        .eval_script(
            r#"
counts <- integer()
for (n in c(4:14,21)) {
    x <- as.dist(as.matrix(eurodist)[1:n,1:n])
    for (add in c(FALSE,TRUE)) {
        fit <- cmdscale(x,k=1L,add=add,eig=TRUE)
        counts <- c(counts,sum(fit$eig>0))
        if (fused && n==4 && !add) {
            # DLARF1F computes the reflected tail before adding the head.
            stopifnot(identical(sprintf("%.17g",as.vector(fit$points)),
                      c("2317.4433787102521","-897.19063500053858",
                        "-605.86003810439092","-814.39270560532248")))
        }
        stopifnot(length(fit$eig)==n,all(diff(fit$eig)<=0),
                  abs(sum(fit$points^2)/fit$eig[1]-1)<1e-12)
    }
}
if (fused) {
    stopifnot(all(counts==c(3,3,3,3,3,5,4,7,5,7,6,8,6,9,6,10,8,12,7,13,8,14,11,20)))
    # This cluster needs a second shift before inverse iteration.
    d <- as.dist(matrix(c(0,7,2,1,7,0,2,3,2,2,0,8,1,3,8,0),4))
    fit <- cmdscale(d,k=1L,add=TRUE,eig=TRUE)
    stopifnot(identical(sprintf("%.17g",fit$eig),
              c("193.20346674450872","160.93836728660264",
                "1.2587870111455259e-13","1.8649764216337561e-14")))
} else {
    stopifnot(all(counts[23:24]==c(11,19)))
}
"#,
        )
        .unwrap();
}

#[test]
fn separated_and_repeated_roots_reconstruct_the_original_matrix() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
for (a in list(matrix(c(2,1,0,1,-1,2,0,2,4),3),
               matrix(c(0,1,0,0,1,0,1e-8,0,0,1e-8,0,1,0,0,1,0),4))) {
    for (scale in c(1e-200,1,1e200)) {
        eig <- eigen(a*scale,symmetric=TRUE)
        v <- eig$vectors
        rebuilt <- v %*% diag(eig$values/scale) %*% t(v)
        stopifnot(max(abs(rebuilt-a))<1e-12,
                  max(abs(crossprod(v)-diag(nrow(a))))<1e-12)
    }
}
"#,
        )
        .unwrap();
}
