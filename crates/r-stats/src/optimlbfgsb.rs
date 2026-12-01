//! The L-BFGS-B driver exactly as GNU's src/appl/optim.c `lbfgsb` entry
//! arranges — the reverse-communication task lattice over the ported
//! kernel, the parscale/fnscale lattice and the bound-truncated central
//! differences of stats/src/optim.c's fmingr.

use crate::lbfgsb::{LbfgsbState, lbfgsb, workspace_lengths};
use std::os::raw::c_char;

/// The callback surface exactly as optim.c's fminfn/fmingr arrange —
/// parameters arrive in the user's unscaled lattice and raw unscaled
/// values return, the driver applying parscale/fnscale itself.
pub trait OptimCallback {
    type Error;
    fn fn_value(&mut self, user_pars: &[f64]) -> Result<f64, Self::Error>;
    /// Analytic gradient in the user's unscaled lattice, or None when the
    /// caller supplied no gradient and numerical differences apply.
    fn gr_value(&mut self, user_pars: &[f64]) -> Result<Option<Vec<f64>>, Self::Error>;
}

pub struct LbfgsbControl {
    pub parscale: Vec<f64>,
    pub fnscale: f64,
    pub ndeps: Vec<f64>,
    /// Bounds in the user's unscaled lattice — non-finite entries mark
    /// the unconstrained directions exactly as optim.c's nbd lattice.
    pub lower: Vec<f64>,
    pub upper: Vec<f64>,
    pub maxit: i32,
    pub factr: f64,
    pub pgtol: f64,
    pub lmm: i32,
}

#[derive(Debug)]
pub struct LbfgsbOutcome {
    pub par: Vec<f64>,
    pub value: f64,
    pub fncount: i32,
    pub grcount: i32,
    pub convergence: i32,
    pub message: String,
}

/// The typed error lattice exactly as the review arranges — validation
/// failures carry GNU's message verbatim, callback errors propagating
/// untouched so a `stop()` inside the objective surfaces exactly as the
/// user arranged it.
#[derive(Debug)]
pub enum LbfgsbError<E> {
    Config(String),
    Callback(E),
}

impl<E: std::fmt::Debug> std::fmt::Display for LbfgsbError<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Config(msg) => f.write_str(msg),
            Self::Callback(err) => write!(f, "callback error: {err:?}"),
        }
    }
}

/// The one authoritative input validation — dimensions, shapes, finite
/// controls and the memory admission together, every failure answering
/// before a single allocation or evaluation happens.
fn validate_inputs<E>(
    user_par: &[f64],
    control: &LbfgsbControl,
    memory_cap_bytes: usize,
) -> Result<(usize, usize), LbfgsbError<E>> {
    let n = user_par.len();
    if n == 0 {
        return Err(LbfgsbError::Config("no parameters to optimize".to_string()));
    }
    if user_par.iter().any(|p| !p.is_finite()) {
        return Err(LbfgsbError::Config(
            "non-finite value supplied by optim".to_string(),
        ));
    }
    if control.parscale.len() != n {
        return Err(LbfgsbError::Config(
            "'parscale' is of the wrong length".to_string(),
        ));
    }
    if control.ndeps.len() != n {
        return Err(LbfgsbError::Config(
            "'ndeps' is of the wrong length".to_string(),
        ));
    }
    if control.lower.len() != n || control.upper.len() != n {
        return Err(LbfgsbError::Config(
            "conflicting parameter lengths".to_string(),
        ));
    }
    if !control.fnscale.is_finite() || control.fnscale == 0.0 {
        return Err(LbfgsbError::Config(
            "'fnscale' must be finite and non-zero".to_string(),
        ));
    }
    if control.parscale.iter().any(|s| !s.is_finite() || *s == 0.0) {
        return Err(LbfgsbError::Config(
            "'parscale' must be finite and non-zero".to_string(),
        ));
    }
    if control.ndeps.iter().any(|d| !d.is_finite() || *d == 0.0) {
        return Err(LbfgsbError::Config(
            "'ndeps' must be finite and non-zero".to_string(),
        ));
    }
    if control.lmm < 1 {
        return Err(LbfgsbError::Config("'lmm' must be positive".to_string()));
    }
    if !control.factr.is_finite() || !control.pgtol.is_finite() {
        return Err(LbfgsbError::Config(
            "non-finite control value in optim".to_string(),
        ));
    }
    let ni32 = i32::try_from(n)
        .map_err(|_| LbfgsbError::Config("dimensions too large in optim".to_string()))?;
    let (real_words, int_words) = workspace_lengths(ni32, control.lmm)
        .ok_or_else(|| LbfgsbError::Config("dimensions too large in optim".to_string()))?;
    let total_bytes = (real_words as usize)
        .checked_mul(8)
        .and_then(|b| b.checked_add((int_words as usize).checked_mul(4)?))
        .and_then(|b| b.checked_add(n.checked_mul(6)?.checked_mul(8)?))
        .ok_or_else(|| LbfgsbError::Config("dimensions too large in optim".to_string()))?;
    if total_bytes > memory_cap_bytes {
        return Err(LbfgsbError::Config(
            "dimensions too large in optim".to_string(),
        ));
    }
    Ok((real_words as usize, int_words as usize))
}

