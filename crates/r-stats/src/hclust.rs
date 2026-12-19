//! Hierarchical clustering exactly as GNU stats' `hclust.f` arranges.
//!
//! The implementation intentionally keeps Fortran's one-based indexing and
//! nearest-neighbor caches. Median and centroid linkage can produce
//! non-monotone heights; the JB fix in GNU's update loop is therefore part of
//! the numerical contract, not an optional optimization.

/// Map row `i` and column `j` of the upper half diagonal symmetric matrix
/// onto GNU Fortran's one-based packed-vector index. `i` must be less than
/// `j`; temporaries are 64-bit exactly as the pinned `IOFFST` arranges.
fn ioffst(n: usize, i: usize, j: usize) -> usize {
    let n = n as i64;
    let i = i as i64;
    let j = j as i64;
    (j + (i - 1) * n - (i * (i + 1)) / 2) as usize
}

/// GNU's registered HCLUST Fortran kernel. Slice arguments are the public
/// `.Fortran` copyback buffers; only their first `n` entries are meaningful.
/// `diss` is the packed lower/upper off-diagonal triangle in GNU's storage
/// order and is updated in place exactly as the Fortran arranges.
#[allow(clippy::too_many_arguments)] // parameter list mirrors GNU's .Fortran hclust signature
pub fn hclust(
    n: usize,
    len: usize,
    iopt: i32,
    ia_out: &mut [i32],
    ib_out: &mut [i32],
    crit_out: &mut [f64],
    membr_out: &mut [f64],
    nn_out: &mut [i32],
    disnn_out: &mut [f64],
    diss_out: &mut [f64],
) {
    const INF: f64 = 1.0e300;

    // Fortran's one-based indexing is load-bearing here: the non-monotone
    // nearest-neighbor repair compares object numbers directly. Keep dummy
    // zero slots rather than transliterating the algorithm into a different
    // indexing algebra.
    let mut ia = vec![0i32; n + 1];
    let mut ib = vec![0i32; n + 1];
    let mut crit = vec![0.0f64; n + 1];
    let mut membr = vec![0.0f64; n + 1];
    let mut nn = vec![0i32; n + 1];
    let mut disnn = vec![0.0f64; n + 1];
    let mut diss = vec![0.0f64; len + 1];
    ia[1..=n].copy_from_slice(&ia_out[..n]);
    ib[1..=n].copy_from_slice(&ib_out[..n]);
    crit[1..=n].copy_from_slice(&crit_out[..n]);
    membr[1..=n].copy_from_slice(&membr_out[..n]);
    nn[1..=n].copy_from_slice(&nn_out[..n]);
    disnn[1..=n].copy_from_slice(&disnn_out[..n]);
    diss[1..=len].copy_from_slice(&diss_out[..len]);

    let mut flag = vec![true; n + 1];
    let mut ncl = n;

    if iopt == 8 {
        // Ward "D2" squares the input dissimilarities once, in place.
        for value in diss.iter_mut().take(len + 1).skip(1) {
            *value *= *value;
        }
    }

    // Create the initial nearest-neighbor list. NN and DISNN are the nearest
    // neighbor and its distance to the right of I exactly as GNU comments.
    let mut im = 0usize;
    let mut jj = 0usize;
    let mut jm = 0usize;
    for i in 1..n {
        let mut dmin = INF;
        for j in (i + 1)..=n {
            let ind = ioffst(n, i, j);
            if dmin > diss[ind] {
                dmin = diss[ind];
                jm = j;
            }
        }
        nn[i] = jm as i32;
        disnn[i] = dmin;
    }

    loop {
        // Determine the least dissimilarity using the NN list. Strictly
        // smaller comparison keeps the first tie exactly as Fortran.
        let mut dmin = INF;
        for i in 1..n {
            if flag[i] && disnn[i] < dmin {
                dmin = disnn[i];
                im = i;
                jm = nn[i] as usize;
            }
        }
        ncl -= 1;

        // Carry out one agglomeration.
        let i2 = im.min(jm);
        let j2 = im.max(jm);
        let step = n - ncl;
        ia[step] = i2 as i32;
        ib[step] = j2 as i32;
        let is_ward = iopt == 1 || iopt == 8;
        if iopt == 8 {
            dmin = dmin.sqrt();
        }
        crit[step] = dmin;
        flag[j2] = false;

        // Update dissimilarities from the new cluster.
        let mut dmin = INF;
        for k in 1..=n {
            if flag[k] && k != i2 {
                let ind1 = if i2 < k {
                    ioffst(n, i2, k)
                } else {
                    ioffst(n, k, i2)
                };
                let ind2 = if j2 < k {
                    ioffst(n, j2, k)
                } else {
                    ioffst(n, k, j2)
                };
                let d12 = diss[ioffst(n, i2, j2)];

                if is_ward {
                    // The pinned AArch64 Fortran build contracts both weighted
                    // additions and the final subtraction. These explicit
                    // mul_adds mirror the fmadd/fmsub instructions exactly.
                    let weighted_j = (membr[j2] + membr[k]) * diss[ind2];
                    let weighted = (membr[i2] + membr[k]).mul_add(diss[ind1], weighted_j);
                    diss[ind1] = (-membr[k]).mul_add(d12, weighted);
                    diss[ind1] /= membr[i2] + membr[j2] + membr[k];
                } else {
                    match iopt {
                        // Single link.
                        2 => diss[ind1] = diss[ind1].min(diss[ind2]),
                        // Complete link.
                        3 => diss[ind1] = diss[ind1].max(diss[ind2]),
                        // Average link / group average. The reference build
                        // contracts the weighted addition.
                        4 => {
                            let weighted_j = membr[j2] * diss[ind2];
                            diss[ind1] =
                                membr[i2].mul_add(diss[ind1], weighted_j) / (membr[i2] + membr[j2]);
                        }
                        // McQuitty.
                        5 => diss[ind1] = (diss[ind1] + diss[ind2]) / 2.0,
                        // Median (Gower), aka weighted centroid. This is the
                        // PR#4195 recurrence and may decrease height.
                        6 => {
                            let sum = diss[ind1] + diss[ind2];
                            diss[ind1] = (-0.5f64).mul_add(d12, sum) * 0.5;
                        }
                        // Unweighted centroid.
                        7 => {
                            let total = membr[i2] + membr[j2];
                            let weighted_j = membr[j2] * diss[ind2];
                            let weighted = membr[i2].mul_add(diss[ind1], weighted_j);
                            let correction = membr[i2] * membr[j2] * d12 / total;
                            diss[ind1] = (weighted - correction) / total;
                        }
                        _ => {}
                    }
                }

                if i2 < k {
                    if diss[ind1] < dmin {
                        dmin = diss[ind1];
                        jj = k;
                    }
                } else if diss[ind1] < disnn[k] {
                    // JB's non-monotone-methods fix: when the new cluster is
                    // to the right of K, it can still be K's nearest neighbor.
                    disnn[k] = diss[ind1];
                    nn[k] = i2 as i32;
                }
            }
        }
        membr[i2] += membr[j2];
        disnn[i2] = dmin;
        nn[i2] = jj as i32;

        // Redetermine nearest neighbors whose cached neighbor was folded into
        // the new cluster. The scan is only to the right exactly as GNU.
        for i in 1..n {
            if flag[i] && (nn[i] == i2 as i32 || nn[i] == j2 as i32) {
                let mut dmin = INF;
                for (j, active) in flag.iter().enumerate().skip(i + 1) {
                    if *active {
                        let ind = ioffst(n, i, j);
                        if diss[ind] < dmin {
                            dmin = diss[ind];
                            jj = j;
                        }
                    }
                }
                nn[i] = jj as i32;
                disnn[i] = dmin;
            }
        }

        if ncl <= 1 {
            break;
        }
    }

    ia_out[..n].copy_from_slice(&ia[1..=n]);
    ib_out[..n].copy_from_slice(&ib[1..=n]);
    crit_out[..n].copy_from_slice(&crit[1..=n]);
    membr_out[..n].copy_from_slice(&membr[1..=n]);
    nn_out[..n].copy_from_slice(&nn[1..=n]);
    disnn_out[..n].copy_from_slice(&disnn[1..=n]);
    diss_out[..len].copy_from_slice(&diss[1..=len]);
}

