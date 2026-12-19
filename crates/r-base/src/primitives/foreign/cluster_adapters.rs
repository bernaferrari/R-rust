use super::*;

pub(super) fn hclust_fortran_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "hclust";
    if values.len() != 10 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 10));
    }

    // hclust.f's ABI is three integer scalars, four integer/double history
    // and cache vectors of length n, member weights of length n, and the
    // packed dissimilarity vector of length n(n-1)/2. GNU's registration
    // carries no parameterTypes; the pinned Fortran definition does.
    let n = foreign_dimension(heap, values, 0, SYMBOL, 2)?;
    let len = foreign_dimension(heap, values, 1, SYMBOL, 0)?;
    let iopt = foreign_scalar_integer(heap, values, 2, SYMBOL)?;
    if !(1..=8).contains(&iopt) {
        return Err(EvalError::Condition(
            "hclust argument 3 method must be between 1 and 8".to_string(),
        )
        .into());
    }
    let expected_len = n
        .checked_mul(n.saturating_sub(1))
        .map(|value| value / 2)
        .ok_or_else(|| EvalError::Condition("hclust dissimilarity extent overflow".to_string()))?;
    if len != expected_len {
        return Err(EvalError::Condition(format!(
            "hclust argument 2 dimension must be n(n-1)/2, received {len}"
        ))
        .into());
    }
    let mut ia = foreign_integer_arg(heap, values, 3, SYMBOL)?;
    let mut ib = foreign_integer_arg(heap, values, 4, SYMBOL)?;
    let mut crit = foreign_real_arg(heap, values, 5, SYMBOL)?;
    let mut members = foreign_real_arg(heap, values, 6, SYMBOL)?;
    let mut nn = foreign_integer_arg(heap, values, 7, SYMBOL)?;
    let mut disnn = foreign_real_arg(heap, values, 8, SYMBOL)?;
    let mut diss = foreign_real_arg(heap, values, 9, SYMBOL)?;
    for (index, actual) in [
        (3, ia.len()),
        (4, ib.len()),
        (5, crit.len()),
        (6, members.len()),
        (7, nn.len()),
        (8, disnn.len()),
    ] {
        require_foreign_length(SYMBOL, index, actual, n)?;
    }
    require_foreign_length(SYMBOL, 9, diss.len(), len)?;

    r_stats::hclust::hclust(
        n,
        len,
        iopt,
        &mut ia,
        &mut ib,
        &mut crit,
        &mut members,
        &mut nn,
        &mut disnn,
        &mut diss,
    );

    let updates = [
        (3, integer_copyback(heap, values[3], ia)),
        (4, integer_copyback(heap, values[4], ib)),
        (5, real_copyback(heap, values[5], crit)),
        (6, real_copyback(heap, values[6], members)),
        (7, integer_copyback(heap, values[7], nn)),
        (8, real_copyback(heap, values[8], disnn)),
        (9, real_copyback(heap, values[9], diss)),
    ];
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

pub(super) fn hcass2_fortran_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "hcass2";
    if values.len() != 6 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 6));
    }
    let n = foreign_dimension(heap, values, 0, SYMBOL, 2)?;
    let ia = foreign_integer_arg(heap, values, 1, SYMBOL)?;
    let ib = foreign_integer_arg(heap, values, 2, SYMBOL)?;
    let mut order = foreign_integer_arg(heap, values, 3, SYMBOL)?;
    let mut iia = foreign_integer_arg(heap, values, 4, SYMBOL)?;
    let mut iib = foreign_integer_arg(heap, values, 5, SYMBOL)?;
    for (index, actual) in [
        (1, ia.len()),
        (2, ib.len()),
        (3, order.len()),
        (4, iia.len()),
        (5, iib.len()),
    ] {
        require_foreign_length(SYMBOL, index, actual, n)?;
    }

    r_stats::hclust::hcass2(n, &ia, &ib, &mut order, &mut iia, &mut iib);

    let updates = [
        (3, integer_copyback(heap, values[3], order)),
        (4, integer_copyback(heap, values[4], iia)),
        (5, integer_copyback(heap, values[5], iib)),
    ];
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