fn task_string(task: &[c_char]) -> String {
    task.iter()
        .take_while(|&&c| c != 0)
        .map(|&c| (c as u8) as char)
        .collect()
}

fn task_starts(task: &[c_char], prefix: &[u8]) -> bool {
    task.iter()
        .zip(prefix.iter().chain(std::iter::repeat(&0u8)))
        .take(prefix.len())
        .all(|(&c, &p)| (c as u8) == p)
}

/// The driver loop exactly as appl/optim.c's `lbfgsb` arranges — scaled
/// internal lattice, FG evaluations through the callback, iter counted on
/// NEW_X, convergence and message lattice verbatim.
pub fn lbfgsb_fit<C: OptimCallback>(
    cb: &mut C,
    user_par: &[f64],
    control: &LbfgsbControl,
    memory_cap_bytes: usize,
) -> Result<LbfgsbOutcome, LbfgsbError<C::Error>> {
    let n = user_par.len();
    let m = control.lmm;
    // The admission exactly as the kernel layout arranges — every word
    // accounted before the first evaluation, the workspace and vectors
    // together bounded by the session budget, all validation centralized
    // in validate_inputs.
    let (real_words, int_words) = validate_inputs(user_par, control, memory_cap_bytes)?;
    let real_words = real_words as i32;
    let int_words = int_words as i32;
    let parscale = &control.parscale;
    let fnscale = control.fnscale;
    // The scaled lattice exactly as optim.c arranges — internal x, l, u
    // all divided by parscale.
    let mut x: Vec<f64> = user_par.iter().zip(parscale).map(|(p, s)| p / s).collect();
    let lower: Vec<f64> = control
        .lower
        .iter()
        .zip(parscale)
        .map(|(p, s)| p / s)
        .collect();
    let upper: Vec<f64> = control
        .upper
        .iter()
        .zip(parscale)
        .map(|(p, s)| p / s)
        .collect();
    let nbd: Vec<i32> = (0..n)
        .map(|i| {
            let lf = lower[i].is_finite();
            let uf = upper[i].is_finite();
            match (lf, uf) {
                (false, false) => 0,
                (true, false) => 1,
                (false, true) => 3,
                (true, true) => 2,
            }
        })
        .collect();

    // fminfn exactly — unscale into the user lattice, raw value scaled by
    // fnscale; non-finite objective values refuse exactly as optim.c.
    let eval_f = |cb: &mut C, p: &[f64]| -> Result<f64, LbfgsbError<C::Error>> {
        let user: Vec<f64> = p.iter().zip(parscale.iter()).map(|(v, s)| v * s).collect();
        let raw = cb.fn_value(&user).map_err(LbfgsbError::Callback)?;
        Ok(raw / fnscale)
    };
    // fmingr exactly — analytic gradients scale by parscale/fnscale, the
    // numerical lattice truncating its steps at the scaled bounds exactly
    // as optim.c's usebounds branch arranges.
    let eval_g = |cb: &mut C, p: &[f64], g: &mut [f64]| -> Result<(), LbfgsbError<C::Error>> {
        let user: Vec<f64> = p.iter().zip(parscale.iter()).map(|(v, s)| v * s).collect();
        match cb.gr_value(&user).map_err(LbfgsbError::Callback)? {
            Some(raw) => {
                if raw.len() != n {
                    return Err(LbfgsbError::Config(format!(
                        "gradient in optim evaluated to length {} not {}",
                        raw.len(),
                        n
                    )));
                }
                for i in 0..n {
                    g[i] = raw[i] * parscale[i] / fnscale;
                }
            }
            None => {
                for i in 0..n {
                    let mut eps = control.ndeps[i];
                    let mut tmp = p[i] + eps;
                    let epsused = if tmp > upper[i] {
                        tmp = upper[i];
                        tmp - p[i]
                    } else {
                        eps
                    };
                    let mut user1 = user.clone();
                    user1[i] = tmp * parscale[i];
                    let val1 = cb.fn_value(&user1).map_err(LbfgsbError::Callback)? / fnscale;
                    tmp = p[i] - eps;
                    if tmp < lower[i] {
                        tmp = lower[i];
                        eps = p[i] - tmp;
                    }
                    let mut user2 = user.clone();
                    user2[i] = tmp * parscale[i];
                    let val2 = cb.fn_value(&user2).map_err(LbfgsbError::Callback)? / fnscale;
                    g[i] = (val1 - val2) / (epsused + eps);
                }
            }
        }
        Ok(())
    };

    let mut wa = vec![0.0f64; real_words as usize];
    let mut iwa = vec![0i32; int_words as usize];
    let mut st = LbfgsbState::new();
    let mut task: [c_char; 60] = [0; 60];
    for (i, b) in b"START".iter().enumerate() {
        task[i] = *b as c_char;
    }
    let mut isave: [i32; 44] = [0; 44];
    let mut f = 0.0f64;
    let mut g = vec![0.0f64; n];
    let mut iter = 0i32;
    let mut fail = 0i32;
    loop {
        lbfgsb(
            &mut st,
            n as i32,
            m,
            &mut x,
            &lower,
            &upper,
            &nbd,
            &mut f,
            &mut g,
            control.factr,
            &control.pgtol,
            &mut wa,
            &mut iwa,
            &mut task,
            -1,
            &mut isave,
        );
        if task_starts(&task, b"FG") {
            f = eval_f(cb, &x)?;
            if !f.is_finite() {
                return Err(LbfgsbError::Config(
                    "L-BFGS-B needs finite values of 'fn'".to_string(),
                ));
            }
            eval_g(cb, &x, &mut g)?;
        } else if task_starts(&task, b"NEW_X") {
            iter += 1;
            if iter > control.maxit {
                fail = 1;
                break;
            }
        } else if task_starts(&task, b"WARN") {
            fail = 51;
            break;
        } else if task_starts(&task, b"CONV") {
            break;
        } else {
            // ERROR and every unrecognized task state fail exactly as the
            // Fortran driver's default stop arranges.
            fail = 52;
            break;
        }
    }
    // The ported kernel saves nfgv at every exit exactly as Fortran
    // isave(34) arranges — original-layout slot 33.
    let counts = isave[33];
    let par: Vec<f64> = x.iter().zip(parscale.iter()).map(|(v, s)| v * s).collect();
    Ok(LbfgsbOutcome {
        par,
        value: f * fnscale,
        fncount: counts,
        grcount: counts,
        convergence: fail,
        message: task_string(&task),
    })
}

