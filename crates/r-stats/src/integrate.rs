//! QUADPACK adaptive integration, transliterated from GNU R's
//! `src/appl/integrate.c` finite-range `Rdqags`/`rdqagse` path.
//!
//! The callback contract is the one used by R's `Rintfn`: the abscissa
//! vector is overwritten in place by the corresponding integrand values.

#![allow(clippy::too_many_arguments, clippy::needless_range_loop)]

#[derive(Debug)]
pub struct DqagsOutcome {
    pub value: f64,
    pub abs_error: f64,
    pub neval: i32,
    pub ierr: i32,
    pub subdivisions: i32,
}

type Integrand<'a> = dyn FnMut(&mut [f64]) -> Result<(), String> + 'a;

fn fmin2(a: f64, b: f64) -> f64 {
    if a < b { a } else { b }
}

fn fmax2(a: f64, b: f64) -> f64 {
    if a > b { a } else { b }
}

/// 21-point Gauss-Kronrod rule, operation-for-operation from `rdqk21`.
fn rdqk21(f: &mut Integrand<'_>, a: f64, b: f64) -> Result<(f64, f64, f64, f64), String> {
    const WG: [f64; 5] = [
        0.066_671_344_308_688_14,
        0.149_451_349_150_580_6,
        0.219_086_362_515_982_04,
        0.269_266_719_309_996_35,
        0.295_524_224_714_752_87,
    ];
    const XGK: [f64; 11] = [
        0.995_657_163_025_808_1,
        0.973_906_528_517_171_7,
        0.930_157_491_355_708_2,
        0.865_063_366_688_984_5,
        0.780_817_726_586_416_9,
        0.679_409_568_299_024_4,
        0.562_757_134_668_604_7,
        0.433_395_394_129_247_2,
        0.294_392_862_701_460_2,
        0.148_874_338_981_631_22,
        0.0,
    ];
    const WGK: [f64; 11] = [
        0.011_694_638_867_371_874,
        0.032_558_162_307_964_725,
        0.054_755_896_574_351_995,
        0.075_039_674_810_919_96,
        0.093_125_454_583_697_6,
        0.109_387_158_802_297_64,
        0.123_491_976_262_065_84,
        0.134_709_217_311_473_34,
        0.142_775_938_577_060_09,
        0.147_739_104_901_338_49,
        0.149_445_554_002_916_9,
    ];

    let epmach = f64::EPSILON;
    let uflow = f64::MIN_POSITIVE;
    let centr = (a + b) * 0.5;
    let hlgth = (b - a) * 0.5;
    let dhlgth = hlgth.abs();

    let mut fv1 = [0.0; 10];
    let mut fv2 = [0.0; 10];
    let mut vec = [0.0; 21];
    let mut resg = 0.0;
    vec[0] = centr;
    for j in 1..=5 {
        let jtw = j << 1;
        let absc = hlgth * XGK[jtw - 1];
        vec[(j << 1) - 1] = centr - absc;
        vec[j * 2] = centr + absc;
    }
    for j in 1..=5 {
        let jtwm1 = (j << 1) - 1;
        let absc = hlgth * XGK[jtwm1 - 1];
        vec[(j << 1) + 9] = centr - absc;
        vec[(j << 1) + 10] = centr + absc;
    }
    f(&mut vec)?;

    let fc = vec[0];
    let mut resk = WGK[10] * fc;
    let mut resabs = resk.abs();
    for j in 1..=5 {
        let jtw = j << 1;
        let fval1 = vec[(j << 1) - 1];
        let fval2 = vec[j * 2];
        fv1[jtw - 1] = fval1;
        fv2[jtw - 1] = fval2;
        let fsum = fval1 + fval2;
        resg += WG[j - 1] * fsum;
        resk += WGK[jtw - 1] * fsum;
        resabs += WGK[jtw - 1] * (fval1.abs() + fval2.abs());
    }
    for j in 1..=5 {
        let jtwm1 = (j << 1) - 1;
        let fval1 = vec[(j << 1) + 9];
        let fval2 = vec[(j << 1) + 10];
        fv1[jtwm1 - 1] = fval1;
        fv2[jtwm1 - 1] = fval2;
        let fsum = fval1 + fval2;
        resk += WGK[jtwm1 - 1] * fsum;
        resabs += WGK[jtwm1 - 1] * (fval1.abs() + fval2.abs());
    }
    let reskh = resk * 0.5;
    let mut resasc = WGK[10] * (fc - reskh).abs();
    for j in 1..=10 {
        resasc += WGK[j - 1] * ((fv1[j - 1] - reskh).abs() + (fv2[j - 1] - reskh).abs());
    }
    let result = resk * hlgth;
    resabs *= dhlgth;
    resasc *= dhlgth;
    let mut abserr = ((resk - resg) * hlgth).abs();
    if resasc != 0.0 && abserr != 0.0 {
        resasc *= fmin2(1.0, (abserr * 200.0 / resasc).powf(1.5));
        abserr = resasc;
    }
    if resabs > uflow / (epmach * 50.0) {
        abserr = fmax2(epmach * 50.0 * resabs, abserr);
    }
    Ok((result, abserr, resabs, resasc))
}