/// tools' Renctest registration exactly as tools/src/init.c arranges: the C
/// routine receives one `char **` whose elements have passed through
/// `translateChar`, prints only the first element, and `.C` copyback turns
/// every returned C string into an encoding-neutral native CHARSXP.
pub(super) fn renctest_c_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "Renctest";
    if values.len() != 1 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 1));
    }
    let elements = match heap.object(values[0]) {
        Some(RObject::String(items)) => items.clone(),
        _ => {
            return Err(
                EvalError::TypeError("wrong type for argument 1 in call to Renctest").into(),
            );
        }
    };

    let native = heap.io.native_encoding;
    let mut translated: Vec<Vec<u8>> = Vec::with_capacity(elements.len());
    for element in elements {
        let bytes = interner.string_bytes(element);
        // There is no NA representation in .C's char** ABI: NA_STRING crosses
        // as the two literal bytes "NA" exactly as GNU's Renctest probe shows.
        let input = if bytes == b"\0NA" {
            b"NA".as_slice()
        } else {
            bytes
        };
        match super::super::native_encoding::translate_char_to_native(
            input,
            interner.enc_mark(element),
            native,
        ) {
            Ok(bytes) => translated.push(bytes),
            Err(message) => return Err(EvalError::Condition(message.to_string()).into()),
        }
    }

    if let Some(first) = translated.first() {
        let mut line = Vec::with_capacity(first.len() + 24);
        line.extend_from_slice(b"'");
        line.extend_from_slice(first);
        line.extend_from_slice(b"', nbytes = ");
        line.extend_from_slice(first.len().to_string().as_bytes());
        line.extend_from_slice(b"\n");
        heap.io.emit_bytes(&line);
    }

    let copied: Vec<_> = translated
        .iter()
        .map(|bytes| super::super::native_encoding::intern_native_copyback(interner, bytes))
        .collect();
    let out = heap.alloc(RObject::String(copied));
    copy_shallow_attributes(heap, values[0], out);
    foreign_copyback_result(heap, interner, tagged, values, &[(0, out)])
}

pub(super) fn rcont2_c_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
    caller_env: ValueId,
) -> EvalResult {
    const SYMBOL: &str = "rcont2";
    if values.len() != 8 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 8));
    }

    // rcont.c's registered object is unusual: nrow, ncol and ntotal are
    // scalar ints BY VALUE in the public typed C-callable ABI, while the
    // remaining five slots are arrays. Ordinary .C pointer marshalling is
    // therefore not the operative GNU contract; this boundary admits the
    // scalar-value typed surface explicitly instead of projecting pointers.
    let nrow = foreign_dimension(heap, values, 0, SYMBOL, 2)?;
    let ncol = foreign_dimension(heap, values, 1, SYMBOL, 2)?;
    let nrowt = foreign_integer_arg(heap, values, 2, SYMBOL)?;
    let ncolt = foreign_integer_arg(heap, values, 3, SYMBOL)?;
    let ntotal = foreign_scalar_integer(heap, values, 4, SYMBOL)?;
    if ntotal < 0 {
        return Err(EvalError::Condition(
            "rcont2 argument 5 dimension must be at least 0".to_string(),
        )
        .into());
    }
    let total = ntotal as usize;
    let fact = foreign_real_arg(heap, values, 5, SYMBOL)?;
    let mut jwork = foreign_integer_arg(heap, values, 6, SYMBOL)?;
    let mut matrix = foreign_integer_arg(heap, values, 7, SYMBOL)?;
    require_foreign_length(SYMBOL, 2, nrowt.len(), nrow)?;
    require_foreign_length(SYMBOL, 3, ncolt.len(), ncol)?;
    require_foreign_length(SYMBOL, 5, fact.len(), total + 1)?;
    require_foreign_length(SYMBOL, 6, jwork.len(), ncol - 1)?;
    let cells = nrow
        .checked_mul(ncol)
        .ok_or_else(|| EvalError::Condition("rcont2 table size overflow".to_string()))?;
    require_foreign_length(SYMBOL, 7, matrix.len(), cells)?;
    let valid_margins = |margins: &[i32]| {
        margins.iter().all(|&x| x >= 0)
            && margins.iter().map(|&x| x as i64).sum::<i64>() == ntotal as i64
    };
    if !valid_margins(&nrowt[..nrow]) || !valid_margins(&ncolt[..ncol]) {
        return Err(EvalError::Condition(
            "rcont2 margins must be non-negative and sum to total".to_string(),
        )
        .into());
    }
    if fact[..=total].iter().any(|value| !value.is_finite()) {
        return Err(
            EvalError::Condition("rcont2 factorial values must be finite".to_string()).into(),
        );
    }

    r_stats::import_random_seed(heap, interner, caller_env)?;
    {
        let mut uniforms = || heap.rng.unif();
        r_stats::rcont2(
            &mut uniforms,
            nrow,
            ncol,
            &nrowt[..nrow],
            &ncolt[..ncol],
            ntotal,
            &fact,
            &mut jwork,
            &mut matrix,
        );
    }
    r_stats::sync_random_seed(heap, interner, caller_env);

    let updates = [
        (6, integer_copyback(heap, values[6], jwork)),
        (7, integer_copyback(heap, values[7], matrix)),
    ];
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