// =====================================================================
// The `.lbfgsb_fit` primitive — GNU optim.c's L-BFGS-B entry exactly,
// driven through the runtime's evaluator.
// =====================================================================

use r_core::attrib::get_attrib;
use r_core::eval::{EvalError, EvalResult, RSignal, eval};
use r_core::heap::Heap;
use r_core::id::ValueId;
use r_core::intern::SymbolInterner;
use r_core::object::RObject;
use r_core::prim::{copy_with_attrib, eval_args, first_real, named_list, reals_of_value};

struct OptimEnv<'x> {
    heap: &'x mut Heap,
    interner: &'x mut SymbolInterner,
    env: ValueId,
    f_closure: ValueId,
    g_closure: ValueId,
    names: Option<ValueId>,
}

impl<'x> OptimEnv<'x> {
    fn call_closure(&mut self, closure: ValueId, user_pars: &[f64]) -> Result<ValueId, RSignal> {
        for &xi in user_pars {
            if !xi.is_finite() {
                return Err(
                    EvalError::Condition("non-finite value supplied by optim".to_string()).into(),
                );
            }
        }
        let xv = self.heap.alloc(RObject::Real(user_pars.to_vec()));
        let xv = if let Some(names) = self.names {
            copy_with_attrib(self.heap, self.interner, xv, "names", names).unwrap_or(xv)
        } else {
            xv
        };
        let cell = self.heap.alloc(RObject::Pairlist {
            car: xv,
            cdr: ValueId::NIL,
            tag: ValueId::NIL,
        });
        let call = self.heap.alloc(RObject::Language {
            car: closure,
            cdr: cell,
            tag: ValueId::NIL,
        });
        eval(self.heap, self.interner, call, self.env)
    }
}