/// Epsilon-table extrapolation, using the C/Fortran one-based lattice
/// verbatim to avoid reordering the quadrature path.
fn rdqelg(
    n: &mut usize,
    epstab: &mut [f64],
    result: &mut f64,
    abserr: &mut f64,
    res3la: &mut [f64],
    nres: &mut usize,
) {
    let epmach = f64::EPSILON;
    let oflow = f64::MAX;
    *nres += 1;
    *abserr = oflow;
    *result = epstab[*n];
    if *n < 3 {
        *abserr = fmax2(*abserr, epmach * 5.0 * result.abs());
        return;
    }
    let limexp = 50usize;
    epstab[*n + 2] = epstab[*n];
    let newelm = (*n - 1) / 2;
    epstab[*n] = oflow;
    let num = *n;
    let mut k1 = *n;
    let mut jump_out = false;
    for i in 1..=newelm {
        let k2 = k1 - 1;
        let k3 = k1 - 2;
        let mut res = epstab[k1 + 2];
        let e0 = epstab[k3];
        let e1 = epstab[k2];
        let e2 = res;
        let e1abs = e1.abs();
        let delta2 = e2 - e1;
        let err2 = delta2.abs();
        let tol2 = fmax2(e2.abs(), e1abs) * epmach;
        let delta3 = e1 - e0;
        let err3 = delta3.abs();
        let tol3 = fmax2(e1abs, e0.abs()) * epmach;
        if err2 <= tol2 && err3 <= tol3 {
            *result = res;
            *abserr = err2 + err3;
            jump_out = true;
            break;
        }
        let e3 = epstab[k1];
        epstab[k1] = e1;
        let delta1 = e1 - e3;
        let err1 = delta1.abs();
        let tol1 = fmax2(e1abs, e3.abs()) * epmach;
        let mut ss = 0.0;
        let mut compute = false;
        if err1 > tol1 && err2 > tol2 && err3 > tol3 {
            ss = 1.0 / delta1 + 1.0 / delta2 - 1.0 / delta3;
            let epsinf = (ss * e1).abs();
            if epsinf > 1e-4 {
                compute = true;
            }
        }
        if !compute {
            *n = i + i - 1;
            break;
        }
        res = e1 + 1.0 / ss;
        epstab[k1] = res;
        k1 = k1.saturating_sub(2);
        let err_a = err2 + (res - e2).abs() + err3;
        if err_a <= *abserr {
            *abserr = err_a;
            *result = res;
        }
    }

    if !jump_out {
        if *n == limexp {
            *n = ((limexp / 2) << 1) - 1;
        }
        let mut ib = if (num / 2) << 1 == num { 2 } else { 1 };
        let ie = newelm + 1;
        for _ in 1..=ie {
            let ib2 = ib + 2;
            epstab[ib] = epstab[ib2];
            ib = ib2;
        }
        if num != *n {
            for (i, indx) in (1..=*n).zip((num - *n + 1)..=num) {
                epstab[i] = epstab[indx];
            }
        }
        if *nres >= 4 {
            *abserr = (*result - res3la[3]).abs()
                + (*result - res3la[2]).abs()
                + (*result - res3la[1]).abs();
            res3la[1] = res3la[2];
            res3la[2] = res3la[3];
            res3la[3] = *result;
        } else {
            res3la[*nres] = *result;
            *abserr = oflow;
        }
    }
    *abserr = fmax2(*abserr, epmach * 5.0 * result.abs());
}

