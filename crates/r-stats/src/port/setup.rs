//! Rf_divset, DV7DFL and the general optimization branch of DPARCK.
use super::*;

fn defaults(kind: i32, v: &mut [f64]) {
    let eps = f64::EPSILON;
    let root = eps.sqrt();
    let cube = eps.powf(1.0 / 3.0);
    v[18..41].copy_from_slice(&[
        0.1,
        -0.1,
        0.1,
        0.5,
        2.0,
        0.1,
        4.0,
        0.1,
        1e-4,
        0.75,
        0.5,
        0.75,
        1e-20,
        1e-10,
        root,
        100.0 * eps,
        1.0,
        1.0,
        1e-10,
        -1.0,
        1e-6,
        1.0,
        0.6,
    ]);
    if kind == 1 {
        v[DINIT] = 0.0;
        v[41..47].copy_from_slice(&[
            cube,
            root,
            root,
            1.5,
            (f64::MAX / 256.0).sqrt() * 16.0,
            1e-6,
        ]);
        v[48] = 1e-3;
        v[49] = 1e-4;
    } else {
        v[ETA0] = 1000.0 * eps;
        v[BIAS] = 0.8;
    }
}

/// Initialize the integer and floating-point work arrays used by PORT.
pub fn ivset(kind: i32, iv: &mut [i32], v: &mut [f64]) -> Result<(), &'static str> {
    if iv.is_empty() {
        return Err("empty PORT integer workspace");
    }
    if let Some(slot) = iv.get_mut(20) {
        *slot = 0
    }
    if let Some(slot) = iv.get_mut(50) {
        *slot = kind
    }
    let (miniv, minv) = match kind {
        1 => (82, 98),
        2 => (59, 71),
        3 => (103, 101),
        4 => (103, 85),
        _ => return Err("PORT algorithm must be 1, 2, 3, or 4"),
    };
    if iv.len() < miniv {
        iv[0] = 15;
        return Ok(());
    }
    if v.len() < minv {
        iv[0] = 16;
        return Ok(());
    }
    defaults((kind - 1) % 2 + 1, v);
    iv[0] = 12;
    if kind > 2 {
        return Err("port algorithms 3 or higher are not supported");
    }
    for (slot, value) in [
        (3, 0),
        (44, miniv as i32),
        (45, minv as i32),
        (42, minv as i32 + 1),
        (17, 200),
        (18, 150),
        (19, 0),
        (20, 1),
        (58, miniv as i32 + 1),
        (22, 0),
        (23, 0),
        (4, 0),
        (24, 1),
    ] {
        iv[slot - 1] = value
    }
    if kind == 2 {
        for (slot, value) in [(16, 0), (25, 1), (52, 0), (53, 0), (50, 25), (49, 47)] {
            iv[slot - 1] = value
        }
        v[AFCTOL] = 0.0;
    } else {
        for (slot, value) in [
            (14, 3),
            (15, 1),
            (16, 1),
            (71, 0),
            (75, 0),
            (25, 0),
            (76, 0),
            (50, 32),
            (60, 58),
            (49, 67),
            (80, 1),
            (57, 3),
            (78, 0),
        ] {
            iv[slot - 1] = value
        }
    }
    Ok(())
}

pub(super) fn check(iv: &mut [i32], v: &mut [f64], d: &[f64]) {
    defaults(2, &mut v[28..]);
    iv[53] = 0;
    iv[37] = d.len() as i32;
    let eps = f64::EPSILON;
    let tiny = f64::MIN_POSITIVE;
    let big = f64::MAX;
    // DPARCK's JLim(2) skips the regression-only range, VM/VX 24..32.
    let limits = [
        (1e-3, 0.9),
        (-0.99, -1e-3),
        (1e-3, 10.0),
        (0.01, 0.8),
        (1.2, 100.0),
        (0.01, 0.8),
        (1.2, 100.0),
        (0.0, 0.5),
        (0.0, 0.5),
        (1e-3, 1.0),
        (-1.0, 1.0),
        (eps, big),
        (0.0, big),
        (eps, 0.1),
        (0.0, 1.0),
        (0.0, 1.0),
        (tiny, big),
        (tiny, big),
        (0.0, 1.0),
        (-10.0, big),
        (0.0, big),
        (0.0, big),
        (0.0, 1.0),
        (eps, 1.0),
        (0.0, 1.0),
    ];
    for (i, (lo, hi)) in limits.into_iter().enumerate() {
        if !(lo..=hi).contains(&v[18 + i]) {
            iv[0] = (19 + i) as i32;
        }
    }
    if iv[49] != 25 {
        iv[0] = 51
    } else if iv[15] <= 0 && v[DINIT] <= 0.0 && d.iter().any(|&x| x.is_nan() || x <= 0.0) {
        iv[0] = 18;
    }
}