impl<'x> OptimCallback for OptimEnv<'x> {
    type Error = RSignal;

    fn fn_value(&mut self, user_pars: &[f64]) -> Result<f64, RSignal> {
        let result = self.call_closure(self.f_closure, user_pars)?;
        let vals = reals_of_value(self.heap, result)?;
        if vals.len() != 1 {
            return Err(EvalError::Condition(format!(
                "objective function in optim evaluates to length {} not 1",
                vals.len()
            ))
            .into());
        }
        Ok(vals[0])
    }

    fn gr_value(&mut self, user_pars: &[f64]) -> Result<Option<Vec<f64>>, RSignal> {
        if self.g_closure == ValueId::NIL {
            return Ok(None);
        }
        let result = self.call_closure(self.g_closure, user_pars)?;
        let vals = reals_of_value(self.heap, result)?;
        if vals.len() != user_pars.len() {
            return Err(EvalError::Condition(format!(
                "gradient in optim evaluated to length {} not {}",
                vals.len(),
                user_pars.len()
            ))
            .into());
        }
        Ok(Some(vals))
    }
}

fn control_element(
    heap: &Heap,
    interner: &SymbolInterner,
    control: ValueId,
    name: &str,
) -> Option<ValueId> {
    let items = match heap.object(control) {
        Some(RObject::List(items)) => items.clone(),
        _ => return None,
    };
    let names_id = get_attrib(heap, interner, control, "names")?;
    let names = match heap.object(names_id) {
        Some(RObject::String(names)) => names.clone(),
        _ => return None,
    };
    for (i, &nm) in names.iter().enumerate() {
        if interner.string_text(nm) == name {
            return items.get(i).copied();
        }
    }
    None
}