/// Maintain the descending error ordering exactly as `rdqpsrt`.
fn rdqpsrt(
    limit: usize,
    last: usize,
    maxerr: &mut usize,
    ermax: &mut f64,
    elist: &[f64],
    iord: &mut [usize],
    nrmax: &mut usize,
) {
    if last <= 2 {
        iord[1] = 1;
        iord[2] = 2;
    } else {
        let errmax = elist[*maxerr];
        if *nrmax > 1 {
            let ido = *nrmax - 1;
            for _ in 1..=ido {
                let isucc = iord[*nrmax - 1];
                if errmax <= elist[isucc] {
                    break;
                }
                iord[*nrmax] = isucc;
                *nrmax -= 1;
            }
        }

        let jupbn = if last > limit / 2 + 2 {
            limit + 3 - last
        } else {
            last
        };
        let errmin = elist[last];
        let jbnd = jupbn - 1;
        let mut inserted = false;
        for i in *nrmax + 1..=jbnd {
            let isucc = iord[i];
            if errmax >= elist[isucc] {
                iord[i - 1] = *maxerr;
                let mut j = i;
                let mut k = jbnd;
                while j <= jbnd {
                    let isucc2 = iord[k];
                    if errmin < elist[isucc2] {
                        iord[k + 1] = last;
                        inserted = true;
                        break;
                    }
                    iord[k + 1] = isucc2;
                    j += 1;
                    k = k.saturating_sub(1);
                }
                if !inserted {
                    iord[i] = last;
                }
                inserted = true;
                break;
            }
            iord[i - 1] = isucc;
        }
        if !inserted {
            iord[jbnd] = *maxerr;
            iord[jupbn] = last;
        }
    }
    *maxerr = iord[*nrmax];
    *ermax = elist[*maxerr];
}

