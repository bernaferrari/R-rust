//! Package-local adapters for nnet 7.3-21 (src/nnet.c). Only R values are
//! retained between calls. Each invocation borrows the current session's
//! checked network and uses private, bounded numerical work buffers.
use super::*;
use r_stats::optimbfgs::{BfgsCallback, BfgsError, vmmin};

use crate::native_inventory::NativeRoutineRegistration;

const fn routine(symbol: &'static str, arity: i32) -> NativeRoutineRegistration {
    NativeRoutineRegistration {
        package: "nnet",
        binding: symbol,
        symbol,
        interface: "C",
        arity,
    }
}

pub(in crate::primitives) const ROUTINES: &[NativeRoutineRegistration] = &[
    routine("VR_dfunc", 3),
    routine("VR_dovm", 12),
    routine("VR_nnHessian", 5),
    routine("VR_nntest", 4),
    routine("VR_set_net", 8),
    routine("VR_summ2", 5),
    routine("VR_unset_net", 0),
];

fn invalid() -> EvalError {
    EvalError::TypeError("invalid nnet routine arguments")
}
fn integers(heap: &Heap, id: ValueId) -> Result<&[i32], EvalError> {
    match heap.object(id) {
        Some(RObject::Integer(v)) => Ok(v),
        _ => Err(invalid()),
    }
}
fn reals(heap: &Heap, id: ValueId) -> Result<&[f64], EvalError> {
    match heap.object(id) {
        Some(RObject::Real(v)) if v.iter().all(|x| x.is_finite()) => Ok(v),
        _ => Err(invalid()),
    }
}
fn integer(heap: &Heap, id: ValueId) -> Result<i32, EvalError> {
    match integers(heap, id)? {
        [value] if *value != i32::MIN => Ok(*value),
        _ => Err(invalid()),
    }
}
fn flag(heap: &Heap, id: ValueId) -> Result<bool, EvalError> {
    match integer(heap, id)? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(invalid()),
    }
}
fn scalar(heap: &Heap, id: ValueId) -> Result<f64, EvalError> {
    match reals(heap, id)? {
        [value] => Ok(*value),
        _ => Err(invalid()),
    }
}
fn count(n: i32) -> Result<usize, EvalError> {
    usize::try_from(n).map_err(|_| invalid())
}
fn product(n: usize, m: usize) -> Result<usize, EvalError> {
    n.checked_mul(m).ok_or_else(invalid)
}

struct Network<'a> {
    inputs: usize,
    first_output: usize,
    units: usize,
    sigmoid_end: usize,
    starts: &'a [i32],
    from: &'a [i32],
    decay: &'a [f64],
    entropy: bool,
    softmax: bool,
    censored: bool,
}

impl<'a> Network<'a> {
    fn read(heap: &'a Heap, args: &[ValueId; 8]) -> Result<Self, EvalError> {
        let [ni, nh, no] = integers(heap, args[0])? else {
            return Err(invalid());
        };
        let starts = integers(heap, args[1])?;
        let from = integers(heap, args[2])?;
        let decay = reals(heap, args[3])?;
        let inputs = count(*ni)?;
        let hidden = count(*nh)?;
        let outputs = count(*no)?;
        let first_output = (inputs + 1).checked_add(hidden).ok_or_else(invalid)?;
        let units = first_output.checked_add(outputs).ok_or_else(invalid)?;
        let sigmoid_end = count(integer(heap, args[4])?)?;
        let entropy = flag(heap, args[5])?;
        let softmax = flag(heap, args[6])?;
        let censored = flag(heap, args[7])?;
        if outputs == 0
            || units >= i32::MAX as usize
            || starts.len() != units + 1
            || from.is_empty()
            || from.len() != decay.len()
            || starts[0] != 0
            || count(starts[units])? != from.len()
            || starts.windows(2).any(|w| w[1] < w[0])
            || starts[inputs + 1] != 0
            || ![first_output, units].contains(&sigmoid_end)
            || (softmax && (sigmoid_end != first_output || entropy))
            || (censored && !softmax)
        {
            return Err(invalid());
        }
        let net = Self {
            inputs,
            first_output,
            units,
            sigmoid_end,
            starts,
            from,
            decay,
            entropy,
            softmax,
            censored,
        };
        for j in inputs + 1..units {
            let end = if j < first_output {
                inputs + 1
            } else {
                first_output
            };
            if from[net.edges(j)]
                .iter()
                .any(|&i| i < 0 || i as usize >= end)
            {
                return Err(invalid());
            }
        }
        Ok(net)
    }
    fn edges(&self, j: usize) -> std::ops::Range<usize> {
        self.starts[j] as usize..self.starts[j + 1] as usize
    }
    fn outputs(&self) -> usize {
        self.units - self.first_output
    }
    fn weights(&self) -> usize {
        self.from.len()
    }
}