/// `.lbfgsb_fit(par, fn, gr, lower, upper, control)` exactly as optim.c's
/// L-BFGS-B branch arranges — the control list carrying parscale, fnscale,
/// ndeps, maxit, factr, pgtol and lmm, the answer lattice par/value/
/// counts/convergence/message verbatim.
pub fn primitive(
    heap: &mut Heap,
    interner: &mut SymbolInterner,
    args: ValueId,
    env: ValueId,
) -> EvalResult {
    let v = eval_args(heap, interner, args, env, 6)?;
    let user_par = reals_of_value(heap, v[0])
        .map_err(|_| RSignal::from(EvalError::Condition("'par' must be numeric".to_string())))?;
    let n = user_par.len();
    if user_par.iter().any(|p| !p.is_finite()) {
        return Err(EvalError::Condition("non-finite value supplied by optim".to_string()).into());
    }
    let f_closure = v[1];
    if !matches!(
        heap.object(f_closure),
        Some(RObject::Closure { .. }) | Some(RObject::Primitive(_))
    ) {
        return Err(EvalError::Condition("'fn' is not a function".to_string()).into());
    }
    let g_closure = v[2];
    if g_closure != ValueId::NIL
        && !matches!(
            heap.object(g_closure),
            Some(RObject::Closure { .. }) | Some(RObject::Primitive(_))
        )
    {
        return Err(EvalError::Condition("'gr' is not a function".to_string()).into());
    }
    let lower = reals_of_value(heap, v[3])?;
    let upper = reals_of_value(heap, v[4])?;
    if lower.len() != n || upper.len() != n {
        return Err(EvalError::Condition("conflicting parameter lengths".to_string()).into());
    }
    let control = v[5];
    let element = |name: &str| control_element(heap, interner, control, name);
    let parscale = match element("parscale") {
        Some(id) => reals_of_value(heap, id)?,
        None => vec![1.0; n],
    };
    if parscale.len() != n {
        return Err(EvalError::Condition("'parscale' is of the wrong length".to_string()).into());
    }
    let fnscale = match element("fnscale") {
        Some(id) => first_real(heap, id)?,
        None => 1.0,
    };
    let ndeps = match element("ndeps") {
        Some(id) => reals_of_value(heap, id)?,
        None => vec![1e-3; n],
    };
    if ndeps.len() != n {
        return Err(EvalError::Condition("'ndeps' is of the wrong length".to_string()).into());
    }
    let maxit = match element("maxit") {
        Some(id) => first_real(heap, id)? as i32,
        None => 100,
    };
    let factr = match element("factr") {
        Some(id) => first_real(heap, id)?,
        None => 1e7,
    };
    let pgtol = match element("pgtol") {
        Some(id) => first_real(heap, id)?,
        None => 0.0,
    };
    let lmm = match element("lmm") {
        Some(id) => first_real(heap, id)? as i32,
        None => 5,
    };

    let names = get_attrib(heap, interner, v[0], "names");

    // GNU's n=0 lattice exactly — one objective evaluation at the upper
    // lattice, nothing else to do.
    if n == 0 {
        let mut cb = OptimEnv {
            heap,
            interner,
            env,
            f_closure,
            g_closure,
            names,
        };
        let value = cb.fn_value(&[])?;
        let par_id = heap.alloc(RObject::Real(vec![]));
        let value_id = heap.alloc(RObject::Real(vec![value]));
        let counts_id = heap.alloc(RObject::Integer(vec![1, 0]));
        let conv_id = heap.alloc(RObject::Integer(vec![0]));
        let msg_id = heap.alloc(RObject::String(vec![
            interner.intern_string("NOTHING TO DO"),
        ]));
        return named_list(
            heap,
            interner,
            vec![
                ("par", par_id),
                ("value", value_id),
                ("counts", counts_id),
                ("convergence", conv_id),
                ("message", msg_id),
            ],
        );
    }

    // The memory admission rides the driver's centralized validation —
    // one enforcement point, the real session budget.
    let cap = heap.limits.memory_cap_bytes.unwrap_or(1 << 30);

    let control_lattice = LbfgsbControl {
        parscale,
        fnscale,
        ndeps,
        lower,
        upper,
        maxit,
        factr,
        pgtol,
        lmm,
    };
    let outcome = {
        let mut cb = OptimEnv {
            heap,
            interner,
            env,
            f_closure,
            g_closure,
            names,
        };
        match lbfgsb_fit(&mut cb, &user_par, &control_lattice, cap) {
            Ok(outcome) => outcome,
            Err(LbfgsbError::Config(message)) => {
                return Err(EvalError::Condition(message).into());
            }
            Err(LbfgsbError::Callback(signal)) => {
                return Err(signal);
            }
        }
    };
    let par_id = heap.alloc(RObject::Real(outcome.par));
    let par_id = if let Some(nm) = names {
        copy_with_attrib(heap, interner, par_id, "names", nm).unwrap_or(par_id)
    } else {
        par_id
    };
    let value_id = heap.alloc(RObject::Real(vec![outcome.value]));
    let counts_id = heap.alloc(RObject::Integer(vec![outcome.fncount, outcome.grcount]));
    let count_names: Vec<_> = ["function", "gradient"]
        .iter()
        .map(|s| interner.intern_string(s))
        .collect();
    let count_names_id = heap.alloc(RObject::String(count_names));
    let counts_id =
        copy_with_attrib(heap, interner, counts_id, "names", count_names_id).unwrap_or(counts_id);
    let conv_id = heap.alloc(RObject::Integer(vec![outcome.convergence]));
    let msg_id = heap.alloc(RObject::String(vec![
        interner.intern_string(&outcome.message),
    ]));
    named_list(
        heap,
        interner,
        vec![
            ("par", par_id),
            ("value", value_id),
            ("counts", counts_id),
            ("convergence", conv_id),
            ("message", msg_id),
        ],
    )
}

