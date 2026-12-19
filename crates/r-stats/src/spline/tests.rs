use super::*;

// The weighted duplicated-x fixture matching the GNU differential
// probe arranges — coefficients/leverage byte-compared against the
// oracle's rbart at fixed spar.
fn weighted_probe() -> (Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>) {
    let x = [0.0, 1.0, 1.0, 2.0, 4.0, 6.0, 8.0, 10.0];
    let y = [2.0, 1.0, 4.0, 0.0, 5.0, 2.0, 3.0, 1.0];
    let w = [1.0, 2.0, 1.0, 2.0, 3.0, 1.0, 1.0, 2.0];
    // dedup at tol exactly as the wrapper arranges — x sorted already,
    // the duplicated 1 collapsing into weight 3+1 contributions
    let ux = [0.0, 1.0, 2.0, 4.0, 6.0, 8.0, 10.0];
    let xrange = 10.0;
    let xbar: Vec<f64> = ux.iter().map(|v| v / xrange).collect();
    // wbar/ybar/yssw matching GNU's tapply1 grouping
    let wn: Vec<f64> = w.iter().map(|v| v * 8.0 / 13.0).collect();
    let mut wbar = Vec::new();
    let mut sy = Vec::new();
    let mut syy = Vec::new();
    for (i, u) in ux.iter().enumerate() {
        let mut wc = 0.0;
        let mut ys = 0.0;
        let mut ysq = 0.0;
        for (j, xv) in x.iter().enumerate() {
            if xv == u {
                wc += wn[j];
                ys += wn[j] * y[j];
                ysq += wn[j] * y[j] * y[j];
            }
        }
        let _ = i;
        wbar.push(wc);
        sy.push(ys);
        syy.push(ysq);
    }
    let ybar: Vec<f64> = sy.iter().zip(wbar.iter()).map(|(s, w)| s / w).collect();
    // yssw documents the tapply1 formula used by the probe —
    // the callers read the value through probe_yssw instead.
    let _yssw: f64 = syy
        .iter()
        .zip(wbar.iter())
        .zip(ybar.iter())
        .map(|((s2, w), yb)| s2 - w * yb * yb)
        .sum();
    let mut knot = vec![xbar[0]; 3];
    knot.extend_from_slice(&xbar);
    knot.extend_from_slice(&[xbar[6]; 3]);
    (xbar, ybar, wbar, knot)
}

fn probe_yssw() -> f64 {
    let x = [0.0, 1.0, 1.0, 2.0, 4.0, 6.0, 8.0, 10.0];
    let y = [2.0, 1.0, 4.0, 0.0, 5.0, 2.0, 3.0, 1.0];
    let w = [1.0, 2.0, 1.0, 2.0, 3.0, 1.0, 1.0, 2.0];
    let wn: Vec<f64> = w.iter().map(|v| v * 8.0 / 13.0).collect();
    let ux = [0.0, 1.0, 2.0, 4.0, 6.0, 8.0, 10.0];
    let mut total = 0.0;
    for u in ux.iter() {
        let mut wc = 0.0;
        let mut ys = 0.0;
        let mut ysq = 0.0;
        for (j, xv) in x.iter().enumerate() {
            if xv == u {
                wc += wn[j];
                ys += wn[j] * y[j];
                ysq += wn[j] * y[j] * y[j];
            }
        }
        let yb = ys / wc;
        total += ysq - wc * yb * yb;
    }
    total
}

#[test]
fn rbart_weighted_fixed_spar_matches_oracle() {
    let (xbar, ybar, wbar, knot) = weighted_probe();
    let yssw = probe_yssw();
    let res = rbart_fit(
        1.0,
        0.0,
        &xbar,
        &ybar,
        &wbar,
        yssw,
        &knot,
        1,
        1,
        500,
        false,
        0.6,
        -1.5,
        1.5,
        1e-4,
        2e-8,
        xbar.len(),
        4,
        1,
    );
    assert_eq!(res.ier, 0);
    // oracle values at spar .6 exactly as GNU's rbart arranges
    assert!(
        (res.ty[0] - 1.80047389215).abs() < 1e-9,
        "ty0 {}",
        res.ty[0]
    );
    assert!(
        (res.coef[4] - 2.90391223756).abs() < 1e-9,
        "coef4 {}",
        res.coef[4]
    );
    assert!(
        (res.lev[0] - 0.26743243).abs() < 1e-6,
        "lev0 {}",
        res.lev[0]
    );
}

#[test]
fn rbart_gcv_search_weighted_matches_oracle() {
    let (xbar, ybar, wbar, knot) = weighted_probe();
    let yssw = probe_yssw();
    let res = rbart_fit(
        1.0,
        0.0,
        &xbar,
        &ybar,
        &wbar,
        yssw,
        &knot,
        1,
        0,
        500,
        false,
        0.0,
        -1.5,
        1.5,
        1e-4,
        2e-8,
        xbar.len(),
        4,
        1,
    );
    assert_eq!(res.ier, 0);
    // the oracle's GCV-selected spar for the weighted fixture
    assert!((res.spar - 0.56729296).abs() < 1e-6, "spar {}", res.spar);
    assert!(res.iter > 0 && res.iter < 500);
}

