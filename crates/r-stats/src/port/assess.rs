//! DA7SST. The action codes in IRC distinguish a retry at a new radius,
//! an accepted step, and the final convergence tests.
use super::*;

pub(super) fn assess(iv: &mut [i32], v: &mut [f64]) {
    let mut nfc = iv[NFCALL];
    iv[SWITCH] = 0;
    iv[RESTOR] = 0;
    let mut rfac = 1.0;
    let mut good = true;
    // Each block corresponds to the numbered branch in DA7SST. The extra
    // pass at the maximum allowed radius (6) resumes at label 280.
    let mut label = match iv[IRC] {
        1 => 20,
        2 => 30,
        3 | 4 => 10,
        5 => 40,
        6 => 280,
        7..=11 => 220,
        12 => 170,
        _ => {
            iv[IRC] = 13;
            return;
        }
    };
    loop {
        label = match label {
            10 => {
                iv[STAGE] = 1;
                iv[RADINC] = 0;
                v[FLSTGD] = v[F0];
                if iv[TOOBIG] == 0 {
                    110
                } else {
                    iv[STAGE] = -1;
                    iv[XIRC] = iv[IRC];
                    60
                }
            }
            20 => {
                if iv[MODEL] != iv[MLSTGD] {
                    30
                } else {
                    iv[STAGE] = iv[STGLIM];
                    iv[RADINC] = -1;
                    110
                }
            }
            30 => {
                iv[STAGE] += 1;
                40
            }
            40 => {
                if iv[STAGE] > 0 {
                    50
                } else if iv[TOOBIG] != 0 {
                    60
                } else {
                    iv[STAGE] = -iv[STAGE];
                    match iv[XIRC] {
                        1 => 20,
                        2 => 30,
                        3 | 4 => 110,
                        5 => 70,
                        _ => 50,
                    }
                }
            }
            50 => {
                if iv[TOOBIG] == 0 {
                    70
                } else {
                    iv[TOOBIG] = 0;
                    if iv[RADINC] > 0 {
                        80
                    } else {
                        iv[STAGE] = -iv[STAGE];
                        iv[XIRC] = iv[IRC];
                        60
                    }
                }
            }
            60 => {
                iv[TOOBIG] = 0;
                v[RADFAC] = v[DECFAC];
                iv[RADINC] = iv[RADINC].saturating_sub(1);
                iv[IRC] = 5;
                iv[RESTOR] = 1;
                v[F] = v[FLSTGD];
                return;
            }
            70 => {
                if v[F] < v[FLSTGD] {
                    110
                } else {
                    if iv[MODEL] != iv[MLSTGD] {
                        iv[MODEL] = iv[MLSTGD];
                        iv[SWITCH] = 1;
                    }
                    80
                }
            }
            80 => {
                if v[FLSTGD] < v[F0] {
                    good = iv[STAGE] >= iv[STGLIM]
                        && i64::from(nfc) >= i64::from(iv[NFGCAL]) + i64::from(iv[STGLIM]) + 2
                        && iv[SWITCH] == 0;
                    iv[RESTOR] = 3;
                    v[F] = v[FLSTGD];
                    v[PREDUC] = v[PLSTGD];
                    v[GTSTEP] = v[GTSLST];
                    if iv[SWITCH] == 0 {
                        rfac = v[DSTNRM] / v[DSTSAV];
                    }
                    v[DSTNRM] = v[DSTSAV];
                    if good {
                        v[FDIF] = v[F0] - v[F];
                        iv[IRC] = 4;
                        v[RADFAC] = rfac;
                        return;
                    }
                    nfc = iv[NFGCAL];
                }
                110
            }
            110 => {
                v[FDIF] = v[F0] - v[F];
                if v[FDIF] > v[TUNER2] * v[PREDUC] || iv[RADINC] > 0 {
                    140
                } else {
                    if v[F] < v[F0] {
                        iv[NFGCAL] = nfc;
                    } else {
                        iv[MLSTGD] = iv[MODEL];
                        v[FLSTGD] = v[F];
                        v[F] = v[F0];
                        iv[RESTOR] = 1;
                    }
                    iv[IRC] = 1;
                    if iv[STAGE] >= iv[STGLIM] {
                        iv[IRC] = 5;
                        iv[RADINC] = iv[RADINC].saturating_sub(1);
                    }
                    160
                }
            }
            140 => {
                iv[NFGCAL] = nfc;
                rfac = 1.0;
                v[DSTSAV] = v[DSTNRM];
                if v[FDIF] > v[PREDUC] * v[TUNER1] {
                    190
                } else {
                    iv[IRC] = if iv[STAGE] < iv[STGLIM] { 2 } else { 4 };
                    160
                }
            }
            160 => {
                iv[XIRC] = iv[IRC];
                let emax = v[GTSTEP] + v[FDIF];
                v[RADFAC] = 0.5 * rfac;
                if emax < v[GTSTEP] {
                    v[RADFAC] = rfac * v[RDFCMN].max(0.5 * v[GTSTEP] / emax);
                }
                170
            }
            170 => {
                if v[RELDX] <= v[XFTOL] {
                    iv[IRC] = 12;
                    240
                } else {
                    iv[IRC] = iv[XIRC];
                    if v[F] < v[F0] { 200 } else { 230 }
                }
            }
            190 => {
                if v[FDIF] < -v[TUNER3] * v[GTSTEP] || iv[RADINC] < 0 || matches!(iv[RESTOR], 1 | 3)
                {
                    v[RADFAC] = 1.0;
                    iv[IRC] = 3;
                    230
                } else {
                    v[RADFAC] = v[RDFCMX];
                    let gts = v[GTSTEP];
                    if v[FDIF] < (0.5 / v[RADFAC] - 1.0) * gts {
                        v[RADFAC] = v[INCFAC].max(0.5 * gts / (gts + v[FDIF]));
                    }
                    iv[IRC] = 4;
                    if v[STPPAR] == 0.0
                        || (v[DST0] >= 0.0
                            && (v[DST0] < 2.0 * v[DSTNRM] || v[NREDUC] < 1.2 * v[FDIF]))
                    {
                        230
                    } else {
                        iv[IRC] = 5;
                        iv[RADINC] = iv[RADINC].saturating_add(1);
                        200
                    }
                }
            }
            200 => {
                v[FLSTGD] = v[F];
                iv[MLSTGD] = iv[MODEL];
                if iv[RESTOR] == 0 {
                    iv[RESTOR] = 2;
                }
                v[DSTSAV] = v[DSTNRM];
                iv[NFGCAL] = nfc;
                v[PLSTGD] = v[PREDUC];
                v[GTSLST] = v[GTSTEP];
                230
            }
            220 => {
                iv[IRC] = if v[DSTSAV] >= 0.0 { iv[XIRC] } else { 12 };
                240
            }
            230 => {
                iv[XIRC] = iv[IRC];
                240
            }
            240 => {
                if iv[RESTOR] == 1 && v[FLSTGD] < v[F0] {
                    iv[RESTOR] = 3;
                }
                if v[F].abs() < v[AFCTOL] {
                    iv[IRC] = 10;
                }
                if 0.5 * v[FDIF] > v[PREDUC] {
                    return;
                }
                let emax = v[RFCTOL] * v[F0].abs();
                let emaxs = v[SCTOL] * v[F0].abs();
                if v[PREDUC] <= emaxs && (v[DSTNRM] > v[LMAXS] || v[STPPAR] == 0.0) {
                    iv[IRC] = 11;
                }
                // DA7SST jumps over these tests only for DST0 < 0.
                if v[DST0].is_nan() || v[DST0] >= 0.0 {
                    let mut i = 0;
                    if (v[NREDUC] > 0.0 && v[NREDUC] <= emax)
                        || (v[NREDUC] == 0.0 && v[PREDUC] == 0.0)
                    {
                        i = 2;
                    }
                    if v[STPPAR] == 0.0 && v[RELDX] <= v[XCTOL] && good {
                        i += 1
                    }
                    if i > 0 {
                        iv[IRC] = i + 6;
                    }
                }
                if (iv[IRC] > 5 && iv[IRC] != 12) || v[STPPAR] == 0.0 {
                    return;
                }
                if v[DSTNRM] > v[LMAXS] {
                    if 0.5 * v[DSTNRM] <= v[LMAXS] {
                        return;
                    }
                    let xmax = v[LMAXS] / v[DSTNRM];
                    if xmax * (2.0 - xmax) * v[PREDUC] >= emaxs {
                        return;
                    }
                } else if v[PREDUC] >= emaxs || (v[DST0] > 0.0 && 0.5 * v[DST0] <= v[LMAXS]) {
                    return;
                }
                if v[NREDUC] < 0.0 {
                    290
                } else {
                    v[GTSLST] = v[GTSTEP];
                    v[DSTSAV] = if iv[IRC] == 12 { -v[DSTNRM] } else { v[DSTNRM] };
                    v[PLSTGD] = v[PREDUC];
                    iv[RESTOR] = if iv[RESTOR] == 3 { 0 } else { 2 };
                    iv[IRC] = 6;
                    return;
                }
            }
            280 => {
                v[GTSTEP] = v[GTSLST];
                v[DSTNRM] = v[DSTSAV].abs();
                iv[IRC] = if v[DSTSAV] <= 0.0 { 12 } else { iv[XIRC] };
                v[NREDUC] = -v[PREDUC];
                v[PREDUC] = v[PLSTGD];
                iv[RESTOR] = 3;
                290
            }
            _ => {
                if -v[NREDUC] <= v[SCTOL] * v[F0].abs() {
                    iv[IRC] = 11;
                }
                return;
            }
        };
    }
}
