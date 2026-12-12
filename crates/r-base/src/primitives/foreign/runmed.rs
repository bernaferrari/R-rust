//! Running medians from GNU R stats/src/Srunmed.c and Trunmed.c.
//! The double heap keeps both slot-to-age and age-to-slot mappings, so
//! removing a sample never requires a search (even with ties).

use super::*;
use r_core::graphics::axis_scales::{c_format_g, c_format_g_wp};

const BIG: f64 = 8.888888888e307;
const BANDWIDTH: &str = "bandwidth/span of running medians is larger than n";

pub(in crate::primitives) fn runmed(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    values: &[ValueId],
) -> EvalResult {
    let &[x, algorithm, bandwidth, end, action, print] = values else {
        return Err(incorrect_foreign_count("runmed", values.len(), 6));
    };
    let [algorithm, bandwidth, end, action, print] =
        [algorithm, bandwidth, end, action, print].map(|v| first_as_integer(heap, v));
    if bandwidth <= 0 || bandwidth % 2 == 0 {
        return Err(EvalError::TypeError("bandwidth 'k' must be >= 1 and odd!").into());
    }
    let k = bandwidth as usize;
    let n = r_core::prim::vector_length(heap, x).unwrap_or(0);
    if k > n {
        return Err(EvalError::TypeError(BANDWIDTH).into());
    }
    // Coercion, private input, result, and either the scratch window or
    // the two inverse permutations and their padded double heap.
    let cells = n.saturating_mul(3).saturating_add(if algorithm == 1 {
        k.saturating_mul(5).saturating_add(3)
    } else {
        k
    });
    if cells > (256 << 20) / size_of::<f64>() {
        return Err(EvalError::TypeError("runmed workspace exceeds 256 MiB").into());
    }
    heap.check_allocation(cells, size_of::<f64>())?;
    let x = if matches!(heap.object(x), Some(RObject::Real(_))) {
        x
    } else {
        coerce_real(heap, interner, x)?
    };
    let roots = heap.eval.eval_roots.frame();
    roots.protect(x);
    let Some(RObject::Real(data)) = heap.object(x) else {
        return Err(EvalError::TypeError("invalid runmed input").into());
    };
    if data.len() != n {
        return Err(EvalError::TypeError("invalid runmed input length").into());
    }
    let first = data.iter().position(|v| v.is_nan());
    let mut input = data.clone();
    if print != 0 {
        let detail = if first.is_none() {
            " <=> *no* NA/NaN"
        } else {
            ""
        };
        heap.io.emit(&format!(
            "firstNA = {}{detail}.\n",
            first.map_or(0, |i| i + 1)
        ));
    }
    if let Some(first) = first {
        match action {
            1 | 2 => {
                let mut replacement = if action == 1 { BIG } else { -BIG };
                for value in &mut input[first..] {
                    if value.is_nan() {
                        *value = replacement;
                        replacement = -replacement;
                    }
                }
            }
            3 => input.retain(|v| !v.is_nan()),
            4 => {
                return Err(EvalError::Condition(format!(
                    "runmed(x, .., na.action=\"na.fail\"): have NAs starting at x[{}]",
                    first + 1
                ))
                .into());
            }
            _ => return Err(EvalError::TypeError("runmed(): invalid 'na.action'").into()),
        }
    }
    // Re-check after omission for both algorithms, before indexing any window.
    if k > input.len() {
        return Err(EvalError::TypeError(BANDWIDTH).into());
    }
    let mut result = Vec::with_capacity(n);
    result.extend_from_slice(&input);
    if algorithm == 1 {
        DoubleHeap::new(heap, &input, k, print)?.smooth(heap, &input, &mut result)?;
    } else {
        stuetzle(heap, &input, k, print, &mut result)?;
    }
    if end != 0 {
        let half = k / 2;
        let last = result.len() - half;
        let (left, right) = (result[half], result[last - 1]);
        result[..half].fill(left);
        result[last..].fill(right);
    }
    if let Some(first) = first {
        if action == 3 && print != 0 {
            heap.io
                .emit(&format!("na.omit: reduced n = nn = {}.\n", result.len()));
            if print >= 2 {
                heap.io.emit("median[] = ");
                for (i, &v) in result.iter().enumerate() {
                    if i.is_multiple_of(20) {
                        heap.io.emit(&format!("\n[{i}] "));
                    }
                    heap.io.emit(&c_format_g_wp(v, 5, 6));
                }
                heap.io.emit("\n");
            }
        }
        let Some(RObject::Real(data)) = heap.object(x) else {
            return Err(EvalError::TypeError("invalid runmed input").into());
        };
        if action == 3 {
            // Restore omitted slots backwards, avoiding another full copy.
            let mut source = result.len();
            result.resize(n, 0.);
            for i in (first..n).rev() {
                result[i] = if data[i].is_nan() {
                    data[i]
                } else {
                    source -= 1;
                    result[source]
                };
            }
        } else {
            for (&v, out) in data[first..].iter().zip(&mut result[first..]) {
                if v.is_nan() && out.abs() == BIG {
                    *out = v;
                }
            }
        }
    }
    Ok(heap.alloc(RObject::Real(result)))
}

