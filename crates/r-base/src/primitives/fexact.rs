//! Fixed-margin network for Fisher's r by c test (Mehta and Patel).
//! Each layer consumes one column. Nodes with the same sorted residual
//! margins share their outgoing edges, even across row permutations.
use super::*;
use std::collections::BTreeMap;

const TOL: f64 = 3.45254e-7;
const SPACE: &str = "FEXACT error 40.\nOut of workspace.";
const PATHS: &str = "FEXACT error 7(location). LDSTP is too small for this problem.\nIncrease workspace or consider using 'simulate.p.value=TRUE'";

fn log_multinomial(fact: &[f64], n: usize, parts: &[usize]) -> f64 {
    parts.iter().fold(fact[n], |acc, &k| acc - fact[k])
}

// The mixed radix key check limits the number of positive margins to
// 30. Enumerate only feasible allocations, using a single scratch column.
fn allocations(
    rows: &[usize],
    left: usize,
    capacity: usize,
    column: &mut [usize],
    visit: &mut impl FnMut(&[usize]) -> Result<(), EvalError>,
) -> Result<(), EvalError> {
    let i = column.len() - rows.len();
    if rows.len() == 1 {
        column[i] = left;
        return visit(column);
    }
    let rest = capacity - rows[0];
    for x in left.saturating_sub(rest)..=left.min(rows[0]) {
        column[i] = x;
        allocations(&rows[1..], left - x, rest, column, visit)?;
    }
    Ok(())
}

#[derive(Default)]
struct Paths(Vec<(f64, f64)>);
impl Paths {
    // Equivalent path lengths have a common probability. Preserve their
    // multiplicity rather than expanding them back into individual tables.
    fn insert(&mut self, length: f64, count: f64, remaining: &mut usize) -> Result<(), EvalError> {
        let at = self.0.partition_point(|&(v, _)| v < length - TOL);
        if let Some((v, n)) = self.0.get_mut(at)
            && *v <= length + TOL
        {
            *n += count;
            if !n.is_finite() {
                return Err(EvalError::TypeError(PATHS));
            }
        } else {
            *remaining = remaining
                .checked_sub(1)
                .ok_or(EvalError::TypeError(PATHS))?;
            self.0.insert(at, (length, count));
        }
        Ok(())
    }
}

// GNU fexact.c partitions its integer workspace between the factorial
// table, marginal scratch space, and two alternating node/path layers.
fn limits(
    nr: usize,
    nc: usize,
    total: usize,
    workspace: usize,
    mult: usize,
) -> Result<(usize, usize), EvalError> {
    let (r, c) = (nr.min(nc) as u64, nr.max(nc) as u64);
    let stack = 200.max(workspace as u64 / 1000);
    let k = r + c + 1;
    let fixed = 2 * (total as u64 + 1)
        + 3 * c
        + 2 * r
        + (k * (5 + 2 * c)).max(7 * c + 4 * stack)
        + 2 * k.max(c + 1 + 2 * stack);
    let nodes = ((workspace as u64).saturating_sub(fixed) / (18 + 10 * mult as u64))
        .saturating_sub(1) as usize;
    if nodes == 0 {
        return Err(EvalError::TypeError(SPACE));
    }
    Ok((nodes, nodes * mult))
}

fn check_key(rows: &[usize]) -> Result<(), EvalError> {
    let mut key = 1;
    for (i, &r) in rows.iter().enumerate() {
        if r + 1 > i32::MAX as usize / key {
            let code = if i + 1 == rows.len() { 501 } else { 5 };
            return Err(EvalError::Condition(format!(
                "FEXACT error {code}.\nThe hash table key cannot be computed because the largest key\nis larger than the largest representable int.\nThe algorithm cannot proceed.\nReduce the workspace, consider using 'simulate.p.value=TRUE' or another algorithm."
            )));
        }
        key *= r + 1;
    }
    Ok(())
}

// Cochran's criteria apply to the remaining subtable at each node.
fn hybrid_offset(
    rows: &[usize],
    cols: &[usize],
    fact: &[f64],
    n: usize,
    params: &[f64],
) -> Option<(f64, f64)> {
    let rows = &rows[rows.partition_point(|&x| x == 0)..];
    if params[0] <= 0.0
        || rows.len() < 2
        || cols.len() < 2
        || rows[0] as f64 * cols[0] as f64 <= n as f64 * params[2]
    {
        return None;
    }
    let cells = rows.len() * cols.len();
    let large: usize = rows
        .iter()
        .map(|&x| {
            cols.len() - cols.partition_point(|&y| x as f64 * (y as f64) < (n as f64 * params[0]))
        })
        .sum();
    if 100.0 * (large as f64) < cells as f64 * params[1] {
        return None;
    }
    let log = |k: usize| fact[k] - fact[k - 1];
    let df = ((rows.len() - 1) * (cols.len() - 1)) as f64;
    let offset = rows.iter().map(|&x| log(x)).sum::<f64>() * (cols.len() - 1) as f64
        + cols.iter().map(|&y| log(y)).sum::<f64>() * (rows.len() - 1) as f64
        + df * (2.0 * std::f64::consts::PI).ln()
        - (cells - 1) as f64 * log(n);
    Some((df, offset))
}

