//! Pinned R 4.7.0-devel, src/library/stats/R/nlminb.R and port.c.
//! Record each callback before evaluating sum((x - target)^2) or its
//! gradient 2*(x - target), including the last objective call by port.c.
use super::*;

struct Run {
    x: Vec<f64>,
    requests: Vec<(char, Vec<f64>)>,
    counters: [i32; 4],
    objective: f64,
}

fn quadratic(
    start: &[f64],
    target: &[f64],
    bounds: Bounds<'_>,
    analytic: bool,
    limits: [i32; 2],
) -> Run {
    let n = start.len();
    let mut x = start.to_vec();
    let mut d = vec![1.0; n];
    let mut iv = vec![0; 78 + 3 * n];
    let mut v = vec![0.0; 130 + n * (n + 27) / 2];
    let mut g = vec![0.0; n];
    ivset(2, &mut iv, &mut v).unwrap();
    iv[MXFCAL] = limits[0];
    iv[MXITER] = limits[1];
    let mut requests = Vec::new();
    let mut fx = f64::INFINITY;
    for _ in 0..1000 {
        step(
            bounds,
            &mut d,
            fx,
            analytic.then_some(&mut g),
            &mut iv,
            &mut v,
            &mut x,
        )
        .unwrap();
        if iv[0] == 2 && analytic {
            requests.push(('g', x.clone()));
            for ((gi, xi), ti) in g.iter_mut().zip(&x).zip(target) {
                *gi = 2.0 * (xi - ti);
            }
        } else {
            requests.push(('f', x.clone()));
            fx = x.iter().zip(target).map(|(a, b)| (a - b).powi(2)).sum();
        }
        if iv[0] > 2 {
            return Run {
                x,
                requests,
                counters: [iv[0], iv[NITER], iv[NFCALL], iv[NGCALL]],
                objective: v[F],
            };
        }
    }
    panic!("PORT did not terminate")
}
#[test]
fn clipped_start_and_one_sided_samples() {
    let fit = quadratic(
        &[0.0, 0.0],
        &[5.0, 5.0],
        Some((&[1.0; 2], &[3.0; 2])),
        false,
        [200, 150],
    );
    assert_eq!(fit.counters, [5, 2, 3, 4]);
    assert_eq!(fit.x, [3.0; 2]);
    assert_eq!(fit.objective, 8.0);
    let delta = f64::EPSILON.sqrt();
    let expected = [
        [1.0, 1.0],
        [1.0 + delta, 1.0],
        [1.0, 1.0 + delta],
        [1.7071067811865475; 2],
        [3.0; 2],
        [2.999997334399472, 3.0],
        [3.0, 2.999997334399472],
        [3.0; 2],
    ];
    assert_eq!(fit.requests.len(), expected.len());
    for ((kind, x), want) in fit.requests.into_iter().zip(expected) {
        assert_eq!(kind, 'f');
        assert_eq!(x, want);
    }
}
#[test]
fn changing_active_set_and_analytic_gradient() {
    let fit = quadratic(
        &[5.0, 7.0],
        &[1.0, 2.0],
        Some((&[2.0, -5.0], &[f64::INFINITY; 2])),
        true,
        [200, 150],
    );
    assert_eq!(fit.x, [2.0; 2]);
    assert_eq!(fit.objective, 1.0);
    assert_eq!(fit.counters, [5, 5, 6, 5]);
    assert_eq!(
        fit.requests.iter().map(|(k, _)| k).collect::<String>(),
        "fgffgfgfgfgf"
    );
    for (_, x) in &fit.requests {
        assert!(x[0] >= 2.0 && x[1] >= -5.0);
    }
    // The bundled arm64 BLAS contracts products. Other BLAS builds can
    // take different last-bit steps while converging to the same point.
    if crate::FUSED_BLAS && cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        assert_eq!(fit.requests[2].1, [4.375304952445576, 6.219131190556969]);
        assert_eq!(fit.requests[3].1, [2.501219809782303, 3.8765247622278785]);
        assert_eq!(fit.requests[5].1, [2.0, 0.1401505908276972]);
        assert_eq!(fit.requests[7].1, [2.0, 2.014026414523152]);
    }
}
#[test]
fn fixed_coordinates_and_limits() {
    for analytic in [false, true] {
        let fit = quadratic(
            &[8.0, -1.0],
            &[2.0; 2],
            Some((&[1.0, 2.0], &[1.0, 2.0])),
            analytic,
            [200, 150],
        );
        assert_eq!(fit.x, [1.0, 2.0]);
        assert_eq!(fit.counters, [5, 1, 1, i32::from(analytic)]);
    }
    let fit = quadratic(&[0.0], &[4.0], None, false, [200, 0]);
    assert_eq!(fit.counters, [10, 0, 1, 1]);
    assert_eq!(fit.objective, 16.0);
    let fit = quadratic(&[1.0], &[0.0], None, false, [200, 150]);
    assert_eq!(fit.counters, [9, 2, 200, 2]);
    assert_eq!(fit.objective, 0.0);
    let fit = quadratic(
        &[5.0, 7.0],
        &[1.0, 2.0],
        Some((&[2.0, -5.0], &[f64::INFINITY; 2])),
        true,
        [2, 150],
    );
    assert_eq!(fit.counters, [9, 1, 2, 2]);
}
#[test]
fn invalid_workspace_offsets_and_controls() {
    let mut iv = [0; 81];
    let mut v = [0.0; 144];
    ivset(2, &mut iv, &mut v).unwrap();
    assert_eq!(
        (iv[0], iv[MXFCAL], iv[MXITER], iv[LMAT], iv[PERM]),
        (12, 200, 150, 72, 60)
    );
    assert_eq!((v[AFCTOL], v[RFCTOL], v[DINIT]), (0.0, 1e-10, -1.0));
    for index in [LMAT, PERM, 48] {
        let mut malformed = iv;
        malformed[index] = i32::MAX;
        assert!(
            step(
                None,
                &mut [1.0],
                0.0,
                None,
                &mut malformed,
                &mut v,
                &mut [0.0]
            )
            .is_err()
        );
    }
    let mut short = iv;
    step(
        None,
        &mut [1.0],
        0.0,
        None,
        &mut short,
        &mut v[..71],
        &mut [0.0],
    )
    .unwrap();
    assert_eq!(short[0], 16);
    for scale in [0.0, -2.0, f64::NAN] {
        let mut work = iv;
        step(None, &mut [scale], 0.0, None, &mut work, &mut v, &mut [0.0]).unwrap();
        assert_eq!(work[0], 18);
    }
    v[RFCTOL] = 0.0;
    step(None, &mut [1.0], 0.0, None, &mut iv, &mut v, &mut [0.0]).unwrap();
    assert_eq!(iv[0], 32);
}