// A directional derivative of the gradient gives one analytic Hessian
// column. Ordinary evaluation uses zero tangents and identical arithmetic.
#[derive(Default, Clone, Copy)]
struct Node {
    value: f64,
    tangent: f64,
}
impl Node {
    fn add_product(&mut self, x: Self, y: Self) {
        self.value += x.value * y.value;
        self.tangent += x.tangent * y.value + x.value * y.tangent;
    }
    fn sigmoid(self) -> Self {
        let value = if self.value < -15. {
            0.
        } else if self.value > 15. {
            1.
        } else {
            1. / (1. + (-self.value).exp())
        };
        Self {
            value,
            tangent: self.tangent * value * (1. - value),
        }
    }
    fn through_sigmoid(self, y: Self) -> Self {
        let prime = y.value * (1. - y.value);
        Self {
            value: self.value * prime,
            tangent: self.tangent * prime + self.value * (1. - 2. * y.value) * y.tangent,
        }
    }
}

struct Work {
    output: Vec<Node>,
    delta: Vec<Node>,
    gradient: Vec<Node>,
}
impl Work {
    fn new(heap: &Heap, net: &Network<'_>, extra: usize) -> Result<Self, EvalError> {
        let slots = net
            .units
            .checked_mul(2)
            .and_then(|n| n.checked_add(net.weights()))
            .ok_or_else(invalid)?;
        let bytes = product(slots, size_of::<Node>())?
            .checked_add(extra)
            .ok_or_else(invalid)?;
        // R's MaxNWts can be changed by the caller. Bound quadratic
        // optimizer storage even when the session has no memory cap.
        if bytes > 256 * 1024 * 1024 {
            return Err(EvalError::TypeError("nnet workspace exceeds 256 MiB"));
        }
        heap.check_allocation(bytes, 1)?;
        let mut output = vec![Node::default(); net.units];
        output[0].value = 1.;
        Ok(Self {
            output,
            delta: vec![Node::default(); net.units],
            gradient: vec![Node::default(); net.weights()],
        })
    }
    fn forward(
        &mut self,
        net: &Network<'_>,
        p: &[f64],
        data: &[f64],
        rows: usize,
        row: usize,
        direction: Option<usize>,
    ) {
        for i in 0..net.inputs {
            self.output[i + 1].value = data[row + i * rows];
        }
        for j in net.inputs + 1..net.units {
            let mut sum = Node::default();
            for edge in net.edges(j) {
                let weight = Node {
                    value: p[edge],
                    tangent: f64::from(direction == Some(edge)),
                };
                sum.add_product(self.output[net.from[edge] as usize], weight);
            }
            self.output[j] = if j < net.sigmoid_end {
                sum.sigmoid()
            } else {
                sum
            };
        }
        if net.softmax {
            let y = &mut self.output[net.first_output..];
            let max = y.iter().map(|x| x.value).fold(f64::NEG_INFINITY, f64::max);
            let mut sum = 0.;
            for node in &mut *y {
                node.value = (node.value - max).exp();
                sum += node.value;
            }
            let mut avg = 0.;
            for node in &mut *y {
                node.value /= sum;
                avg += node.value * node.tangent;
            }
            for node in y {
                node.tangent = node.value * (node.tangent - avg);
            }
        }
    }
    fn backward(&mut self, net: &Network<'_>, p: &[f64], weight: f64, direction: Option<usize>) {
        self.delta[..net.first_output].fill(Node::default());
        for j in (net.inputs + 1..net.units).rev() {
            let mut delta = self.delta[j];
            if j < net.first_output {
                delta = delta.through_sigmoid(self.output[j]);
            }
            for k in net.edges(j) {
                let src = net.from[k] as usize;
                let w = Node {
                    value: p[k],
                    tangent: f64::from(direction == Some(k)),
                };
                self.delta[src].add_product(delta, w);
                self.gradient[k].add_product(
                    Node {
                        value: weight * delta.value,
                        tangent: weight * delta.tangent,
                    },
                    self.output[src],
                );
            }
        }
    }
}