pub(in crate::primitives) fn stats_bindist_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    if values.len() != 5 {
        return Err(incorrect_foreign_count("BinDist", values.len(), 5));
    }
    let x = coerce_to_real_vec(heap, interner, values[0]);
    let w = coerce_to_real_vec(heap, interner, values[1]);
    let xlo = first_real(heap, values[2])?;
    let xhi = first_real(heap, values[3])?;
    let n_f = first_real(heap, values[4])?;
    if !n_f.is_finite() || (n_f as i32) <= 0 {
        return Err(EvalError::Condition("invalid 'n' argument".to_string()).into());
    }
    let n = n_f as usize;
    let mut y = vec![0.0_f64; 2 * n];
    let ixmax = (n as i32) - 2;
    let xdelta = (xhi - xlo) / ((n - 1) as f64);
    for (i, &xi) in x.iter().enumerate() {
        if xi.is_finite() {
            let xpos = (xi - xlo) / xdelta;
            if xpos > i32::MAX as f64 || xpos < i32::MIN as f64 {
                continue;
            }
            let ix = xpos.floor() as i32;
            let fx = xpos - (ix as f64);
            let wi = w.get(i).copied().unwrap_or(0.0);
            if (0..=ixmax).contains(&ix) {
                let u = ix as usize;
                y[u] += (1.0 - fx) * wi;
                y[u + 1] += fx * wi;
            } else if ix == -1 {
                y[0] += fx * wi;
            } else if ix == ixmax + 1 {
                y[ix as usize] += (1.0 - fx) * wi;
            }
        }
    }
    Ok(heap.alloc(RObject::Real(y)))
}

/// `.Fortran(C_kmns, x, m, p, centers, k, c1, c2, nc, an1, an2, ncp, D,
///           iTran, live, iter, wss, ifault)` — GNU's AS 136 Hartigan-Wong
/// adapter in `src/library/stats/src/kmns.f`.
pub(super) fn kmns_fortran_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
) -> EvalResult {
    const SYMBOL: &str = "kmns";
    if values.len() != 17 {
        return Err(incorrect_foreign_count(SYMBOL, values.len(), 17));
    }
    let a = foreign_real_arg(heap, values, 0, SYMBOL)?;
    let m = foreign_scalar_integer(heap, values, 1, SYMBOL)?;
    let n = foreign_scalar_integer(heap, values, 2, SYMBOL)?;
    let mut c = foreign_real_arg(heap, values, 3, SYMBOL)?;
    let k = foreign_scalar_integer(heap, values, 4, SYMBOL)?;
    let mut ic1 = foreign_integer_arg(heap, values, 5, SYMBOL)?;
    let mut ic2 = foreign_integer_arg(heap, values, 6, SYMBOL)?;
    let mut nc = foreign_integer_arg(heap, values, 7, SYMBOL)?;
    let mut an1 = foreign_real_arg(heap, values, 8, SYMBOL)?;
    let mut an2 = foreign_real_arg(heap, values, 9, SYMBOL)?;
    let mut ncp = foreign_integer_arg(heap, values, 10, SYMBOL)?;
    let mut d = foreign_real_arg(heap, values, 11, SYMBOL)?;
    let mut itran = foreign_integer_arg(heap, values, 12, SYMBOL)?;
    let mut live = foreign_integer_arg(heap, values, 13, SYMBOL)?;
    let mut iter = foreign_scalar_integer(heap, values, 14, SYMBOL)?;
    let mut wss = foreign_real_arg(heap, values, 15, SYMBOL)?;
    let mut ifault = foreign_scalar_integer(heap, values, 16, SYMBOL)?;

    if m <= 0 || n <= 0 || k <= 0 || iter <= 0 {
        return Err(EvalError::Condition("invalid dimensions in 'kmns'".to_string()).into());
    }
    let (m_u, n_u, k_u) = (m as usize, n as usize, k as usize);
    require_foreign_length(SYMBOL, 0, a.len(), m_u.saturating_mul(n_u))?;
    require_foreign_length(SYMBOL, 3, c.len(), k_u.saturating_mul(n_u))?;
    require_foreign_length(SYMBOL, 5, ic1.len(), m_u)?;
    require_foreign_length(SYMBOL, 6, ic2.len(), m_u)?;
    require_foreign_length(SYMBOL, 7, nc.len(), k_u)?;
    require_foreign_length(SYMBOL, 8, an1.len(), k_u)?;
    require_foreign_length(SYMBOL, 9, an2.len(), k_u)?;
    require_foreign_length(SYMBOL, 10, ncp.len(), k_u)?;
    require_foreign_length(SYMBOL, 11, d.len(), m_u)?;
    require_foreign_length(SYMBOL, 12, itran.len(), k_u + 1)?;
    require_foreign_length(SYMBOL, 13, live.len(), k_u)?;
    require_foreign_length(SYMBOL, 15, wss.len(), k_u)?;

    let trace_events = r_stats::kmns::kmns(&mut r_stats::kmns::KmnsState {
        a: &a,
        m: m_u,
        n: n_u,
        c: &mut c,
        k: k_u,
        ic1: &mut ic1,
        ic2: &mut ic2,
        nc: &mut nc,
        an1: &mut an1,
        an2: &mut an2,
        ncp: &mut ncp,
        d: &mut d,
        itran: &mut itran,
        live: &mut live,
        iter: &mut iter,
        wss: &mut wss,
        ifault: &mut ifault,
    });
    for event in trace_events {
        heap.emit(&event.format_gnu());
    }

    let updates = [
        (3, real_copyback(heap, values[3], c)),
        (5, integer_copyback(heap, values[5], ic1)),
        (6, integer_copyback(heap, values[6], ic2)),
        (7, integer_copyback(heap, values[7], nc)),
        (8, real_copyback(heap, values[8], an1)),
        (9, real_copyback(heap, values[9], an2)),
        (10, integer_copyback(heap, values[10], ncp)),
        (11, real_copyback(heap, values[11], d)),
        (12, integer_copyback(heap, values[12], itran)),
        (13, integer_copyback(heap, values[13], live)),
        (14, integer_copyback(heap, values[14], vec![iter])),
        (15, real_copyback(heap, values[15], wss)),
        (16, integer_copyback(heap, values[16], vec![ifault])),
    ];
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}