fn stuetzle(
    heap: &mut Heap,
    x: &[f64],
    k: usize,
    level: i32,
    out: &mut [f64],
) -> Result<(), EvalError> {
    let half = k / 2;
    let mut scratch = x[..k].to_vec();
    let mut median = *scratch.select_nth_unstable_by(half, f64::total_cmp).1;
    out[half] = median;
    if level >= 1 {
        heap.io
            .emit_message(&format!("(bw,b2)= ({k},{})\n", half + 1));
    }
    for last in k..x.len() {
        heap.check_numerical_limits()?;
        let i = last - half;
        let (incoming, outgoing) = (x[last], x[last - k]);
        if level >= 2 {
            heap.io.emit_message(&format!(
                " is={i}, y(in/out)= {}, {}",
                c_format_g_wp(incoming, 10, 6),
                c_format_g_wp(outgoing, 10, 6)
            ));
        }
        let mut next = median;
        let down = incoming < median && outgoing >= median;
        let up = incoming > median && outgoing <= median;
        if down || up {
            // Only an arrival from the other side can move the median.
            // Count the candidates strictly beyond it, keeping the nearest.
            let mut count = 0;
            let mut nearest = incoming;
            for &v in &x[last + 1 - k..=last] {
                if down && v < median {
                    count += 1;
                    nearest = nearest.max(v);
                }
                if up && v > median {
                    count += 1;
                    nearest = nearest.min(v);
                }
            }
            if count > half {
                next = nearest;
            }
            if level >= 2 {
                heap.io.emit_message(match (down, outgoing == median) {
                    (true, false) => ": yin < rmed < yout ",
                    (true, true) => ": yin < rmed == yout ",
                    (false, false) => ": yout < rmed < yin ",
                    (false, true) => ": yout == rmed < yin ",
                });
                if outgoing == median {
                    let sign = if down { '-' } else { '+' };
                    heap.io.emit_message(&format!("k{sign} : {count},"));
                }
            }
        }
        if level >= 2 {
            heap.io.emit_message(&format!(
                "=> {}, {}\n",
                c_format_g_wp(median, 12, 6),
                c_format_g_wp(next, 12, 6)
            ));
        }
        median = next;
        out[i] = median;
    }
    Ok(())
}

struct DoubleHeap {
    k: usize,
    level: i32,
    window: Vec<f64>,
    slot: Vec<usize>,
    age: Vec<usize>,
}

impl DoubleHeap {
    fn new(heap: &mut Heap, x: &[f64], k: usize, level: i32) -> Result<Self, EvalError> {
        let half = k / 2;
        let mut tree = Self {
            k,
            level,
            window: vec![0.; 2 * k + 1],
            slot: (0..=k).collect(),
            age: vec![usize::MAX; 2 * k + 1],
        };
        tree.window[1..=k].copy_from_slice(&x[..k]);
        tree.age[1..=k].copy_from_slice(&tree.slot[1..]);
        if level != 0 {
            heap.io
                .emit(&format!("R_heapsort(1, {k},..): l={}:\n", half + 1));
        }
        for left in (1..=half).rev() {
            if left.is_multiple_of(1024) {
                heap.check_numerical_limits()?;
            }
            if level >= 2 {
                heap.io.emit(" l > low: ");
            }
            tree.sift(heap, left, k);
        }
        for right in (2..=k).rev() {
            if right.is_multiple_of(1024) {
                heap.check_numerical_limits()?;
            }
            if level >= 2 {
                heap.io.emit(" u > low: ");
            }
            tree.swap(heap, 1, right);
            tree.sift(heap, 1, right - 1);
        }
        for i in (1..=k).rev() {
            tree.window[i + half] = tree.window[i];
            tree.age[i + half] = tree.age[i] - 1;
        }
        for i in 0..k {
            tree.slot[i] = tree.slot[i + 1] + half;
        }
        let big = 1. + 2. * x.iter().fold(0f64, |m, v| m.max(v.abs()));
        tree.window[..=half].fill(-big);
        tree.window[k + half + 1..].fill(big);
        if level != 0 {
            tree.show(heap)?;
        }
        Ok(tree)
    }