struct Training<'a> {
    heap: &'a Heap,
    net: Network<'a>,
    rows: usize,
    data: &'a [f64],
    weights: &'a [f64],
    work: Work,
}

impl<'a> Training<'a> {
    fn new(
        heap: &'a Heap,
        net: Network<'a>,
        args: &[ValueId; 3],
        extra: usize,
    ) -> Result<Self, EvalError> {
        let rows = count(integer(heap, args[0])?)?;
        let data = reals(heap, args[1])?;
        let weights = reals(heap, args[2])?;
        if rows == 0
            || product(rows, net.inputs + net.outputs())? != data.len()
            || weights.len() != rows
            || weights.iter().any(|w| *w < 0.)
        {
            return Err(invalid());
        }
        let work = Work::new(heap, &net, extra)?;
        Ok(Self {
            heap,
            net,
            rows,
            data,
            weights,
            work,
        })
    }

    fn evaluate(
        &mut self,
        p: &[f64],
        gradient: bool,
        direction: Option<usize>,
    ) -> Result<f64, EvalError> {
        let net = &self.net;
        let work = &mut self.work;
        let mut penalty = 0.;
        for (k, &w) in p.iter().enumerate() {
            penalty += net.decay[k] * w * w;
            work.gradient[k] = Node {
                value: 2. * net.decay[k] * w,
                tangent: if Some(k) == direction {
                    2. * net.decay[k]
                } else {
                    0.
                },
            };
        }
        let mut loss = 0.;
        for (row, &weight) in self.weights.iter().enumerate() {
            if row % 32 == 0 {
                self.heap.check_numerical_limits()?;
            }
            work.forward(net, p, self.data, self.rows, row, direction);
            let target =
                |j: usize| self.data[row + (net.inputs + j - net.first_output) * self.rows];
            let mut total = 0.;
            let mut mass = Node::default();
            if net.softmax {
                for (j, output) in work.output[..net.units]
                    .iter()
                    .enumerate()
                    .skip(net.first_output)
                {
                    let t = target(j);
                    total += t;
                    if net.censored && t == 1. {
                        mass.value += output.value;
                        mass.tangent += output.tangent;
                    }
                }
                if net.censored {
                    loss += if mass.value > 0. {
                        -weight * mass.value.ln()
                    } else {
                        weight * 1000.
                    };
                }
            }
            for j in net.first_output..net.units {
                let y = work.output[j];
                let t = target(j);
                work.delta[j] = if net.censored {
                    if t == 1. && mass.value > 0. {
                        let part = y.value / mass.value;
                        Node {
                            value: y.value - part,
                            tangent: y.tangent - (y.tangent - part * mass.tangent) / mass.value,
                        }
                    } else {
                        y
                    }
                } else if net.softmax {
                    if t > 0. {
                        loss += if y.value > 0. {
                            -weight * t * y.value.ln()
                        } else {
                            weight * 1000.
                        };
                    }
                    Node {
                        value: total * y.value - t,
                        tangent: total * y.tangent,
                    }
                } else if net.entropy {
                    let mut error = 0.;
                    if t > 0. {
                        error -= t * ((y.value + 1e-80) / t).ln();
                    }
                    if t < 1. {
                        error -= (1. - t) * ((1. - y.value + 1e-80) / (1. - t)).ln();
                    }
                    loss += weight * error;
                    Node {
                        value: y.value - t,
                        tangent: y.tangent,
                    }
                } else {
                    let diff = y.value - t;
                    loss += weight * (diff * diff);
                    let delta = Node {
                        value: 2. * diff,
                        tangent: 2. * y.tangent,
                    };
                    if j < net.sigmoid_end {
                        delta.through_sigmoid(y)
                    } else {
                        delta
                    }
                };
            }
            if gradient {
                work.backward(net, p, weight, direction);
            }
        }
        Ok(loss + penalty)
    }
}

impl BfgsCallback for Training<'_> {
    type Error = EvalError;
    fn fn_value(&mut self, p: &[f64]) -> Result<f64, Self::Error> {
        self.evaluate(p, false, None)
    }
    fn gr_value(&mut self, p: &[f64], out: &mut [f64]) -> Result<(), Self::Error> {
        self.evaluate(p, true, None)?;
        for (dest, g) in out.iter_mut().zip(&self.work.gradient) {
            *dest = g.value;
        }
        Ok(())
    }
}