// =====================================================================
// Tests — the driver over arbitrary objectives, validation refusing
// malformed input rather than panicking, callback errors halting the
// lattice immediately.
// =====================================================================

#[cfg(test)]
mod tests {
    use super::*;

    struct Quadratic {
        calls: usize,
        gradient_len: usize,
        fail_at: Option<usize>,
        nonfinite: bool,
    }

    impl OptimCallback for Quadratic {
        type Error = String;
        fn fn_value(&mut self, user_pars: &[f64]) -> Result<f64, Self::Error> {
            self.calls += 1;
            if let Some(at) = self.fail_at
                && self.calls >= at
            {
                return Err("user stop".to_string());
            }
            if self.nonfinite {
                return Ok(f64::NAN);
            }
            Ok((user_pars[0] - 2.0).powi(2) + (user_pars[1] + 1.0).powi(2))
        }
        fn gr_value(&mut self, user_pars: &[f64]) -> Result<Option<Vec<f64>>, Self::Error> {
            let mut g = vec![0.0; self.gradient_len];
            for (i, v) in g.iter_mut().enumerate() {
                *v = if i == 0 {
                    2.0 * (user_pars[0] - 2.0)
                } else {
                    2.0 * (user_pars[1] + 1.0)
                };
            }
            Ok(Some(g))
        }
    }

    fn control() -> LbfgsbControl {
        LbfgsbControl {
            parscale: vec![1.0, 1.0],
            fnscale: 1.0,
            ndeps: vec![1e-3, 1e-3],
            lower: vec![0.0, -5.0],
            upper: vec![1.0, 5.0],
            maxit: 100,
            factr: 1e7,
            pgtol: 0.0,
            lmm: 5,
        }
    }

    #[test]
    fn bounded_quadratic_hits_the_boundary() {
        let mut cb = Quadratic {
            calls: 0,
            gradient_len: 2,
            fail_at: None,
            nonfinite: false,
        };
        let outcome = lbfgsb_fit(&mut cb, &[0.5, 0.0], &control(), 1 << 20).expect("fit");
        assert_eq!(outcome.convergence, 0);
        assert!((outcome.par[0] - 1.0).abs() < 1e-6);
        assert!((outcome.par[1] + 1.0).abs() < 1e-6);
        assert!((outcome.value - 1.0).abs() < 1e-6);
        assert!(outcome.fncount > 0);
    }

