//! Knot interval search (`findInterval`, `findInterval2`).

pub fn findInterval(
    xt: &[f64],
    x: f64,
    rightmost_closed: bool,
    all_inside: bool,
    ilo: std::os::raw::c_int,
) -> (std::os::raw::c_int, std::os::raw::c_int) {
    findInterval2(xt, x, rightmost_closed, all_inside, false, ilo)
}

/// Extended version of findInterval with `left_open` option.
///
/// When `left_open` is true, uses intervals (s, t] instead of [s, t).
///
/// Returns `(i, mflag)` with the same contract as [`findInterval`].
pub fn findInterval2(
    xt: &[f64],
    x: f64,
    rightmost_closed: bool,
    all_inside: bool,
    left_open: bool,
    ilo: std::os::raw::c_int,
) -> (std::os::raw::c_int, std::os::raw::c_int) {
    let n = xt.len() as i32;
    if n == 0 {
        return (0, 0);
    }

    // Helper macros (as closures for idiomatic Rust)
    // C uses 1-based indexing; we use 0-based
    let x_grtr = |xt_v: f64| -> bool {
        if left_open {
            x > xt_v
        } else {
            x >= xt_v || x > xt_v
        }
    };
    let x_smlr = |xt_v: f64| -> bool { if left_open { x <= xt_v } else { x < xt_v } };

    let mut ilo = ilo;
    let mut ihi: i32;

    if ilo <= 0 {
        if x_smlr(xt[0]) {
            return (
                if all_inside || (rightmost_closed && x == xt[0]) {
                    1
                } else {
                    0
                },
                -1,
            );
        }
        ilo = 1;
    }
    ihi = ilo + 1;
    if ihi >= n {
        if x_grtr(xt[(n - 1) as usize]) {
            return (
                if all_inside || (rightmost_closed && x == xt[(n - 1) as usize]) {
                    n - 1
                } else {
                    n
                },
                1,
            );
        }
        if n <= 1 {
            // x < xt[0]
            return (
                if all_inside || (rightmost_closed && x == xt[0]) {
                    1
                } else {
                    0
                },
                -1,
            );
        }
        // Rust indexes the knot slice zero-based: the final interior
        // interval is [n-2, n-1], not C's one-based [n-1, n].
        ilo = n - 2;
        ihi = n - 1;
    }

    // ilo and ihi are 0-indexed here
    if x_smlr(xt[ihi as usize]) {
        if x_grtr(xt[ilo as usize]) {
            // lucky: same interval as last time
            return (ilo, 0);
        }
        // x < xt[ilo]: decrease ilo to capture x
        let mut istep: i32 = 1;
        loop {
            ihi = ilo;
            ilo = ihi - istep;
            if ilo <= 0 {
                break;
            }
            if !left_open && x >= xt[ilo as usize] {
                break;
            }
            if left_open && x > xt[ilo as usize] {
                break;
            }
            istep *= 2;
        }
        ilo = 0;
        if x_smlr(xt[0]) {
            return (
                if all_inside || (rightmost_closed && x == xt[0]) {
                    1
                } else {
                    0
                },
                -1,
            );
        }
    } else {
        // x >= xt[ihi]: increase ihi to capture x
        let mut istep: i32 = 1;
        loop {
            ilo = ihi;
            ihi = ilo + istep;
            if ihi >= n {
                break;
            }
            if !left_open && x < xt[ihi as usize] {
                break;
            }
            if left_open && x <= xt[ihi as usize] {
                break;
            }
            istep *= 2;
        }
        if x_grtr(xt[(n - 1) as usize]) {
            return (
                if all_inside || (rightmost_closed && x == xt[(n - 1) as usize]) {
                    n - 1
                } else {
                    n
                },
                1,
            );
        }
        ihi = n - 1;
    }

    // Narrow the interval using bisection
    if !left_open {
        loop {
            let middle = (ilo + ihi) / 2;
            if middle == ilo {
                return (ilo, 0);
            }
            if x >= xt[middle as usize] {
                ilo = middle;
            } else {
                ihi = middle;
            }
        }
    } else {
        loop {
            let middle = (ilo + ihi) / 2;
            if middle == ilo {
                return (ilo, 0);
            }
            if x > xt[middle as usize] {
                ilo = middle;
            } else {
                ihi = middle;
            }
        }
    }
}