// Pinned Rosenbrock example, f = 100 * (y - x^2)^2 + (1 - x)^2.
// Starting at (0,1) gives an indefinite Hessian and exercises the
// regularized step as well as the iteration-limit code.
fn rosenbrock(mut x: [f64; 2], bounds: Bounds<'_>, limit: i32) -> Run {
    let mut g = [0.0; 2];
    let mut h = [0.0; 3];
    let mut d = [1.0; 2];
    let mut iv = [0; 84];
    let mut v = [0.0; 159];
    let mut requests = Vec::new();
    ivset(2, &mut iv, &mut v).unwrap();
    iv[MXITER] = limit;
    let mut fx = f64::INFINITY;
    for _ in 0..500 {
        let iter = Iteration {
            bounds,
            d: &mut d,
            fx,
            g: Some(&mut g),
            iv: &mut iv,
            v: &mut v,
            x: &mut x,
        };
        iter.advance_hessian(&mut h, |_, _, _| {}).unwrap();
        let [a, b] = x;
        let r = b - a * a;
        if iv[0] == 2 {
            requests.push(('g', x.to_vec()));
            g = [-400.0 * a * r - 2.0 * (1.0 - a), 200.0 * r];
            h = [1200.0 * (a * a) - 400.0 * b + 2.0, -400.0 * a, 200.0];
        } else {
            requests.push(('f', x.to_vec()));
            fx = 100.0 * (r * r) + (1.0 - a).powi(2);
        }
        if iv[0] > 2 {
            return Run {
                x: x.to_vec(),
                requests,
                counters: [iv[0], iv[NITER], iv[NFCALL], iv[NGCALL]],
                objective: v[F],
            };
        }
    }
    panic!("PORT did not terminate")
}
#[test]
fn analytic_hessian_rosenbrock() {
    let fit = rosenbrock([-1.2, 1.0], None, 150);
    assert_eq!(fit.x, [1.0, 1.0]);
    assert_eq!(fit.objective, 0.0);
    assert_eq!(fit.counters, [3, 25, 33, 26]);
    let fit = rosenbrock([-1.2, 1.0], Some((&[-2.0; 2], &[0.75, 2.0])), 150);
    assert_eq!(fit.x, [0.75, 0.5625]);
    assert_eq!(fit.objective, 0.0625);
    assert_eq!(fit.counters, [5, 18, 22, 18]);
    for (_, x) in fit.requests {
        assert!((-2.0..=0.75).contains(&x[0]) && (-2.0..=2.0).contains(&x[1]));
    }
}
#[test]
fn indefinite_hessian_and_iteration_limit() {
    let fit = rosenbrock([0.0, 1.0], None, 5);
    assert_eq!(fit.counters, [10, 5, 9, 6]);
    if crate::FUSED_BLAS && cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        assert_eq!(fit.x, [0.9878345057181072, 0.9756815784204373]);
        assert_eq!(fit.objective, 0.000149833441014527);
    }
    let fit = rosenbrock([0.0, 1.0], Some((&[-1.0; 2], &[1.0; 2])), 5);
    assert_eq!(fit.counters, [10, 5, 8, 6]);
    if crate::FUSED_BLAS && cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        assert_eq!(fit.x, [0.9900045754285238, 0.9797178379504374]);
        assert_eq!(fit.objective, 0.000_115_213_932_230_495_9);
    }
}