fn check_limits(heap: &Heap) -> Result<(), EvalError> {
    if heap
        .limits
        .cancellation
        .as_ref()
        .is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed))
    {
        return Err(EvalError::TypeError("operation cancelled"));
    }
    if heap
        .limits
        .eval_deadline
        .is_some_and(|t| web_time::Instant::now() >= t)
    {
        return Err(EvalError::TypeError("evaluation time limit exceeded"));
    }
    Ok(())
}
// Only approximate subtrees with completions on both sides of the
// observed statistic. A second network keeps just the shortest and
// longest path to each node, so this pass needs no path frequencies.
fn bounds(
    heap: &Heap,
    rows: &[usize],
    cols: &[usize],
    fact: &[f64],
    max_nodes: usize,
) -> Result<(f64, f64), EvalError> {
    let mut layer = BTreeMap::from([(rows.to_vec(), (0.0, 0.0))]);
    let mut column = vec![0; rows.len()];
    let mut residual = column.clone();
    let mut edges = 0usize;
    for &c in cols {
        let mut next = BTreeMap::new();
        for (margins, (lo, hi)) in layer {
            allocations(
                &margins,
                c,
                margins.iter().sum(),
                &mut column,
                &mut |values| {
                    edges += 1;
                    if edges.is_multiple_of(1024) {
                        check_limits(heap)?;
                    }
                    let edge = log_multinomial(fact, c, values);
                    for ((r, &m), &v) in residual.iter_mut().zip(&margins).zip(values) {
                        *r = m - v;
                    }
                    residual.sort_unstable();
                    let entry = next
                        .entry(residual.clone())
                        .or_insert((f64::INFINITY, f64::NEG_INFINITY));
                    entry.0 = entry.0.min(lo + edge);
                    entry.1 = entry.1.max(hi + edge);
                    if next.len() > max_nodes {
                        return Err(EvalError::TypeError(SPACE));
                    }
                    Ok(())
                },
            )?;
        }
        layer = next;
    }
    layer
        .into_values()
        .next()
        .ok_or(EvalError::TypeError(SPACE))
}