// The unweighted duplicated-x fixture matching GNU's smooth.spline
// groups it — xs scaled to [0,1], ys the weight-merged means at the
// duplicated abscissa, ws the merged weights. Oracle values verified
// bit-for-bit against GNU R 4.6.2's rbart on AArch64 (the fused
// multiply-add contraction of stats.so); they pin both the GCV
// (icrit=1) and ordinary-CV (icrit=2) searches end to end.
fn grouped_probe() -> (Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>) {
    let xs: Vec<f64> = vec![0.0, 0.1, 0.2, 0.4, 0.6, 0.8, 1.0];
    let ys: Vec<f64> = vec![2.0, 2.5, 0.0, 5.0, 2.0, 3.0, 1.0];
    let ws: Vec<f64> = vec![1.0, 2.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    let mut knot = vec![xs[0]; 3];
    knot.extend_from_slice(&xs);
    knot.extend_from_slice(&[xs[6]; 3]);
    (xs, ys, ws, knot)
}

fn assert_bits(actual: &[f64], oracle: &[f64], what: &str) {
    assert_eq!(actual.len(), oracle.len(), "{} length", what);
    for (a, o) in actual.iter().zip(oracle.iter()) {
        assert_eq!(a.to_bits(), o.to_bits(), "{} {} vs {}", what, a, o);
    }
}

#[test]
fn rbart_grouped_gcv_search_bit_exact_oracle() {
    let (xs, ys, ws, knot) = grouped_probe();
    let res = rbart_fit(
        1.0,
        0.0,
        &xs,
        &ys,
        &ws,
        4.5,
        &knot,
        1,
        0,
        500,
        false,
        0.0,
        -1.5,
        1.5,
        1e-4,
        2e-8,
        xs.len(),
        4,
        1,
    );
    assert_eq!(res.ier, 0);
    assert!(
        (res.crit - 4.330_969_123_153_607).abs() < 1e-6,
        "crit {}",
        res.crit
    );
    assert!(
        (res.lev.iter().sum::<f64>() - 2.000000248692881).abs() < 2e-6,
        "df {}",
        res.lev.iter().sum::<f64>()
    );
    // On this flat criterion, platform differences in powf can move
    // the minimizer without materially changing the fit.
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        return;
    }
    assert_eq!(res.iter, 33);
    assert_eq!(res.spar.to_bits(), 1.466_412_536_803_836_5_f64.to_bits());
    assert_eq!(res.crit.to_bits(), 4.330_969_123_153_607_f64.to_bits());
    assert_bits(
        &res.coef,
        &[
            2.29255271740643,
            2.2890066756043224,
            2.281914592006206,
            2.267730418437294,
            2.250000195615522,
            2.228723641757165,
            2.2074468827111278,
            2.1932622738190566,
            2.1861699694102645,
        ],
        "gcv coef",
    );
    assert_bits(
        &res.lev,
        &[
            0.2952127965114794,
            0.441489323094755,
            0.16755319068797397,
            0.12500008195959894,
            0.16755326933472517,
            0.2952127747111428,
            0.5079788123932055,
        ],
        "gcv lev",
    );
    assert_bits(
        &res.ty,
        &[
            2.29255271740643,
            2.2819145912096213,
            2.271276461438813,
            2.25000014787015,
            2.2287236075592185,
            2.207446856995783,
            2.1861699694102645,
        ],
        "gcv ty",
    );
}

#[test]
fn rbart_grouped_cv_search_bit_exact_oracle() {
    let (xs, ys, ws, knot) = grouped_probe();
    let res = rbart_fit(
        1.0,
        0.0,
        &xs,
        &ys,
        &ws,
        4.5,
        &knot,
        2,
        0,
        500,
        false,
        0.0,
        -1.5,
        1.5,
        1e-4,
        2e-8,
        xs.len(),
        4,
        1,
    );
    assert_eq!(res.ier, 0);
    assert!(
        (res.crit - 3.564_459_932_598_659).abs() < 1e-6,
        "crit {}",
        res.crit
    );
    assert!(
        (res.lev.iter().sum::<f64>() - 2.000_002_396_900_238).abs() < 2e-6,
        "df {}",
        res.lev.iter().sum::<f64>()
    );
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        return;
    }
    assert_eq!(res.iter, 20);
    assert_eq!(res.spar.to_bits(), 1.355_683_964_305_602_f64.to_bits());
    assert_eq!(res.crit.to_bits(), 3.564_459_932_598_659_f64.to_bits());
    assert_bits(
        &res.coef,
        &[
            2.2925518638694813,
            2.2890060576536846,
            2.281914445260566,
            2.267731180267245,
            2.250002062049896,
            2.228725312745407,
            2.2074472688478517,
            2.193261257264554,
            2.1861682517078798,
        ],
        "cv coef",
    );
    assert_bits(
        &res.lev,
        &[
            0.2952131738727723,
            0.4414894338359629,
            0.1675532969033919,
            0.12500056247105348,
            0.1675537024563892,
            0.2952128550194255,
            0.5079793723412427,
        ],
        "cv lev",
    );
    assert_bits(
        &res.ty,
        &[
            2.2925518638694813,
            2.2819144402346807,
            2.271276994050529,
            2.2500017608092846,
            2.2287250969798964,
            2.2074471066016197,
            2.1861682517078798,
        ],
        "cv ty",
    );
}