/// Globally adaptive finite-interval integration with extrapolation.
/// `last` corresponds to GNU's `last`/public `subdivisions` count.
#[allow(clippy::cognitive_complexity)]
fn rdqagse(
    f: &mut Integrand<'_>,
    a: f64,
    b: f64,
    epsabs: f64,
    epsrel: f64,
    limit: usize,
) -> Result<DqagsOutcome, String> {
    let epmach = f64::EPSILON;
    let uflow = f64::MIN_POSITIVE;
    let oflow = f64::MAX;
    let mut alist = vec![0.0; limit + 1];
    let mut blist = vec![0.0; limit + 1];
    let mut rlist = vec![0.0; limit + 1];
    let mut elist = vec![0.0; limit + 1];
    let mut iord = vec![0usize; limit + 1];

    let mut ier = 0;
    let mut last: usize;
    let mut result = 0.0;
    let mut abserr = 0.0;
    alist[1] = a;
    blist[1] = b;
    if epsabs <= 0.0 && epsrel < fmax2(epmach * 50.0, 5e-29) {
        return Ok(DqagsOutcome {
            value: result,
            abs_error: abserr,
            neval: 0,
            ierr: 6,
            subdivisions: 0,
        });
    }

    let (first_result, first_abserr, defabs, resasc_initial) = rdqk21(f, a, b)?;
    result = first_result;
    abserr = first_abserr;
    let dres = result.abs();
    let mut errbnd = fmax2(epsabs, epsrel * dres);
    last = 1;
    rlist[1] = result;
    elist[1] = abserr;
    iord[1] = 1;
    if abserr <= epmach * 100.0 * defabs && abserr > errbnd {
        ier = 2;
    }
    if limit == 1 {
        ier = 1;
    }
    if ier != 0 || (abserr <= errbnd && abserr != resasc_initial) || abserr == 0.0 {
        return Ok(DqagsOutcome {
            value: result,
            abs_error: abserr,
            neval: last as i32 * 42 - 21,
            ierr: ier,
            subdivisions: last as i32,
        });
    }

    let mut rlist2 = vec![0.0; 55];
    let mut res3la = vec![0.0; 4];
    rlist2[1] = result;
    let mut errmax = abserr;
    let mut maxerr = 1usize;
    let mut area = result;
    let mut errsum = abserr;
    abserr = oflow;
    let mut nrmax = 1usize;
    let mut nres = 0usize;
    let mut numrl2 = 2usize;
    let mut ktmin = 0i32;
    let mut extrap = false;
    let mut noext = false;
    let mut iroff1 = 0i32;
    let mut iroff2 = 0i32;
    let mut iroff3 = 0i32;
    let ksgn = if dres >= (1.0 - epmach * 50.0) * defabs {
        1
    } else {
        -1
    };
    let mut ierro = 0i32;
    let mut correc = 0.0;
    let mut erlarg = 0.0;
    let mut ertest = 0.0;
    let mut small = 0.0;
    let mut compute_global = false;

    last = 2;
    while last <= limit {
        let a1 = alist[maxerr];
        let b1 = (alist[maxerr] + blist[maxerr]) * 0.5;
        let a2 = b1;
        let b2 = blist[maxerr];
        let erlast = errmax;
        let (area1, error1, mut _resabs, defab1) = rdqk21(f, a1, b1)?;
        let (area2, error2, resabs2, defab2) = rdqk21(f, a2, b2)?;
        _resabs = resabs2;

        let area12 = area1 + area2;
        let erro12 = error1 + error2;
        errsum = errsum + erro12 - errmax;
        area = area + area12 - rlist[maxerr];
        if !(defab1 == error1 || defab2 == error2) {
            if (rlist[maxerr] - area12).abs() <= area12.abs() * 1e-5 && erro12 >= errmax * 0.99 {
                if extrap {
                    iroff2 += 1;
                } else {
                    iroff1 += 1;
                }
            }
            if last > 10 && erro12 > errmax {
                iroff3 += 1;
            }
        }
        rlist[maxerr] = area1;
        rlist[last] = area2;
        errbnd = fmax2(epsabs, epsrel * area.abs());

        if iroff1 + iroff2 >= 10 || iroff3 >= 20 {
            ier = 2;
        }
        if iroff2 >= 5 {
            ierro = 3;
        }
        if last == limit {
            ier = 1;
        }
        if fmax2(a1.abs(), b2.abs()) <= (epmach * 100.0 + 1.0) * (a2.abs() + uflow * 1e3) {
            ier = 4;
        }

        if error2 > error1 {
            alist[maxerr] = a2;
            alist[last] = a1;
            blist[last] = b1;
            rlist[maxerr] = area2;
            rlist[last] = area1;
            elist[maxerr] = error2;
            elist[last] = error1;
        } else {
            alist[last] = a2;
            blist[maxerr] = b1;
            blist[last] = b2;
            elist[maxerr] = error1;
            elist[last] = error2;
        }

        rdqpsrt(
            limit,
            last,
            &mut maxerr,
            &mut errmax,
            &elist,
            &mut iord,
            &mut nrmax,
        );
        if errsum <= errbnd {
            compute_global = true;
            break;
        }
        if ier != 0 {
            break;
        }
        if last == 2 {
            small = (b - a).abs() * 0.375;
            erlarg = errsum;
            ertest = errbnd;
            rlist2[2] = area;
            last += 1;
            continue;
        }
        if noext {
            last += 1;
            continue;
        }

        erlarg -= erlast;
        if (b1 - a1).abs() > small {
            erlarg += erro12;
        }
        if !extrap {
            if (blist[maxerr] - alist[maxerr]).abs() > small {
                last += 1;
                continue;
            }
            extrap = true;
            nrmax = 2;
        }

        let mut retry_same_last = false;
        if ierro != 3 && erlarg > ertest {
            let id = nrmax;
            let mut jupbnd = last;
            if last > limit / 2 + 2 {
                jupbnd = limit + 3 - last;
            }
            for _k in id..=jupbnd {
                maxerr = iord[nrmax];
                errmax = elist[maxerr];
                if (blist[maxerr] - alist[maxerr]).abs() > small {
                    retry_same_last = true;
                    break;
                }
                nrmax += 1;
            }
        }
        if retry_same_last {
            last += 1;
            continue;
        }

        numrl2 += 1;
        rlist2[numrl2] = area;
        let mut reseps = 0.0;
        let mut abseps = 0.0;
        rdqelg(
            &mut numrl2,
            &mut rlist2,
            &mut reseps,
            &mut abseps,
            &mut res3la,
            &mut nres,
        );
        ktmin += 1;
        if ktmin > 5 && abserr < errsum * 0.001 {
            ier = 5;
        }
        if abseps < abserr {
            ktmin = 0;
            abserr = abseps;
            result = reseps;
            correc = erlarg;
            ertest = fmax2(epsabs, epsrel * reseps.abs());
            if abserr <= ertest {
                break;
            }
        }
        if numrl2 == 1 {
            noext = true;
        }
        if ier == 5 {
            break;
        }
        maxerr = iord[1];
        errmax = elist[maxerr];
        nrmax = 1;
        extrap = false;
        small *= 0.5;
        erlarg = errsum;
        last += 1;
    }

    if abserr == oflow || compute_global {
        compute_global = true;
    } else if ier + ierro != 0 {
        if ierro == 3 {
            abserr += correc;
        }
        if ier == 0 {
            ier = 3;
        }
        if result == 0.0 || area == 0.0 {
            if abserr > errsum {
                compute_global = true;
            } else if area == 0.0 {
                compute_global = false;
            }
        } else if abserr / result.abs() > errsum / area.abs() {
            compute_global = true;
        }
    }

    if !compute_global {
        if !(ksgn == -1 && fmax2(result.abs(), area.abs()) <= defabs * 0.01)
            && (0.01 > result / area || result / area > 100.0 || errsum > area.abs())
        {
            ier = 5;
        }
    } else {
        result = 0.0;
        for k in 1..=last {
            result += rlist[k];
        }
        abserr = errsum;
    }

    Ok(DqagsOutcome {
        value: result,
        abs_error: abserr,
        neval: last as i32 * 42 - 21,
        ierr: ier,
        subdivisions: last as i32,
    })
}