fn checked_params<'a>(
    heap: &'a Heap,
    id: ValueId,
    net: &Network<'_>,
) -> Result<&'a [f64], EvalError> {
    let p = reals(heap, id)?;
    if p.len() != net.weights() {
        return Err(invalid());
    }
    Ok(p)
}
fn predict(heap: &Heap, net: &Network<'_>, args: &[ValueId]) -> Result<Vec<f64>, EvalError> {
    let rows = count(integer(heap, args[0])?)?;
    let data = reals(heap, args[1])?;
    let length = product(rows, net.outputs())?;
    // Training passes cbind(x, y). predict.nnet supplies just x.
    if ![
        product(rows, net.inputs)?,
        product(rows, net.inputs + net.outputs())?,
    ]
    .contains(&data.len())
        || reals(heap, args[2])?.len() != length
    {
        return Err(invalid());
    }
    let p = checked_params(heap, args[3], net)?;
    let mut work = Work::new(heap, net, product(length, size_of::<f64>())?)?;
    let mut result = vec![0.; length];
    for row in 0..rows {
        if row % 32 == 0 {
            heap.check_numerical_limits()?;
        }
        work.forward(net, p, data, rows, row, None);
        for (i, y) in work.output[net.first_output..].iter().enumerate() {
            result[row + rows * i] = y.value;
        }
    }
    Ok(result)
}

fn fit(
    heap: &Heap,
    net: Network<'_>,
    args: &[ValueId],
) -> Result<r_stats::optimbfgs::BfgsOutcome, EvalError> {
    let nw = net.weights();
    let p = checked_params(heap, args[4], &net)?;
    let maxit = integer(heap, args[6])?;
    let trace = match heap.object(args[7]) {
        Some(RObject::Logical(v)) if matches!(v.as_slice(), [0 | 1]) => v[0] != 0,
        _ => return Err(invalid()),
    };
    let mask = integers(heap, args[8])?;
    let abstol = scalar(heap, args[9])?;
    let reltol = scalar(heap, args[10])?;
    if mask.len() != nw
        || mask.contains(&i32::MIN)
        || count(integer(heap, args[3])?)? != nw
        || reals(heap, args[5])?.len() != 1
        || integers(heap, args[11])?.len() != 1
    {
        return Err(invalid());
    }
    let free = mask.iter().filter(|&&x| x != 0).count();
    let cells = product(free, free)?
        .checked_add(product(nw, 12)?)
        .ok_or_else(invalid)?;
    let mut train = Training::new(
        heap,
        net,
        args[..3].try_into().map_err(|_| invalid())?,
        product(cells, size_of::<f64>())?,
    )?;
    let active: Vec<_> = mask.iter().map(|x| *x != 0).collect();
    vmmin(
        nw,
        &mut p.to_vec(),
        &mut train,
        maxit,
        trace,
        &active,
        abstol,
        reltol,
        10,
    )
    .map_err(|e| match e {
        BfgsError::Callback(error) => error,
        BfgsError::Config(message) => EvalError::Condition(message),
    })
}

fn hessian(heap: &Heap, net: Network<'_>, args: &[ValueId]) -> Result<Vec<f64>, EvalError> {
    let n = net.weights();
    let p = checked_params(heap, args[3], &net)?;
    let cells = product(n, n)?;
    if reals(heap, args[4])?.len() != cells {
        return Err(invalid());
    }
    let mut train = Training::new(
        heap,
        net,
        args[..3].try_into().map_err(|_| invalid())?,
        product(cells, size_of::<f64>())?,
    )?;
    let mut matrix = vec![0.; cells];
    for col in 0..n {
        train.evaluate(p, true, Some(col))?;
        for (row, entry) in train.work.gradient.iter().enumerate().take(col + 1) {
            matrix[row + col * n] = entry.tangent;
            matrix[col + row * n] = entry.tangent;
        }
    }
    Ok(matrix)
}

