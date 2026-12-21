#![forbid(unsafe_code)]
use r_base::session::Session;

#[test]
fn fft_admits_the_simultaneous_peak_and_releases_it_on_failure() {
    let mut session = Session::try_new().expect("initialize session");
    session
        .eval_script("x <- rep(1,65537L); m <- matrix(x,65537L,1L); invisible(gc())")
        .unwrap();
    // Each individual input copy or output fits. Prime-radix scratch
    // plus interleaved input does not.
    session.heap.limits.memory_cap_bytes = Some(session.heap.payload_bytes() + 3 * 1024 * 1024);
    for call in ["fft(x)", "mvfft(m)", ".Call(stats:::C_fft, x, FALSE)"] {
        let err = session.eval_script(call).unwrap_err();
        assert!(err.to_string().contains("memory limit exceeded"), "{err}");
        assert!(!session.heap.limits.memory_cap_tripped);
        session
            .eval_script("stopifnot(identical(fft(1:2),c(3+0i,-1+0i)))")
            .unwrap();
    }
}

#[test]
fn fft_shapes_and_reused_column_scratch_preserve_results() {
    Session::try_new()
        .expect("initialize session")
        .eval_script(
            r#"
x <- array(1:210,c(2,3,5,7))
stopifnot(identical(dim(fft(x)),dim(x)),max(Mod(fft(fft(x),TRUE)/length(x)-x))<1e-9)
m <- matrix(1:60,12,5)
stopifnot(max(Mod(mvfft(mvfft(m),TRUE)/12-m))<1e-9,
          identical(fft(numeric()),complex()),
          identical(dim(mvfft(matrix(numeric(),0,4))),c(0L,4L)))
"#,
        )
        .unwrap();
}