/// GNU's HCASS2 Fortran kernel: recode agglomerations into hclust's merge
/// matrix and expand the root pair into the horizontal dendrogram order.
pub fn hcass2(
    n: usize,
    ia_in: &[i32],
    ib_in: &[i32],
    order_out: &mut [i32],
    iia_out: &mut [i32],
    iib_out: &mut [i32],
) {
    let mut ia = vec![0i32; n + 1];
    let mut ib = vec![0i32; n + 1];
    let mut iia = vec![0i32; n + 1];
    let mut iib = vec![0i32; n + 1];
    ia[1..=n].copy_from_slice(&ia_in[..n]);
    ib[1..=n].copy_from_slice(&ib_in[..n]);
    iia[1..=n].copy_from_slice(&ia[1..=n]);
    iib[1..=n].copy_from_slice(&ib[1..=n]);

    // Recode clusters as negative merge-step numbers wherever later rows use
    // the smallest constituent object number as their cluster key.
    for i in 1..n.saturating_sub(1) {
        let k = ia[i].min(ib[i]);
        for j in (i + 1)..n {
            if ia[j] == k {
                iia[j] = -(i as i32);
            }
            if ib[j] == k {
                iib[j] = -(i as i32);
            }
        }
    }
    for i in 1..n {
        iia[i] = -iia[i];
        iib[i] = -iib[i];
    }
    for i in 1..n {
        if iia[i] > 0 && iib[i] < 0 {
            std::mem::swap(&mut iia[i], &mut iib[i]);
        }
        if iia[i] > 0 && iib[i] > 0 {
            let k1 = iia[i].min(iib[i]);
            let k2 = iia[i].max(iib[i]);
            iia[i] = k1;
            iib[i] = k2;
        }
    }

    // Expand the root pair, replacing each positive merge reference in place
    // by its two children while descending from the last merge to the first.
    let mut order = vec![0i32; n + 1];
    if n >= 2 {
        order[1] = iia[n - 1];
        order[2] = iib[n - 1];
    }
    let mut loc = 2usize;
    for i in (1..n.saturating_sub(1)).rev() {
        // Fortran fixes each inner scan's trip count before the scan starts;
        // LOC grows for later scans as expansion splits one merge reference.
        let scan_end = loc;
        for j in 1..=scan_end {
            if order[j] == i as i32 {
                order[j] = iia[i];
                if j == scan_end {
                    loc += 1;
                    order[loc] = iib[i];
                } else {
                    loc += 1;
                    for k in (j + 2..=loc).rev() {
                        order[k] = order[k - 1];
                    }
                    order[j + 1] = iib[i];
                }
                break;
            }
        }
    }
    for value in &mut order[1..=n] {
        *value = -*value;
    }

    order_out[..n].copy_from_slice(&order[1..=n]);
    iia_out[..n].copy_from_slice(&iia[1..=n]);
    iib_out[..n].copy_from_slice(&iib[1..=n]);
}