#[test]
fn infinite_scale_preserves_port_comparison_order() {
    let mut d = [f64::INFINITY; 2];
    let mut x = [0.0, 1.0];
    let mut iv = [0; 84];
    let mut v = [0.0; 159];
    let mut g = [-2.0; 2];
    let mut fx = f64::INFINITY;
    for _ in 0..5 {
        step(None, &mut d, fx, Some(&mut g), &mut iv, &mut v, &mut x).unwrap();
        if iv[0] == 1 {
            fx = (x[0] - 1.0).powi(2) + (x[1] - 2.0).powi(2);
        }
        if iv[0] > 2 {
            break;
        }
    }
    assert_eq!([iv[0], iv[NITER], iv[NFCALL], iv[NGCALL]], [5, 1, 2, 1]);
    assert_eq!(x, [0.0, 1.0]);
}
#[test]
fn malformed_continuations_fail_before_accessing_offsets() {
    let mut iv = [0; 84];
    let mut v = [0.0; 159];
    let mut d = [1.0; 2];
    let mut x = [0.0; 2];
    let bounds = Some((&[-1.0; 2][..], &[1.0; 2][..]));
    step(bounds, &mut d, 0.0, None, &mut iv, &mut v, &mut x).unwrap();
    for (slot, value) in [
        (PIVOT, 0),
        (NC, 3),
        (STAGE, i32::MIN),
        (SGIRC, i32::MIN),
        (NGCALL, i32::MIN),
    ] {
        let mut bad = iv;
        bad[slot] = value;
        assert!(step(bounds, &mut d, 0.0, None, &mut bad, &mut v, &mut x).is_err());
    }
}