/// `.C(C_kmeans_Lloyd | C_kmeans_MacQueen, x, m, p, centers, k, c1, iter, nc, wss)`
pub(super) fn kmeans_simple_c_native_adapter(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    values: &[ValueId],
    symbol: &str,
) -> EvalResult {
    if values.len() != 9 {
        return Err(incorrect_foreign_count(symbol, values.len(), 9));
    }
    let x = foreign_real_arg(heap, values, 0, symbol)?;
    let n = foreign_scalar_integer(heap, values, 1, symbol)?;
    let p = foreign_scalar_integer(heap, values, 2, symbol)?;
    let mut cen = foreign_real_arg(heap, values, 3, symbol)?;
    let k = foreign_scalar_integer(heap, values, 4, symbol)?;
    let mut cl = foreign_integer_arg(heap, values, 5, symbol)?;
    let mut maxiter = foreign_scalar_integer(heap, values, 6, symbol)?;
    let mut nc = foreign_integer_arg(heap, values, 7, symbol)?;
    let mut wss = foreign_real_arg(heap, values, 8, symbol)?;

    if n <= 0 || p <= 0 || k <= 0 || k > n || maxiter <= 0 {
        return Err(EvalError::Condition(format!("invalid dimensions in '{symbol}'")).into());
    }
    let (n_u, p_u, k_u) = (n as usize, p as usize, k as usize);
    require_foreign_length(symbol, 0, x.len(), n_u.saturating_mul(p_u))?;
    require_foreign_length(symbol, 3, cen.len(), k_u.saturating_mul(p_u))?;
    require_foreign_length(symbol, 5, cl.len(), n_u)?;
    require_foreign_length(symbol, 7, nc.len(), k_u)?;
    require_foreign_length(symbol, 8, wss.len(), k_u)?;

    let mut state = r_stats::kmns::KmeansSimpleState {
        x: &x,
        n: n_u,
        p: p_u,
        cen: &mut cen,
        k: k_u,
        cl: &mut cl,
        maxiter: &mut maxiter,
        nc: &mut nc,
        wss: &mut wss,
    };
    if symbol == "kmeans_Lloyd" {
        r_stats::kmns::kmeans_lloyd(&mut state);
    } else {
        r_stats::kmns::kmeans_macqueen(&mut state);
    }

    let updates = [
        (3, real_copyback(heap, values[3], cen)),
        (5, integer_copyback(heap, values[5], cl)),
        (6, integer_copyback(heap, values[6], vec![maxiter])),
        (7, integer_copyback(heap, values[7], nc)),
        (8, real_copyback(heap, values[8], wss)),
    ];
    foreign_copyback_result(heap, interner, tagged, values, &updates)
}