/// 15-point transformed Gauss-Kronrod rule, operation-for-operation
/// from `rdqk15i`. The infinite range is mapped onto (0,1); doubly
/// infinite integration evaluates the reflected half as a second batch.
fn rdqk15i(
    f: &mut Integrand<'_>,
    boun: f64,
    inf: i32,
    a: f64,
    b: f64,
) -> Result<(f64, f64, f64, f64), String> {
    const WG: [f64; 8] = [
        0.0,
        0.129_484_966_168_869_693_270_611_432_679_082,
        0.0,
        0.279_705_391_489_276_667_901_467_771_423_78,
        0.0,
        0.381_830_050_505_118_944_950_369_775_488_975,
        0.0,
        0.417_959_183_673_469_387_755_102_040_816_327,
    ];
    const XGK: [f64; 8] = [
        0.991_455_371_120_812_639_206_854_697_526_329,
        0.949_107_912_342_758_524_526_189_684_047_851,
        0.864_864_423_359_769_072_789_712_788_640_926,
        0.741_531_185_599_394_439_863_864_773_280_788,
        0.586_087_235_467_691_130_294_144_838_258_73,
        0.405_845_151_377_397_166_906_606_412_076_961,
        0.207_784_955_007_898_467_600_689_403_773_245,
        0.0,
    ];
    const WGK: [f64; 8] = [
        0.022_935_322_010_529_224_963_732_008_058_97,
        0.063_092_092_629_978_553_290_700_663_189_204,
        0.104_790_010_322_250_183_839_876_322_541_518,
        0.140_653_259_715_525_918_745_189_590_510_238,
        0.169_004_726_639_267_902_826_583_426_598_55,
        0.190_350_578_064_785_409_913_256_402_421_014,
        0.204_432_940_075_298_892_414_161_999_234_649,
        0.209_482_141_084_727_828_012_999_174_891_714,
    ];

    let epmach = f64::EPSILON;
    let uflow = f64::MIN_POSITIVE;
    let dinf = f64::from(inf.min(1));
    let centr = (a + b) * 0.5;
    let hlgth = (b - a) * 0.5;

    let mut vec = [0.0; 15];
    let mut vec2 = [0.0; 15];
    let mut tabsc1 = boun + dinf * (1.0 - centr) / centr;
    vec[0] = tabsc1;
    if inf == 2 {
        vec2[0] = -tabsc1;
    }
    for j in 1..=7 {
        let absc = hlgth * XGK[j - 1];
        let absc1 = centr - absc;
        let absc2 = centr + absc;
        tabsc1 = boun + dinf * (1.0 - absc1) / absc1;
        let tabsc2 = boun + dinf * (1.0 - absc2) / absc2;
        vec[(j << 1) - 1] = tabsc1;
        vec[j * 2] = tabsc2;
        if inf == 2 {
            vec2[(j << 1) - 1] = -tabsc1;
            vec2[j * 2] = -tabsc2;
        }
    }
    f(&mut vec)?;
    if inf == 2 {
        f(&mut vec2)?;
    }

    let mut fval1 = vec[0];
    if inf == 2 {
        fval1 += vec2[0];
    }
    let fc = fval1 / centr / centr;
    let mut resg = WG[7] * fc;
    let mut resk = WGK[7] * fc;
    let mut resabs = resk.abs();
    let mut fv1 = [0.0; 7];
    let mut fv2 = [0.0; 7];
    for j in 1..=7 {
        let absc = hlgth * XGK[j - 1];
        let absc1 = centr - absc;
        let absc2 = centr + absc;
        let mut fval1 = vec[(j << 1) - 1];
        let mut fval2 = vec[j * 2];
        if inf == 2 {
            fval1 += vec2[(j << 1) - 1];
            fval2 += vec2[j * 2];
        }
        fval1 = fval1 / absc1 / absc1;
        fval2 = fval2 / absc2 / absc2;
        fv1[j - 1] = fval1;
        fv2[j - 1] = fval2;
        let fsum = fval1 + fval2;
        resg = WG[j - 1].mul_add(fsum, resg);
        resk = WGK[j - 1].mul_add(fsum, resk);
        resabs = WGK[j - 1].mul_add(fval1.abs() + fval2.abs(), resabs);
    }
    let reskh = resk * 0.5;
    let mut resasc = WGK[7] * (fc - reskh).abs();
    for j in 1..=7 {
        resasc = WGK[j - 1].mul_add((fv1[j - 1] - reskh).abs() + (fv2[j - 1] - reskh).abs(), resasc);
    }
    let result = resk * hlgth;
    resasc *= hlgth;
    resabs *= hlgth;
    let mut abserr = ((resk - resg) * hlgth).abs();
    if resasc != 0.0 && abserr != 0.0 {
        abserr = resasc * fmin2(1.0, (abserr * 200.0 / resasc).powf(1.5));
    }
    if resabs > uflow / (epmach * 50.0) {
        abserr = fmax2(epmach * 50.0 * resabs, abserr);
    }
    Ok((result, abserr, resabs, resasc))
}