    #[test]
    fn malformed_gradient_refuses_without_panic() {
        let mut cb = Quadratic {
            calls: 0,
            gradient_len: 3,
            fail_at: None,
            nonfinite: false,
        };
        let err = lbfgsb_fit(&mut cb, &[0.5, 0.0], &control(), 1 << 20).unwrap_err();
        match err {
            LbfgsbError::Config(msg) => assert!(
                msg.contains("gradient in optim evaluated to length 3 not 2"),
                "{msg}"
            ),
            other => panic!("expected config error, got {other:?}"),
        }
    }

    #[test]
    fn nonfinite_objective_refuses_immediately() {
        let mut cb = Quadratic {
            calls: 0,
            gradient_len: 2,
            fail_at: None,
            nonfinite: true,
        };
        let err = lbfgsb_fit(&mut cb, &[0.5, 0.0], &control(), 1 << 20).unwrap_err();
        match err {
            LbfgsbError::Config(msg) => assert_eq!(msg, "L-BFGS-B needs finite values of 'fn'"),
            other => panic!("expected config error, got {other:?}"),
        }
    }

    #[test]
    fn callback_error_stops_before_further_evaluations() {
        let mut cb = Quadratic {
            calls: 0,
            gradient_len: 2,
            fail_at: Some(2),
            nonfinite: false,
        };
        let err = lbfgsb_fit(&mut cb, &[0.5, 0.0], &control(), 1 << 20).unwrap_err();
        match err {
            LbfgsbError::Callback(msg) => assert_eq!(msg, "user stop"),
            other => panic!("expected callback error, got {other:?}"),
        }
        assert!(
            cb.calls <= 3,
            "evaluations continued after the callback error: {}",
            cb.calls
        );
    }

    #[test]
    fn small_memory_budget_refuses_before_allocating() {
        let mut cb = Quadratic {
            calls: 0,
            gradient_len: 2,
            fail_at: None,
            nonfinite: false,
        };
        let err = lbfgsb_fit(&mut cb, &[0.5, 0.0], &control(), 8).unwrap_err();
        match err {
            LbfgsbError::Config(msg) => assert_eq!(msg, "dimensions too large in optim"),
            other => panic!("expected config error, got {other:?}"),
        }
        assert_eq!(
            cb.calls, 0,
            "the objective ran despite the refused admission"
        );
    }

    #[test]
    fn invalid_controls_refuse() {
        let mut cb = Quadratic {
            calls: 0,
            gradient_len: 2,
            fail_at: None,
            nonfinite: false,
        };
        let mut bad = control();
        bad.fnscale = 0.0;
        assert!(matches!(
            lbfgsb_fit(&mut cb, &[0.5, 0.0], &bad, 1 << 20),
            Err(LbfgsbError::Config(_))
        ));
        let mut bad = control();
        bad.parscale = vec![1.0, 0.0];
        assert!(matches!(
            lbfgsb_fit(&mut cb, &[0.5, 0.0], &bad, 1 << 20),
            Err(LbfgsbError::Config(_))
        ));
        let mut bad = control();
        bad.lmm = 0;
        assert!(matches!(
            lbfgsb_fit(&mut cb, &[0.5, 0.0], &bad, 1 << 20),
            Err(LbfgsbError::Config(_))
        ));
        let mut bad = control();
        bad.ndeps = vec![1e-3];
        assert!(matches!(
            lbfgsb_fit(&mut cb, &[0.5, 0.0], &bad, 1 << 20),
            Err(LbfgsbError::Config(_))
        ));
        assert_eq!(cb.calls, 0);
    }
}