fn summarize(heap: &Heap, args: &[ValueId]) -> Result<(Vec<f64>, i32), EvalError> {
    let rows = count(integer(heap, args[0])?)?;
    let key = count(integer(heap, args[1])?)?;
    let cols = key
        .checked_add(count(integer(heap, args[2])?)?)
        .ok_or_else(invalid)?;
    let x = reals(heap, args[3])?;
    if rows == 0
        || cols == 0
        || x.len() != product(rows, cols)?
        || integers(heap, args[4])?.len() != 1
    {
        return Err(invalid());
    }
    let cells = x.len().checked_add(product(rows, 2)?).ok_or_else(invalid)?;
    heap.check_allocation(cells, size_of::<f64>())?;
    let mut order: Vec<_> = (0..rows).collect();
    order.sort_by(|&i, &j| {
        x[i * cols..i * cols + key]
            .partial_cmp(&x[j * cols..j * cols + key])
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut sorted = Vec::with_capacity(x.len());
    for i in order {
        sorted.extend_from_slice(&x[i * cols..(i + 1) * cols]);
    }
    let mut out = 0;
    for row in 1..rows {
        if row % 256 == 0 {
            heap.check_numerical_limits()?;
        }
        if sorted[row * cols..row * cols + key] != sorted[out * cols..out * cols + key] {
            out += 1;
            sorted.copy_within(row * cols..(row + 1) * cols, out * cols);
        } else {
            for j in key..cols {
                sorted[out * cols + j] += sorted[row * cols + j];
            }
        }
    }
    Ok((sorted, (out + 1) as i32))
}

pub(super) fn call(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    tagged: &[(ValueId, ValueId)],
    args: &[ValueId],
    symbol: &str,
) -> EvalResult {
    let arity = ROUTINES
        .iter()
        .find(|entry| entry.symbol == symbol)
        .ok_or_else(invalid)?
        .arity;
    if args.len() != arity as usize {
        return Err(incorrect_foreign_count(symbol, args.len(), arity as usize));
    }
    let mut updates = Vec::new();
    match symbol {
        "VR_set_net" => {
            let ids: [ValueId; 8] = args.try_into().map_err(|_| invalid())?;
            Network::read(heap, &ids)?;
            heap.packages.nnet_layout = Some(ids);
            heap.packages.nnet_training = None;
        }
        "VR_unset_net" => {
            heap.packages.nnet_layout = None;
            heap.packages.nnet_training = None;
        }
        "VR_summ2" => {
            let (data, rows) = summarize(heap, args)?;
            updates.push((3, heap.alloc(RObject::Real(data))));
            updates.push((4, heap.alloc(RObject::Integer(vec![rows]))));
        }
        _ => {
            let ids = heap
                .packages
                .nnet_layout
                .ok_or(EvalError::TypeError("No model set"))?;
            let net = Network::read(heap, &ids)?;
            match symbol {
                "VR_nntest" => {
                    let predictions = predict(heap, &net, args)?;
                    updates.push((2, heap.alloc(RObject::Real(predictions))));
                }
                "VR_dovm" => {
                    let result = fit(heap, net, args)?;
                    heap.packages.nnet_training = Some([args[0], args[1], args[2]]);
                    updates.push((4, heap.alloc(RObject::Real(result.scaled_par))));
                    updates.push((5, heap.alloc(RObject::Real(vec![result.scaled_value]))));
                    updates.push((11, heap.alloc(RObject::Integer(vec![result.convergence]))));
                }
                "VR_nnHessian" => {
                    let matrix = hessian(heap, net, args)?;
                    heap.packages.nnet_training = Some([args[0], args[1], args[2]]);
                    updates.push((4, heap.alloc(RObject::Real(matrix))));
                }
                "VR_dfunc" => {
                    let data = heap
                        .packages
                        .nnet_training
                        .ok_or(EvalError::TypeError("No training data set"))?;
                    let p = checked_params(heap, args[0], &net)?;
                    if reals(heap, args[1])?.len() != p.len() || reals(heap, args[2])?.len() != 1 {
                        return Err(invalid().into());
                    }
                    let mut train =
                        Training::new(heap, net, &data, product(p.len(), size_of::<f64>())?)?;
                    let loss = train.evaluate(p, true, None)?;
                    let gradient = train.work.gradient.iter().map(|g| g.value).collect();
                    updates.push((1, heap.alloc(RObject::Real(gradient))));
                    updates.push((2, heap.alloc(RObject::Real(vec![loss]))));
                }
                _ => return Err(invalid().into()),
            }
        }
    }
    // .C keeps the caller's attributes on each modified argument.
    // In particular, multinom indexes VR_summ2's response as a matrix.
    for &(index, value) in &updates {
        copy_shallow_attributes(heap, args[index], value);
    }
    foreign_copyback_result(heap, interner, tagged, args, &updates)
}