#[cfg(test)]
mod tests {
    use super::{hcass2, hclust};

    #[test]
    fn median_driver_heights_include_gnu_nonmonotone_step() {
        // The scaled reg-tests-1b dissimilarities exactly as the GNU oracle
        // prints them with 17 significant digits.
        let mut diss = vec![
            3.1482,
            1.8818,
            4.0376,
            5.1,
            3.8015999999999996,
            3.3166,
            4.7736,
            4.3775,
            2.3422,
            4.9878,
            8.6436,
            1.5443999999999998,
            2.9375999999999998,
            1.8816,
            3.4272000000000005,
            0.4,
            2.499,
            1.8336000000000001,
            0.8787000000000001,
            2.6399999999999997,
            5.4144000000000005,
            3.4848000000000003,
            3.0335999999999994,
            1.9594,
            1.6599999999999997,
            2.6592,
            2.8184,
            1.6377000000000002,
            2.9778999999999995,
            6.9488,
            2.88,
            3.7127999999999997,
            2.4055999999999997,
            2.0703000000000005,
            1.9466999999999999,
            2.0703,
            1.9700000000000002,
            6.6538,
            4.3758,
            1.8047999999999997,
            2.4402,
            1.8908999999999998,
            2.7642,
            2.9477999999999995,
            3.794400000000001,
            3.5984000000000003,
            1.8720999999999999,
            4.51,
            3.4577999999999998,
            2.1024,
            7.2114,
            2.1100000000000003,
            1.51,
            0.8466000000000001,
            2.3859,
            5.824,
            2.6058,
            2.496,
            1.1252,
            5.3253,
            1.8972000000000002,
            2.7264,
            4.752800000000001,
            2.673,
            6.687200000000001,
            6.676100000000001,
        ];
        let n = 12usize;
        let len = n * (n - 1) / 2;
        let mut ia = vec![0; n];
        let mut ib = vec![0; n];
        let mut crit = vec![0.0; n];
        let mut members = vec![1.0; n];
        let mut nn = vec![0; n];
        let mut disnn = vec![0.0; n];
        hclust(
            n,
            len,
            6,
            &mut ia,
            &mut ib,
            &mut crit,
            &mut members,
            &mut nn,
            &mut disnn,
            &mut diss,
        );
        let expected = [
            0.4,
            0.7626500000000002,
            1.1252,
            1.3792875,
            1.70595,
            1.6576749999999998,
            1.8908999999999998,
            1.6199734375000001,
            1.548624609375,
            3.09747490234375,
            6.097159350585937,
        ];
        assert_eq!(&crit[..n - 1], &expected);
    }

    #[test]
    fn hcass2_recodes_and_orders_small_tree() {
        let n = 3usize;
        let ia = [1, 1, 0];
        let ib = [2, 3, 0];
        let mut order = vec![0; n];
        let mut iia = vec![0; n];
        let mut iib = vec![0; n];
        hcass2(n, &ia, &ib, &mut order, &mut iia, &mut iib);
        assert_eq!(&iia[..2], &[-1, -3]);
        assert_eq!(&iib[..2], &[-2, 1]);
        assert_eq!(order, &[3, 1, 2]);
    }
}