    fn sift(&mut self, heap: &mut Heap, mut i: usize, end: usize) {
        let x = self.window[i];
        let age = self.age[i];
        if self.level >= 2 {
            heap.io
                .emit(&format!("siftup({i},{end}): x={}: ", c_format_g(x)));
        }
        while i * 2 <= end {
            let mut j = 2 * i;
            if j < end && self.window[j] < self.window[j + 1] {
                j += 1;
            }
            if x >= self.window[j] {
                break;
            }
            self.copy(j, i);
            i = j;
        }
        self.window[i] = x;
        self.age[i] = age;
        self.slot[age] = i;
        if self.level >= 2 {
            heap.io.emit(&format!("-> nrlist[i={i}] := {age}\n"));
        }
    }

    fn copy(&mut self, from: usize, to: usize) {
        self.window[to] = self.window[from];
        self.age[to] = self.age[from];
        self.slot[self.age[to]] = to;
    }

    fn swap(&mut self, heap: &mut Heap, i: usize, j: usize) {
        if self.level >= 3 {
            heap.io.emit(&format!(" SW({i},{j}) "));
        }
        self.window.swap(i, j);
        self.age.swap(i, j);
        self.slot[self.age[i]] = i;
        self.slot[self.age[j]] = j;
    }
    fn show(&self, heap: &mut Heap) -> Result<(), EvalError> {
        for (label, n) in [
            ("j", 2 * self.k),
            ("window []", 2 * self.k),
            (" nrlist[]", 2 * self.k),
            ("outlist[]", self.k),
        ] {
            heap.io.emit(&format!(" {label:>9}: "));
            for i in 0..=n {
                if i.is_multiple_of(1024) {
                    heap.check_numerical_limits()?;
                }
                let text = match label {
                    "j" => format!("{i:6}"),
                    " nrlist[]" => {
                        if self.age[i] == usize::MAX {
                            "-12345".into()
                        } else {
                            format!("{:6}", self.age[i])
                        }
                    }
                    "outlist[]" => format!("{:6}", self.slot[i]),
                    _ => {
                        let v = self.window[i];
                        if v == BIG {
                            "  +BIG".into()
                        } else if v == -BIG {
                            "  -BIG".into()
                        } else if v == 2. * BIG {
                            "   +2B".into()
                        } else if v == -2. * BIG {
                            "   -2B".into()
                        } else if v.is_sign_negative() {
                            c_format_g_wp(v, 6, 4)
                        } else {
                            format!(" {}", c_format_g_wp(v, 5, 4))
                        }
                    }
                };
                heap.io.emit(&text);
            }
            heap.io.emit("\n");
        }
        Ok(())
    }

    // Indices are relative to the median at k. Use only real children,
    // never a padding entry, even when the data contain infinities.
    fn leaf(&mut self, heap: &mut Heap, mut pos: isize) {
        let k = self.k as isize;
        let upper = pos > 0;
        if self.level >= 2 {
            let direction = if upper { "up" } else { "down" };
            heap.io.emit(&format!(" {direction}toleave({pos}, {k})  "));
        }
        let before = |a: f64, b: f64| if upper { a < b } else { a > b };
        let half = k / 2;
        while pos.abs() * 2 <= half {
            let mut child = pos * 2;
            let sibling = child + pos.signum();
            if sibling.abs() <= half
                && before(
                    self.window[(k + sibling) as usize],
                    self.window[(k + child) as usize],
                )
            {
                child = sibling;
            }
            let i = (k + pos) as usize;
            let j = (k + child) as usize;
            if !before(self.window[j], self.window[i]) {
                break;
            }
            self.swap(heap, i, j);
            pos = child;
        }
        if self.level >= 2 {
            heap.io.emit("\n ");
        }
    }