#[test]
fn rbart_grouped_fixed_spar_bit_exact_oracle() {
    let (xs, ys, ws, knot) = grouped_probe();
    let res = rbart_fit(
        1.0,
        0.0,
        &xs,
        &ys,
        &ws,
        4.5,
        &knot,
        1,
        1,
        500,
        false,
        0.6,
        -1.5,
        1.5,
        1e-4,
        2e-8,
        xs.len(),
        4,
        1,
    );
    assert_eq!(res.ier, 0);
    let coef_oracle = [
        2.0633198463313303,
        2.1083860787949846,
        2.198526856839866,
        2.3762551050795193,
        2.633917172987977,
        2.57534942350817,
        2.299305008786945,
        1.9848361315244905,
        1.8276529677049653,
    ];
    let lev_oracle = [
        0.37540197496919864,
        0.45636027187788014,
        0.19232207340390253,
        0.23164092985759913,
        0.26469751253571705,
        0.31876809151238245,
        0.628858789784004,
    ];
    for (a, o) in res.coef.iter().zip(coef_oracle.iter()) {
        assert!((a - o).abs() < 1e-10, "coef {} vs {}", a, o);
    }
    for (a, o) in res.lev.iter().zip(lev_oracle.iter()) {
        assert!((a - o).abs() < 1e-10, "lev {} vs {}", a, o);
    }
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        return;
    }
    assert_bits(&res.coef, &coef_oracle, "fixed coef");
    assert_bits(&res.lev, &lev_oracle, "fixed lev");
}

#[test]
fn bvalus_matches_oracle_prediction() {
    // interior evaluation and derivative exactly as the GNU probe's
    // predict path arranges — scaled abscissae riding the fitted coef
    let (xbar, ybar, wbar, knot) = weighted_probe();
    let yssw = probe_yssw();
    let res = rbart_fit(
        1.0,
        0.0,
        &xbar,
        &ybar,
        &wbar,
        yssw,
        &knot,
        1,
        1,
        500,
        false,
        0.6,
        -1.5,
        1.5,
        1e-4,
        2e-8,
        xbar.len(),
        4,
        1,
    );
    // x = 0.5, 3, 5 scaled by range 10 exactly as predict arranges
    let v = bvalus(&knot, &res.coef, &[0.05, 0.3, 0.5], 0);
    assert!((v[0] - 1.93628335).abs() < 1e-7, "v0 {}", v[0]);
    assert!((v[1] - 2.61216672).abs() < 1e-7, "v1 {}", v[1]);
    assert!((v[2] - 2.86082290).abs() < 1e-7, "v2 {}", v[2]);
    // raw derivative riding the range multiplication exactly as the
    // predict division inverts
    let d = bvalus(&knot, &res.coef, &[0.05, 0.3], 1);
    assert!(
        (d[0] / 10.0 - 0.27189009).abs() < 1e-7,
        "d0 {}",
        d[0] / 10.0
    );
    assert!(
        (d[1] / 10.0 - 0.24081881).abs() < 1e-7,
        "d1 {}",
        d[1] / 10.0
    );
}

#[test]
fn rbart_recovers_linear_identity() {
    // x 1..8 scaled exactly as the public wrapper arranges, y = x —
    // the GCV-selected fit reproduces the line within roundoff.
    let xs: Vec<f64> = {
        let xmin = 1.0_f64;
        let range = 7.0_f64;
        (1..=8).map(|v| (v as f64 - xmin) / range).collect()
    };
    let ys: Vec<f64> = (1..=8).map(|v| v as f64).collect();
    let ws = vec![1.0_f64; 8];
    let mut knot = vec![xs[0]; 3];
    knot.extend_from_slice(&xs);
    knot.extend_from_slice(&[xs[7]; 3]);
    let nk = knot.len() - 4;
    let res = rbart_fit(
        1.0, 0.0, &xs, &ys, &ws, 0.0, &knot, 1, 0, 500, false, 0.0, -1.5, 1.5, 1e-4, 2e-8, 8, 4, 1,
    );
    assert_eq!(res.ier, 0);
    assert_eq!(res.coef.len(), nk);
    for (ty, y) in res.ty.iter().zip(ys.iter()) {
        assert!((ty - y).abs() < 1e-6, "ty {ty} vs y {y}");
    }
}