fn network(
    heap: &Heap,
    table: &[i32],
    nr: usize,
    params: &[f64],
    workspace: usize,
    mult: usize,
) -> Result<f64, EvalError> {
    let nc = table.len() / nr;
    let mut rows = vec![0; nr];
    let mut cols = vec![0; nc];
    let mut total = 0usize;
    for (i, &count) in table.iter().enumerate() {
        let v = usize::try_from(count).map_err(|_| {
            EvalError::TypeError("FEXACT error 2.\nAll elements of TABLE must be nonnegative.")
        })?;
        total = total
            .checked_add(v)
            .filter(|&n| n <= i32::MAX as usize)
            .ok_or(EvalError::TypeError(SPACE))?;
        rows[i % nr] += v;
        cols[i / nr] += v;
    }
    if total == 0 {
        return Err(EvalError::TypeError(
            "FEXACT error 3.\nAll elements of TABLE are zero.\nPRT and PRE are set to missing values.",
        ));
    }
    let (max_nodes, max_paths) = limits(nr, nc, total, workspace, mult)?;
    if nr > nc {
        std::mem::swap(&mut rows, &mut cols)
    }
    rows.sort_unstable();
    cols.sort_unstable();
    check_key(&rows)?;
    rows.retain(|&v| v > 0);
    cols.retain(|&v| v > 0);
    if rows.len() < 2 || cols.len() < 2 {
        return Ok(1.0);
    }
    // The two path layers can coexist while a node also needs both
    // extremum layers. Budget their backing storage and spare capacity
    // before allocating the factorial table.
    let bytes = (total + 1)
        .saturating_mul(8)
        .saturating_add(max_paths.saturating_mul(64))
        .saturating_add(
            max_nodes.saturating_mul(4 * (128 + rows.len() * std::mem::size_of::<usize>())),
        );
    heap.check_allocation(bytes, 1)?;
    let mut fact = Vec::new();
    fact.try_reserve_exact(total + 1)
        .map_err(|_| EvalError::TypeError(SPACE))?;
    fact.resize(total + 1, 0.0);
    fact[2] = 2_f64.ln();
    // Same recurrence and subtraction order as fexact.c.
    for i in (3..=total).step_by(2) {
        fact[i] = fact[i - 1] + (i as f64).ln();
        let j = i + 1;
        if j <= total {
            fact[j] = fact[i] + fact[2] + fact[j / 2] - fact[j / 2 - 1];
        }
    }
    let observed = cols.iter().map(|&v| fact[v]).sum::<f64>()
        - table.iter().map(|&v| fact[v as usize]).sum::<f64>()
        + TOL;
    let denominator = log_multinomial(&fact, total, &rows);
    let mut column = vec![0; rows.len()];
    let mut residual = vec![0; rows.len()];
    let mut layer = BTreeMap::from([(rows, Paths(vec![(0., 1.)]))]);
    let mut probability = 0.0;
    let mut edges = 0usize;
    for (index, &c) in cols.iter().enumerate() {
        total -= c;
        let rest = &cols[index + 1..];
        let mut next = BTreeMap::new();
        let mut remaining = max_paths;
        for (margins, paths) in layer {
            allocations(&margins, c, total + c, &mut column, &mut |values| {
                edges += 1;
                if edges.is_multiple_of(1024) {
                    check_limits(heap)?;
                }
                for ((r, &m), &v) in residual.iter_mut().zip(&margins).zip(values) {
                    *r = m - v;
                }
                residual.sort_unstable();
                let edge = log_multinomial(&fact, c, values);
                let suffix = log_multinomial(&fact, total, &residual);
                let log_mass = suffix - denominator + edge;
                let hybrid = hybrid_offset(&residual, rest, &fact, total, params);
                let (shortest, longest) = if hybrid.is_some() {
                    bounds(heap, &residual, rest, &fact, max_nodes)?
                } else {
                    (0., suffix)
                };
                for (path_index, &(past, count)) in paths.0.iter().enumerate() {
                    if path_index > 0 && path_index.is_multiple_of(1024) {
                        check_limits(heap)?;
                    }
                    let length = past + edge;
                    // Every completion has weight at least one and at most
                    // the sum of all completions (the suffix multinomial).
                    if length + shortest > observed {
                        continue;
                    }
                    if length + longest <= observed {
                        probability += count * (past + log_mass).exp();
                    } else if rest.len() > 1 {
                        if let Some((df, offset)) = hybrid {
                            let x =
                                (past + log_mass - (observed - denominator) - offset * 0.5).max(0.);
                            let tail =
                                r_math::dist::gamma::pgamma_inner(x, df * 0.5, 1., false, true);
                            probability += count * (past + log_mass + tail).exp();
                        } else {
                            if next.len() >= max_nodes && !next.contains_key(&residual) {
                                return Err(EvalError::TypeError(
                                    "FEXACT error 6. LDKEY is too small for this problem.",
                                ));
                            }
                            next.entry(residual.clone())
                                .or_insert_with(Paths::default)
                                .insert(length, count, &mut remaining)?;
                        }
                    }
                }
                Ok(())
            })?;
        }
        if next.is_empty() {
            break;
        }
        layer = next;
    }
    Ok(probability.min(1.0))
}

pub(super) fn call(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    let &[table, hybrid, workspace, mult] = values else {
        return Err(EvalError::TypeError("Fexact expects 4 arguments").into());
    };
    let (nr, nc) = coercion::matrix_rows_cols(heap, interner, table)
        .ok_or(EvalError::TypeError("'x' must be a matrix"))?;
    let params = reals_of_value(heap, hybrid)?;
    let size = coercion::first_as_integer(heap, workspace);
    let mult = coercion::first_as_integer(heap, mult);
    if params.len() != 3 || params.iter().any(|v| !v.is_finite()) {
        return Err(EvalError::TypeError("invalid 'hybridPars'").into());
    }
    if size <= 0 || mult < 2 {
        return Err(EvalError::TypeError(SPACE).into());
    }
    let Some(RObject::Integer(cells)) = heap.object(table) else {
        return Err(EvalError::TypeError("'x' must be an integer matrix").into());
    };
    if nr == 0 || nc == 0 || nr.checked_mul(nc) != Some(cells.len()) {
        return Err(EvalError::TypeError("invalid table dimensions").into());
    }
    heap.check_allocation(nr.saturating_add(nc), std::mem::size_of::<usize>())?;
    let probability = network(heap, cells, nr, &params, size as usize, mult as usize)?;
    Ok(heap.alloc(RObject::Real(vec![probability])))
}