    fn update(&mut self, heap: &mut Heap, mut pos: isize, index: usize, slot: usize, new: f64) {
        let k = self.k;
        let root = k as isize;
        let verbose = self.level >= 2;
        self.window[(root + pos) as usize] = new;
        if pos == 0 {
            if new > self.window[k + 1] {
                if verbose {
                    heap.io.emit(&format!(" wentOUT_1({k})\n  "));
                }
                self.swap(heap, k, k + 1);
                self.leaf(heap, 1);
            } else if new < self.window[k - 1] {
                if verbose {
                    heap.io.emit(&format!(" wentOUT_2({k})\n  "));
                }
                self.swap(heap, k, k - 1);
                self.leaf(heap, -1);
            }
            return;
        }
        let upper = pos > 0;
        if upper == (new >= self.window[k]) {
            if verbose {
                let side = if upper {
                    "UpperoutUPPERin"
                } else {
                    "DownoutDOWNin"
                };
                heap.io.emit(&format!("{side}({pos}, {k})\n  "));
            }
            self.leaf(heap, pos);
            while pos != 0 {
                let i = (root + pos) as usize;
                let parent = (root + pos / 2) as usize;
                let ordered = if upper {
                    self.window[i] >= self.window[parent]
                } else {
                    self.window[i] <= self.window[parent]
                };
                if ordered {
                    break;
                }
                if verbose && upper {
                    heap.io.emit(&format!(" UpperoutUP(win[{i}]):  "));
                }
                self.swap(heap, i, parent);
                pos /= 2;
            }
            if verbose && upper {
                heap.io.emit("\n");
            }
            return;
        }
        // Incoming and outgoing observations are on opposite sides.
        // Promote the hole to the root before inserting into the other heap.
        if verbose {
            let side = if upper {
                "__upperoutDOWNin"
            } else {
                "__downoutUPPERin"
            };
            heap.io.emit(&format!(
                "{side}({pos}, {k}, ..)\n    toroot({pos},{k}, nn={index}, outn={slot}) "
            ));
        }
        while pos != 0 {
            let i = (root + pos) as usize;
            pos /= 2;
            let parent = (root + pos) as usize;
            self.copy(parent, i);
            if self.level >= 3 {
                heap.io
                    .emit(&format!(" nrl[{i}] := nrl[{parent}] = {};", self.age[i]));
            }
        }
        if verbose {
            heap.io.emit("\n  ");
        }
        self.window[k] = new;
        self.slot[slot] = k;
        self.age[k] = slot;
        if upper && new < self.window[k - 1] {
            if verbose {
                heap.io.emit(&format!(" upperoutDN(win[{k}]):  "));
            }
            self.swap(heap, k, k - 1);
            self.leaf(heap, -1);
        } else if !upper && new > self.window[k + 1] {
            self.swap(heap, k, k + 1);
            self.leaf(heap, 1);
        }
    }

    fn smooth(&mut self, heap: &mut Heap, x: &[f64], out: &mut [f64]) -> Result<(), EvalError> {
        let k = self.k;
        let half = k / 2;
        out[half] = self.window[k];
        let every = if x.len() > 100 { x.len() / 10 } else { 10 };
        let mut slot = 0;
        for (j, &new) in x[k..].iter().enumerate() {
            heap.check_numerical_limits()?;
            let i = j + half + 1;
            let saved = self.slot[slot];
            let pos = saved as isize - k as isize;
            self.update(heap, pos, j + k, slot, new);
            out[i] = self.window[k];
            slot = (slot + 1) % k;
            if self.level >= 2 {
                heap.io.emit(&format!("i={i:2} (out={saved:2}, *virt={pos:2}): med[i] := window[k]={}, outnext={slot:3}\n",c_format_g_wp(out[i],11,6)));
                if self.level >= 3 || i.is_multiple_of(every) {
                    self.show(heap)?;
                }
            }
        }
        if self.level >= 2 {
            heap.io.emit("\n");
        }
        Ok(())
    }
}