/// Globally adaptive infinite-interval integration with extrapolation,
/// transliterated from `rdqagie` onto the one-based lattice used by the
/// finite-interval port above.
#[allow(clippy::cognitive_complexity)]
fn rdqagie(
    f: &mut Integrand<'_>,
    bound: f64,
    inf: i32,
    epsabs: f64,
    epsrel: f64,
    limit: usize,
) -> Result<DqagsOutcome, String> {
    let epmach = f64::EPSILON;
    let uflow = f64::MIN_POSITIVE;
    let oflow = f64::MAX;
    let mut alist = vec![0.0; limit + 1];
    let mut blist = vec![0.0; limit + 1];
    let mut rlist = vec![0.0; limit + 1];
    let mut elist = vec![0.0; limit + 1];
    let mut iord = vec![0usize; limit + 1];

    let mut ier = 0;
    let mut result = 0.0;
    let mut abserr = 0.0;
    let mut last: usize;
    alist[1] = 0.0;
    blist[1] = 1.0;
    rlist[1] = 0.0;
    elist[1] = 0.0;
    iord[1] = 0;
    if epsabs <= 0.0 && epsrel < fmax2(epmach * 50.0, 5e-29) {
        return Ok(DqagsOutcome {
            value: result,
            abs_error: abserr,
            neval: 0,
            ierr: 6,
            subdivisions: 0,
        });
    }

    // inf == 2 integrates (-Inf,0) and (0,Inf) together through the
    // reflected second evaluation batch; otherwise the finite bound
    // anchors the transformation exactly as GNU arranges.
    let boun = if inf == 2 { 0.0 } else { bound };
    let (first_result, first_abserr, defabs, resabs_initial) = rdqk15i(f, boun, inf, 0.0, 1.0)?;
    result = first_result;
    abserr = first_abserr;
    last = 1;
    rlist[1] = result;
    elist[1] = abserr;
    iord[1] = 1;
    let dres = result.abs();
    let mut errbnd = fmax2(epsabs, epsrel * dres);
    if abserr <= epmach * 100.0 * defabs && abserr > errbnd {
        ier = 2;
    }
    if limit == 1 {
        ier = 1;
    }
    if ier != 0 || (abserr <= errbnd && abserr != resabs_initial) || abserr == 0.0 {
        let mut neval = last as i32 * 30 - 15;
        if inf == 2 {
            neval <<= 1;
        }
        let out_ier = if ier > 2 { ier - 1 } else { ier };
        return Ok(DqagsOutcome {
            value: result,
            abs_error: abserr,
            neval,
            ierr: out_ier,
            subdivisions: last as i32,
        });
    }

    let mut rlist2 = vec![0.0; 55];
    let mut res3la = vec![0.0; 4];
    rlist2[1] = result;
    let mut errmax = abserr;
    let mut maxerr = 1usize;
    let mut area = result;
    let mut errsum = abserr;
    abserr = oflow;
    let mut nrmax = 1usize;
    let mut nres = 0usize;
    let mut ktmin = 0i32;
    let mut numrl2 = 2usize;
    let mut extrap = false;
    let mut noext = false;
    let mut ierro = 0i32;
    let mut iroff1 = 0i32;
    let mut iroff2 = 0i32;
    let mut iroff3 = 0i32;
    let ksgn = if dres >= (1.0 - epmach * 50.0) * defabs { 1 } else { -1 };
    let mut correc = 0.0;
    let mut erlarg = 0.0;
    let mut ertest = 0.0;
    let mut small = 0.0;
    let mut compute_global = false;

    last = 2;
    while last <= limit {
        let a1 = alist[maxerr];
        let b1 = (alist[maxerr] + blist[maxerr]) * 0.5;
        let a2 = b1;
        let b2 = blist[maxerr];
        let erlast = errmax;
        let (area1, error1, _resabs, defab1) = rdqk15i(f, boun, inf, a1, b1)?;
        let (area2, error2, _resabs2, defab2) = rdqk15i(f, boun, inf, a2, b2)?;

        let area12 = area1 + area2;
        let erro12 = error1 + error2;
        errsum = errsum + erro12 - errmax;
        area = area + area12 - rlist[maxerr];
        if !(defab1 == error1 || defab2 == error2) {
            if (rlist[maxerr] - area12).abs() <= area12.abs() * 1e-5 && erro12 >= errmax * 0.99 {
                if extrap {
                    iroff2 += 1;
                } else {
                    iroff1 += 1;
                }
            }
            if last > 10 && erro12 > errmax {
                iroff3 += 1;
            }
        }
        rlist[maxerr] = area1;
        rlist[last] = area2;
        errbnd = fmax2(epsabs, epsrel * area.abs());

        if iroff1 + iroff2 >= 10 || iroff3 >= 20 {
            ier = 2;
        }
        if iroff2 >= 5 {
            ierro = 3;
        }
        if last == limit {
            ier = 1;
        }
        if fmax2(a1.abs(), b2.abs()) <= (epmach * 100.0 + 1.0) * (a2.abs() + uflow * 1e3) {
            ier = 4;
        }

        if error2 <= error1 {
            alist[last] = a2;
            blist[maxerr] = b1;
            blist[last] = b2;
            elist[maxerr] = error1;
            elist[last] = error2;
        } else {
            alist[maxerr] = a2;
            alist[last] = a1;
            blist[last] = b1;
            rlist[maxerr] = area2;
            rlist[last] = area1;
            elist[maxerr] = error2;
            elist[last] = error1;
        }

        rdqpsrt(limit, last, &mut maxerr, &mut errmax, &elist, &mut iord, &mut nrmax);
        if errsum <= errbnd {
            compute_global = true;
            break;
        }
        if ier != 0 {
            break;
        }
        if last == 2 {
            small = 0.375;
            erlarg = errsum;
            ertest = errbnd;
            rlist2[2] = area;
            last += 1;
            continue;
        }
        if noext {
            last += 1;
            continue;
        }

        erlarg -= erlast;
        if (b1 - a1).abs() > small {
            erlarg += erro12;
        }
        if !extrap {
            if (blist[maxerr] - alist[maxerr]).abs() > small {
                last += 1;
                continue;
            }
            extrap = true;
            nrmax = 2;
        }

        let mut retry_same_last = false;
        if ierro != 3 && erlarg > ertest {
            let id = nrmax;
            let mut jupbnd = last;
            if last > limit / 2 + 2 {
                jupbnd = limit + 3 - last;
            }
            for _k in id..=jupbnd {
                maxerr = iord[nrmax];
                errmax = elist[maxerr];
                if (blist[maxerr] - alist[maxerr]).abs() > small {
                    retry_same_last = true;
                    break;
                }
                nrmax += 1;
            }
        }
        if retry_same_last {
            last += 1;
            continue;
        }

        numrl2 += 1;
        rlist2[numrl2] = area;
        let mut reseps = 0.0;
        let mut abseps = 0.0;
        rdqelg(&mut numrl2, &mut rlist2, &mut reseps, &mut abseps, &mut res3la, &mut nres);
        ktmin += 1;
        if ktmin > 5 && abserr < errsum * 0.001 {
            ier = 5;
        }
        if abseps < abserr {
            ktmin = 0;
            abserr = abseps;
            result = reseps;
            correc = erlarg;
            ertest = fmax2(epsabs, epsrel * reseps.abs());
            if abserr <= ertest {
                break;
            }
        }
        if numrl2 == 1 {
            noext = true;
        }
        if ier == 5 {
            break;
        }
        maxerr = iord[1];
        errmax = elist[maxerr];
        nrmax = 1;
        extrap = false;
        small *= 0.5;
        erlarg = errsum;
        last += 1;
    }

    // GNU's goto lattice exactly: convergence failure and divergence
    // testing only run when the global-sum jump was not already taken;
    // area == zero exits directly without the divergence test.
    let mut test_divergence = false;
    if abserr == oflow || compute_global {
        compute_global = true;
    } else if ier + ierro == 0 {
        test_divergence = true;
    } else {
        if ierro == 3 {
            abserr += correc;
        }
        if ier == 0 {
            ier = 3;
        }
        if result == 0.0 || area == 0.0 {
            if abserr > errsum {
                compute_global = true;
            } else if area != 0.0 {
                test_divergence = true;
            }
        } else if abserr / result.abs() > errsum / area.abs() {
            compute_global = true;
        } else {
            test_divergence = true;
        }
    }

    if test_divergence
        && !(ksgn == -1 && fmax2(result.abs(), area.abs()) <= defabs * 0.01)
        && (0.01 > result / area || result / area > 100.0 || errsum > area.abs())
    {
        ier = 6;
    }
    if compute_global {
        result = 0.0;
        for k in 1..=last {
            result += rlist[k];
        }
        abserr = errsum;
    }

    let mut neval = last as i32 * 30 - 15;
    if inf == 2 {
        neval <<= 1;
    }
    if ier > 2 {
        ier -= 1;
    }
    Ok(DqagsOutcome {
        value: result,
        abs_error: abserr,
        neval,
        ierr: ier,
        subdivisions: last as i32,
    })
}

