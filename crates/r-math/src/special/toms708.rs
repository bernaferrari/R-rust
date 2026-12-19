// Based on C translation of ACM TOMS 708
// Please do not change this, e.g. to use R's versions of the
// ancillary routines, without investigating the error analysis as we
// do need very high relative accuracy.  This version has about
// 14 digits accuracy.
//
// More specifically,  Brown & Levy (1994) "Certification of Algorithm 708" write
// "
//    The number of significant digits of accuracy [..] was calculated [..] as
//
//                       - log10 (2 RelativeError),
//    [....]
//    Accuracy ranged from 9.64 significant digits to 15.65 with a
//    median of 14.65 and a lower quartile of 13.81.
//    [...]
//    ... overall accuracy increases slightly as a/b moves away from 1.
//        Linear regression indicates that
//    (1) an average of 13.71 significant digits are obtained in cases in which a = b and
//    (2) the number increases 0.14 significant digits for each unit change in log10(a/b).
//   "
//
//      ALGORITHM 708, COLLECTED ALGORITHMS FROM ACM.
//      This work published in  Transactions On Mathematical Software,
//      vol. 18, no. 3, September 1992, pp. 360-373.
//
// Changes by R Core Team :
// add log_p  and work towards gaining precision in that case;
// work for very large (but finite) {a,b}
//
// Note: gammafn/lgammafn are available from crate::special::gamma if needed in future
// but the TOMS 708 implementation uses its own gamln/gamln1 internally.

mod dispatch;
mod elementary;
mod expansions;
mod gamma;
mod ratio;
mod series;

pub use self::dispatch::{Rf_bratio, bratio, bratio_with_warnings};

#[cfg(test)]
mod tests {
    use super::bratio;
    use super::elementary::r_log1_exp;
    use super::gamma::betaln;

    #[cfg(not(target_arch = "wasm32"))]
    use crate::sysmath::{exp, log};
    #[cfg(target_arch = "wasm32")]
    use crate::wasm_real::{exp, log};

    fn assert_close(actual: f64, expected: f64, tolerance: f64) {
        assert!(
            (actual - expected).abs() <= tolerance,
            "actual={actual:.17e}, expected={expected:.17e}"
        );
    }

    #[test]
    fn log_beta_series_rounds_the_leading_product_like_gnu() {
        // p-qbeta-strict-tst.R, x[86]. The series correction is smaller
        // than one ulp here. Isolate contraction from the host logarithm.
        let x = 2.0_f64.powi(-215);
        let (p, _, ierr) = bratio(25.0, 6.0, x, 1.0 - x, true);
        let log_x = log(x);
        let log_beta = betaln(25.0, 6.0);
        let leading = if cfg!(any(
            target_arch = "wasm32",
            all(target_arch = "aarch64", target_os = "macos")
        )) {
            25.0_f64.mul_add(log_x, -log_beta)
        } else {
            25.0 * log_x - log_beta
        };
        assert_eq!(ierr, 0);
        assert_eq!(p, leading - log(25.0));
    }

    #[test]
    fn log_beta_complement_uses_toms708_exponential() {
        // d-p-q-r-tst-2.R, x = -exp(1/512), a = 43779, b = 0.06728.
        let upper = -0.45753911821330717;
        assert_eq!(r_log1_exp(upper), log(1.0 - exp(upper)));
    }

    #[test]
    fn bratio_matches_gnu_r_for_beta_and_f_distribution_inputs() {
        let cases = [
            // pbeta(0.5, 2, 3)
            (2.0, 3.0, 0.5, 0.6875),
            // pf(1, 5, 10) = pbeta(1 / 3, 2.5, 5)
            (2.5, 5.0, 1.0 / 3.0, 0.534_880_573_462_199_6),
            // Central, larger-shape case exercises the continued fraction.
            (40.0, 50.0, 0.45, 0.545_204_789_136_130_9),
        ];

        for (a, b, x, expected) in cases {
            let y = 0.5 - x + 0.5;
            let (lower, upper, ierr) = bratio(a, b, x, y, false);
            assert_eq!(ierr, 0, "bratio({a}, {b}, {x})");
            assert_close(lower, expected, 2e-14);
            assert_close(lower + upper, 1.0, 2e-15);
        }
    }
}