/// GNU `Rdqagi` infinite-interval entry point. `inf` is 1 for
/// (bound,+Inf), -1 for (-Inf,bound), and 2 for the doubly infinite line.
pub fn rdqagi(
    f: &mut Integrand<'_>,
    bound: f64,
    inf: i32,
    epsabs: f64,
    epsrel: f64,
    limit: usize,
) -> Result<DqagsOutcome, String> {
    if limit < 1 {
        return Ok(DqagsOutcome {
            value: 0.0,
            abs_error: 0.0,
            neval: 0,
            ierr: 6,
            subdivisions: 0,
        });
    }
    rdqagie(f, bound, inf, epsabs, epsrel, limit)
}

/// GNU `Rdqags` finite-interval entry point.
pub fn rdqags(
    f: &mut Integrand<'_>,
    a: f64,
    b: f64,
    epsabs: f64,
    epsrel: f64,
    limit: usize,
) -> Result<DqagsOutcome, String> {
    if limit < 1 {
        return Ok(DqagsOutcome {
            value: 0.0,
            abs_error: 0.0,
            neval: 0,
            ierr: 6,
            subdivisions: 0,
        });
    }
    rdqagse(f, a, b, epsabs, epsrel, limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn integrate<F: FnMut(&mut [f64]) -> Result<(), String>>(f: &mut F) -> DqagsOutcome {
        rdqags(
            f,
            0.0,
            1.0,
            f64::EPSILON.powf(0.25),
            f64::EPSILON.powf(0.25),
            100,
        )
        .unwrap()
    }

    #[test]
    fn constant_and_endpoint_singularity_follow_quadpack_shape() {
        let one = integrate(&mut |xs: &mut [f64]| {
            xs.fill(1.0);
            Ok(())
        });
        assert_eq!(one.value, 1.0);
        assert_eq!(one.subdivisions, 1);
        assert_eq!(one.ierr, 0);

        let invsqrt = integrate(&mut |xs: &mut [f64]| {
            for x in xs {
                *x = if *x == 0.0 {
                    f64::INFINITY
                } else {
                    1.0 / x.sqrt()
                };
            }
            Ok(())
        });
        assert!((invsqrt.value - 2.0).abs() < 1e-12, "{invsqrt:?}");
        assert_eq!(invsqrt.ierr, 0);
    }

    #[test]
    fn infinite_ranges_follow_quadpack_dqagi_shape() {
        let tol = f64::EPSILON.powf(0.25);
        let positive = rdqagi(
            &mut |xs: &mut [f64]| {
                for x in xs {
                    *x = (-*x).exp();
                }
                Ok(())
            },
            0.0,
            1,
            tol,
            tol,
            100,
        )
        .unwrap();
        assert!((positive.value - 1.0).abs() < 1e-8, "{positive:?}");
        assert_eq!(positive.subdivisions, 3);
        assert_eq!(positive.ierr, 0);

        let negative = rdqagi(
            &mut |xs: &mut [f64]| {
                for x in xs {
                    *x = x.exp();
                }
                Ok(())
            },
            0.0,
            -1,
            tol,
            tol,
            100,
        )
        .unwrap();
        assert!((negative.value - 1.0).abs() < 1e-8, "{negative:?}");
        assert_eq!(negative.subdivisions, 3);
        assert_eq!(negative.ierr, 0);
    }
}
